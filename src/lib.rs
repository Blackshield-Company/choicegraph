use std::{borrow::Cow, collections::BTreeMap};

mod convert;

pub use convert::{
    Conversion, ConversionError, ConversionIssue, ConversionReport, MAX_GENERIC_LOG_BYTES,
    MAX_GENERIC_LOG_ID_BYTES, MAX_GENERIC_LOG_LINE_BYTES, MAX_GENERIC_LOG_RECORDS,
    MAX_GENERIC_LOG_STEPS, MAX_GENERIC_LOG_TEXT_BYTES, convert_chat_jsonl, convert_generic_jsonl,
    native_trajectories_jsonl,
};

use serde::{Deserialize, Serialize};
use thiserror::Error;

pub const TRAJECTORY_FORMAT: &str = "choicegraph.trajectory";
pub const DECISION_FORK_FORMAT: &str = "choicegraph.decision-fork";
pub const FORMAT_VERSION: u32 = 1;
/// Version written in inspection reports; version 2 added per-task and global quality statistics.
pub const INSPECTION_REPORT_VERSION: u32 = 2;
pub const DECISION_FORK_NWAY_VERSION: u32 = 2;
pub const MAX_CANDIDATES: usize = 64;
pub const MAX_PREFERENCE_PAIRS: usize = 256;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Trajectory {
    pub format: String,
    pub version: u32,
    pub task_id: String,
    pub trajectory_id: String,
    pub steps: Vec<Step>,
    pub outcome: Outcome,
}

impl Trajectory {
    pub fn from_json(json: &str) -> Result<Self, FormatError> {
        let trajectory: Self =
            serde_json::from_str(json).map_err(FormatError::MalformedTrajectory)?;
        if trajectory.format != TRAJECTORY_FORMAT {
            return Err(FormatError::UnsupportedFormat {
                expected: TRAJECTORY_FORMAT,
                actual: trajectory.format,
            });
        }
        if trajectory.version != FORMAT_VERSION {
            return Err(FormatError::UnsupportedVersion {
                format: trajectory.format,
                version: trajectory.version,
            });
        }
        trajectory.validate()?;
        Ok(trajectory)
    }

    /// Check the semantic rules a version 1 trajectory must satisfy.
    ///
    /// `trajectory_id` and every step's `content` must be non-blank (not
    /// empty and not only whitespace). The first violation is returned:
    /// the ID first, then steps in order. A trajectory with zero steps is
    /// accepted here; it cannot be mined, because mining needs a shared
    /// prefix.
    pub fn validate(&self) -> Result<(), TrajectoryValidationError> {
        if is_blank(&self.trajectory_id) {
            return Err(TrajectoryValidationError::EmptyTrajectoryId);
        }
        if let Some(index) = self.steps.iter().position(|step| is_blank(&step.content)) {
            return Err(TrajectoryValidationError::EmptyStepContent { index });
        }
        Ok(())
    }
}

/// True when `value` is empty or contains only whitespace (as `str::trim`
/// defines it, i.e. Unicode `White_Space`).
fn is_blank(value: &str) -> bool {
    value.trim().is_empty()
}

/// A semantic rule violated by a structurally valid trajectory document.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum TrajectoryValidationError {
    #[error("trajectory_id must not be empty or whitespace-only")]
    EmptyTrajectoryId,
    #[error("step {index} has empty or whitespace-only content")]
    EmptyStepContent { index: usize },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Step {
    pub kind: StepKind,
    pub content: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StepKind {
    Observation,
    Action,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Outcome {
    pub status: OutcomeStatus,
    pub verified: bool,
    pub evidence: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OutcomeStatus {
    Success,
    Failure,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DecisionFork {
    pub format: String,
    pub version: u32,
    pub task_id: String,
    pub fork_id: String,
    pub divergence_index: usize,
    pub shared_prefix: Vec<Step>,
    pub candidates: Vec<Candidate>,
}

impl DecisionFork {
    pub fn from_json(json: &str) -> Result<Self, FormatError> {
        let mut fork: Self =
            serde_json::from_str(json).map_err(FormatError::MalformedDecisionFork)?;
        if fork.format != DECISION_FORK_FORMAT {
            return Err(FormatError::UnsupportedFormat {
                expected: DECISION_FORK_FORMAT,
                actual: fork.format,
            });
        }
        if !matches!(fork.version, FORMAT_VERSION | DECISION_FORK_NWAY_VERSION) {
            return Err(FormatError::UnsupportedVersion {
                format: fork.format,
                version: fork.version,
            });
        }
        fork.validate()?;
        fork.canonicalize();
        Ok(fork)
    }

    /// The `fork_id` this fork must carry: `<task_id>@<divergence_index>`.
    pub fn expected_fork_id(&self) -> String {
        format!("{}@{}", self.task_id, self.divergence_index)
    }

    /// Put the candidates in canonical order: ascending `trajectory_id`,
    /// with outcome status (success first) as a tie-breaker.
    ///
    /// Candidates may arrive in any order; every fork this crate returns or
    /// serializes is in this order, so swapped input yields identical bytes.
    pub fn canonicalize(&mut self) {
        self.candidates
            .sort_by(|left, right| candidate_order_key(left).cmp(&candidate_order_key(right)));
    }

    /// Check the semantic rules a version 1 decision fork must satisfy.
    ///
    /// Rules are checked in a fixed order and the first violation is
    /// returned, so the same broken document always yields the same error.
    /// Per-candidate rules visit candidates in canonical order (see
    /// [`DecisionFork::canonicalize`]), so the result does not depend on the
    /// order the candidates are stored in. Step and outcome kinds are already
    /// constrained by deserialization.
    pub fn validate(&self) -> Result<(), ForkValidationError> {
        if self.task_id.is_empty() {
            return Err(ForkValidationError::EmptyTaskId);
        }
        if self.fork_id.is_empty() {
            return Err(ForkValidationError::EmptyForkId);
        }
        if self.candidates.len() < 2 {
            return Err(ForkValidationError::CandidateCount {
                count: self.candidates.len(),
            });
        }
        if self.candidates.len() > MAX_CANDIDATES {
            return Err(ForkValidationError::TooManyCandidates {
                count: self.candidates.len(),
                maximum: MAX_CANDIDATES,
            });
        }
        if (self.version == FORMAT_VERSION && self.candidates.len() != 2)
            || (self.version == DECISION_FORK_NWAY_VERSION && self.candidates.len() < 3)
        {
            return Err(ForkValidationError::VersionCandidateCount {
                version: self.version,
                count: self.candidates.len(),
            });
        }
        let mut candidates = self.candidates.iter().collect::<Vec<_>>();
        candidates
            .sort_by(|left, right| candidate_order_key(left).cmp(&candidate_order_key(right)));
        if candidates
            .iter()
            .any(|candidate| is_blank(&candidate.trajectory_id))
        {
            return Err(ForkValidationError::EmptyTrajectoryId);
        }
        for pair in candidates.windows(2) {
            if pair[0].trajectory_id == pair[1].trajectory_id {
                return Err(ForkValidationError::DuplicateTrajectoryId {
                    trajectory_id: pair[0].trajectory_id.clone(),
                });
            }
        }
        if self.divergence_index != self.shared_prefix.len() {
            return Err(ForkValidationError::DivergenceIndexMismatch {
                divergence_index: self.divergence_index,
                shared_prefix_len: self.shared_prefix.len(),
            });
        }
        if self.shared_prefix.is_empty() {
            return Err(ForkValidationError::EmptySharedPrefix);
        }
        self.validate_fork_id()?;
        if let Some(index) = self
            .shared_prefix
            .iter()
            .position(|step| is_blank(&step.content))
        {
            return Err(ForkValidationError::EmptyPrefixStepContent { index });
        }
        for candidate in &candidates {
            if is_blank(&candidate.action) {
                return Err(ForkValidationError::EmptyCandidateAction {
                    trajectory_id: candidate.trajectory_id.clone(),
                });
            }
        }
        for (index, candidate) in candidates.iter().enumerate() {
            if candidates[index + 1..]
                .iter()
                .any(|other| other.action == candidate.action)
            {
                return Err(ForkValidationError::IdenticalCandidateActions);
            }
        }
        for candidate in &candidates {
            if !candidate.hidden_outcome.verified {
                return Err(ForkValidationError::UnverifiedOutcome {
                    trajectory_id: candidate.trajectory_id.clone(),
                });
            }
        }
        let has_success = candidates
            .iter()
            .any(|candidate| candidate.hidden_outcome.status == OutcomeStatus::Success);
        let has_failure = candidates
            .iter()
            .any(|candidate| candidate.hidden_outcome.status == OutcomeStatus::Failure);
        if !has_success || !has_failure {
            return Err(ForkValidationError::NoContrastingOutcomes);
        }
        Ok(())
    }

    /// Check that `fork_id` is exactly `<task_id>@<divergence_index>`.
    ///
    /// The ID is split at its last `@`, so task IDs may themselves contain
    /// `@`. The index part must be ASCII digits written in canonical decimal
    /// form (no sign, no leading zeros), equal to `divergence_index`.
    fn validate_fork_id(&self) -> Result<(), ForkValidationError> {
        let Some((task_part, index_part)) = self.fork_id.rsplit_once('@') else {
            return Err(ForkValidationError::ForkIdMissingSeparator {
                fork_id: self.fork_id.clone(),
            });
        };
        if task_part != self.task_id {
            return Err(ForkValidationError::ForkIdTaskMismatch {
                fork_id: self.fork_id.clone(),
                task_id: self.task_id.clone(),
                expected: self.expected_fork_id(),
            });
        }
        if index_part.is_empty() || !index_part.bytes().all(|byte| byte.is_ascii_digit()) {
            return Err(ForkValidationError::ForkIdIndexNotInteger {
                fork_id: self.fork_id.clone(),
                found: index_part.to_owned(),
            });
        }
        if index_part != self.divergence_index.to_string() {
            return Err(ForkValidationError::ForkIdIndexMismatch {
                fork_id: self.fork_id.clone(),
                divergence_index: self.divergence_index,
                expected: self.expected_fork_id(),
            });
        }
        Ok(())
    }
}

/// Canonical candidate order key: `trajectory_id`, then outcome status.
fn candidate_order_key(candidate: &Candidate) -> (&str, OutcomeStatus) {
    (
        candidate.trajectory_id.as_str(),
        candidate.hidden_outcome.status,
    )
}

/// A semantic rule violated by a structurally valid decision-fork document.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum ForkValidationError {
    #[error("task_id must not be empty")]
    EmptyTaskId,
    #[error("fork_id must not be empty")]
    EmptyForkId,
    #[error("expected at least 2 candidates, found {count}")]
    CandidateCount { count: usize },
    #[error("decision-fork version {version} cannot contain {count} candidates")]
    VersionCandidateCount { version: u32, count: usize },
    #[error("expected at most {maximum} candidates, found {count}")]
    TooManyCandidates { count: usize, maximum: usize },
    #[error("candidate trajectory_id must not be empty or whitespace-only")]
    EmptyTrajectoryId,
    #[error("candidates share trajectory_id '{trajectory_id}'")]
    DuplicateTrajectoryId { trajectory_id: String },
    #[error(
        "divergence_index {divergence_index} does not equal shared_prefix length {shared_prefix_len}"
    )]
    DivergenceIndexMismatch {
        divergence_index: usize,
        shared_prefix_len: usize,
    },
    #[error("shared_prefix must contain at least one step")]
    EmptySharedPrefix,
    #[error("fork_id '{fork_id}' must have the form '<task_id>@<divergence_index>'")]
    ForkIdMissingSeparator { fork_id: String },
    #[error("fork_id '{fork_id}' does not match task_id '{task_id}'; expected '{expected}'")]
    ForkIdTaskMismatch {
        fork_id: String,
        task_id: String,
        expected: String,
    },
    #[error(
        "fork_id '{fork_id}' must end in a non-negative base-10 integer after its last '@', found '{found}'"
    )]
    ForkIdIndexNotInteger { fork_id: String, found: String },
    #[error(
        "fork_id '{fork_id}' does not match divergence_index {divergence_index}; expected '{expected}'"
    )]
    ForkIdIndexMismatch {
        fork_id: String,
        divergence_index: usize,
        expected: String,
    },
    #[error("shared_prefix step {index} has empty or whitespace-only content")]
    EmptyPrefixStepContent { index: usize },
    #[error("candidate '{trajectory_id}' has an empty or whitespace-only action")]
    EmptyCandidateAction { trajectory_id: String },
    #[error("candidate actions are identical, so there is no decision divergence")]
    IdenticalCandidateActions,
    #[error("candidate '{trajectory_id}' does not have a verified outcome")]
    UnverifiedOutcome { trajectory_id: String },
    #[error("candidate outcomes do not contrast; expected at least one success and one failure")]
    NoContrastingOutcomes,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Candidate {
    pub trajectory_id: String,
    pub action: String,
    pub hidden_outcome: Outcome,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PreferencePair<'a> {
    pub task_id: String,
    pub fork_id: String,
    pub shared_prefix: Cow<'a, [Step]>,
    pub chosen: String,
    pub rejected: String,
}

#[derive(Debug, Error)]
pub enum ExportError {
    #[error("preference export requires verified success and failure candidates")]
    RequiresVerifiedContrast,
    #[error("preference_pair requires exactly two candidates; found {count}")]
    RequiresPairwiseFork { count: usize },
    #[error("cannot export invalid decision fork: {0}")]
    InvalidFork(#[source] ForkValidationError),
    #[error("preference export would create {count} pairs; maximum is {maximum}")]
    TooManyPairs { count: usize, maximum: usize },
    #[error("preference pairs would clone more than {maximum} bytes")]
    PairsTooLarge { maximum: usize },
}

/// Convert a decision fork into one preference pair.
///
/// The verified-contrast check runs first and keeps reporting
/// [`ExportError::RequiresVerifiedContrast`]; any other semantic violation
/// is reported as [`ExportError::InvalidFork`].
pub fn preference_pair(fork: &DecisionFork) -> Result<PreferencePair<'_>, ExportError> {
    if fork.candidates.len() > 2 {
        return Err(ExportError::RequiresPairwiseFork {
            count: fork.candidates.len(),
        });
    }
    let pairs = preference_pairs(fork)?;
    if pairs.len() != 1 {
        return Err(ExportError::RequiresVerifiedContrast);
    }
    Ok(pairs.into_iter().next().expect("one preference pair"))
}

pub const MAX_PREFERENCE_PAIR_BYTES: usize = 64 * 1024 * 1024;

pub fn preference_pairs(fork: &DecisionFork) -> Result<Vec<PreferencePair<'_>>, ExportError> {
    if fork.candidates.len() < 2
        || fork
            .candidates
            .iter()
            .any(|candidate| !candidate.hidden_outcome.verified)
    {
        return Err(ExportError::RequiresVerifiedContrast);
    }
    let has_success = fork
        .candidates
        .iter()
        .any(|candidate| candidate.hidden_outcome.status == OutcomeStatus::Success);
    let has_failure = fork
        .candidates
        .iter()
        .any(|candidate| candidate.hidden_outcome.status == OutcomeStatus::Failure);
    if !has_success || !has_failure {
        return Err(ExportError::RequiresVerifiedContrast);
    }
    fork.validate().map_err(ExportError::InvalidFork)?;

    let mut candidates = fork.candidates.iter().collect::<Vec<_>>();
    candidates.sort_by(|left, right| candidate_order_key(left).cmp(&candidate_order_key(right)));
    let successes = candidates
        .iter()
        .filter(|candidate| candidate.hidden_outcome.status == OutcomeStatus::Success)
        .count();
    let failures = candidates.len() - successes;
    let pair_count = successes.saturating_mul(failures);
    if pair_count > MAX_PREFERENCE_PAIRS {
        return Err(ExportError::TooManyPairs {
            count: pair_count,
            maximum: MAX_PREFERENCE_PAIRS,
        });
    }
    // Every pair clones the task and fork ids and two actions, so estimate the
    // cloned bytes before allocating: the export output cap must bound memory.
    let mut estimated_bytes = 0_usize;
    for chosen in candidates
        .iter()
        .filter(|candidate| candidate.hidden_outcome.status == OutcomeStatus::Success)
    {
        for rejected in candidates
            .iter()
            .filter(|candidate| candidate.hidden_outcome.status == OutcomeStatus::Failure)
        {
            estimated_bytes = estimated_bytes
                .saturating_add(fork.task_id.len())
                .saturating_add(fork.fork_id.len())
                .saturating_add(chosen.action.len())
                .saturating_add(rejected.action.len());
        }
    }
    if estimated_bytes > MAX_PREFERENCE_PAIR_BYTES {
        return Err(ExportError::PairsTooLarge {
            maximum: MAX_PREFERENCE_PAIR_BYTES,
        });
    }
    let mut pairs = Vec::with_capacity(pair_count);
    for chosen in candidates
        .iter()
        .filter(|candidate| candidate.hidden_outcome.status == OutcomeStatus::Success)
    {
        for rejected in candidates
            .iter()
            .filter(|candidate| candidate.hidden_outcome.status == OutcomeStatus::Failure)
        {
            pairs.push(PreferencePair {
                task_id: fork.task_id.clone(),
                fork_id: fork.fork_id.clone(),
                shared_prefix: Cow::Borrowed(&fork.shared_prefix),
                chosen: chosen.action.clone(),
                rejected: rejected.action.clone(),
            });
        }
    }
    Ok(pairs)
}

pub fn preference_pair_jsonl(pair: &PreferencePair) -> Result<String, serde_json::Error> {
    preference_pairs_jsonl(std::slice::from_ref(pair))
}

pub fn preference_pairs_jsonl(pairs: &[PreferencePair]) -> Result<String, serde_json::Error> {
    let mut jsonl = String::new();
    for pair in pairs {
        jsonl.push_str(&serde_json::to_string(pair)?);
        jsonl.push('\n');
    }
    Ok(jsonl)
}

#[derive(Serialize)]
struct ChatMessage<'a> {
    role: &'static str,
    content: &'a str,
}

#[derive(Serialize)]
struct ChatPreference<'a> {
    task_id: &'a str,
    fork_id: &'a str,
    prompt: Vec<ChatMessage<'a>>,
    chosen: ChatMessage<'a>,
    rejected: ChatMessage<'a>,
}

pub fn preference_chat_jsonl(pairs: &[PreferencePair]) -> Result<String, serde_json::Error> {
    let mut jsonl = String::new();
    for pair in pairs {
        let prompt = pair
            .shared_prefix
            .iter()
            .map(|step| ChatMessage {
                role: match step.kind {
                    StepKind::Observation => "user",
                    StepKind::Action => "assistant",
                },
                content: &step.content,
            })
            .collect();
        let chat = ChatPreference {
            task_id: &pair.task_id,
            fork_id: &pair.fork_id,
            prompt,
            chosen: ChatMessage {
                role: "assistant",
                content: &pair.chosen,
            },
            rejected: ChatMessage {
                role: "assistant",
                content: &pair.rejected,
            },
        };
        jsonl.push_str(&serde_json::to_string(&chat)?);
        jsonl.push('\n');
    }
    Ok(jsonl)
}

pub fn preference_pairs_csv(pairs: &[PreferencePair]) -> String {
    let mut csv = "task_id,fork_id,chosen,rejected\n".to_owned();
    for pair in pairs {
        for field in [
            pair.task_id.as_str(),
            pair.fork_id.as_str(),
            pair.chosen.as_str(),
            pair.rejected.as_str(),
        ] {
            push_csv_field(&mut csv, field);
            csv.push(',');
        }
        csv.pop();
        csv.push('\n');
    }
    csv
}

fn push_csv_field(csv: &mut String, field: &str) {
    csv.push('"');
    for character in field.chars() {
        if character == '"' {
            csv.push('"');
        }
        csv.push(character);
    }
    csv.push('"');
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TaskQuality {
    pub task_id: String,
    pub forks: usize,
    pub attempts: usize,
    pub successes: usize,
    pub failures: usize,
    pub longest_shared_prefix: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OutcomeBalance {
    pub successes: usize,
    pub failures: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SharedPrefixStats {
    pub shortest: usize,
    pub longest: usize,
    pub total_steps: usize,
    pub longest_fork_ids: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DivergenceDepth {
    pub divergence_index: usize,
    pub forks: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InspectionReport {
    pub format: String,
    pub version: u32,
    pub forks: usize,
    pub valid_forks: usize,
    pub invalid_forks: usize,
    pub tasks: Vec<TaskQuality>,
    pub outcomes: OutcomeBalance,
    pub shared_prefix: SharedPrefixStats,
    pub divergence_depths: Vec<DivergenceDepth>,
    pub verified_candidates: usize,
    pub unverified_candidates: usize,
    pub preference_pairs: usize,
    pub label_leakage: Vec<String>,
}

pub fn inspect_dataset(
    forks: &[DecisionFork],
    preferences: &[serde_json::Value],
) -> InspectionReport {
    let mut tasks: BTreeMap<&str, TaskQuality> = BTreeMap::new();
    let mut depths: BTreeMap<usize, usize> = BTreeMap::new();
    let mut outcomes = OutcomeBalance {
        successes: 0,
        failures: 0,
    };
    let mut shared_prefix = SharedPrefixStats {
        shortest: usize::MAX,
        longest: 0,
        total_steps: 0,
        longest_fork_ids: Vec::new(),
    };
    let mut verified_candidates = 0;
    let mut unverified_candidates = 0;
    let mut invalid_forks = 0;
    for fork in forks {
        let task = tasks
            .entry(fork.task_id.as_str())
            .or_insert_with(|| TaskQuality {
                task_id: fork.task_id.clone(),
                forks: 0,
                attempts: 0,
                successes: 0,
                failures: 0,
                longest_shared_prefix: 0,
            });
        task.forks += 1;
        task.attempts = task.attempts.saturating_add(fork.candidates.len());
        task.longest_shared_prefix = task.longest_shared_prefix.max(fork.shared_prefix.len());
        *depths.entry(fork.divergence_index).or_default() += 1;
        let prefix_len = fork.shared_prefix.len();
        shared_prefix.shortest = shared_prefix.shortest.min(prefix_len);
        shared_prefix.total_steps = shared_prefix.total_steps.saturating_add(prefix_len);
        if prefix_len > shared_prefix.longest {
            shared_prefix.longest = prefix_len;
            shared_prefix.longest_fork_ids.clear();
        }
        if prefix_len == shared_prefix.longest {
            shared_prefix.longest_fork_ids.push(fork.fork_id.clone());
        }
        for candidate in &fork.candidates {
            match candidate.hidden_outcome.status {
                OutcomeStatus::Success => {
                    task.successes += 1;
                    outcomes.successes += 1;
                }
                OutcomeStatus::Failure => {
                    task.failures += 1;
                    outcomes.failures += 1;
                }
            }
            if candidate.hidden_outcome.verified {
                verified_candidates += 1;
            } else {
                unverified_candidates += 1;
            }
        }
        if fork.format != DECISION_FORK_FORMAT
            || !matches!(fork.version, FORMAT_VERSION | DECISION_FORK_NWAY_VERSION)
            || fork.validate().is_err()
        {
            invalid_forks += 1;
        }
    }

    if forks.is_empty() {
        shared_prefix.shortest = 0;
        shared_prefix.longest_fork_ids.clear();
    }
    shared_prefix.longest_fork_ids.sort();
    shared_prefix.longest_fork_ids.dedup();

    let mut label_leakage = Vec::new();
    for (index, preference) in preferences.iter().enumerate() {
        let line = index + 1;
        if let Err(error) = serde_json::from_value::<PreferencePair>(preference.clone()) {
            label_leakage.push(format!(
                "preference line {line} does not match the preference-pair schema: {error}"
            ));
        }
        collect_hidden_fields(preference, "$", line, &mut label_leakage);
        let fork = preference
            .get("fork_id")
            .and_then(serde_json::Value::as_str)
            .and_then(|fork_id| forks.iter().find(|fork| fork.fork_id == fork_id));
        if let Some(fork) = fork {
            let mut strings = Vec::new();
            collect_string_leaves(preference, &mut strings);
            for candidate in &fork.candidates {
                let evidence = &candidate.hidden_outcome.evidence;
                if !evidence.is_empty() && strings.iter().any(|value| value.contains(evidence)) {
                    label_leakage.push(format!(
                        "preference line {line} contains hidden evidence from fork '{}'",
                        fork.fork_id
                    ));
                }
            }
        }
    }
    label_leakage.sort();
    label_leakage.dedup();

    InspectionReport {
        format: "choicegraph.inspection-report".to_owned(),
        version: INSPECTION_REPORT_VERSION,
        forks: forks.len(),
        valid_forks: forks.len() - invalid_forks,
        invalid_forks,
        tasks: tasks.into_values().collect(),
        outcomes,
        shared_prefix,
        divergence_depths: depths
            .into_iter()
            .map(|(divergence_index, forks)| DivergenceDepth {
                divergence_index,
                forks,
            })
            .collect(),
        verified_candidates,
        unverified_candidates,
        preference_pairs: preferences.len(),
        label_leakage,
    }
}

fn collect_string_leaves<'a>(value: &'a serde_json::Value, leaves: &mut Vec<&'a str>) {
    match value {
        serde_json::Value::String(value) => leaves.push(value),
        serde_json::Value::Object(object) => {
            for child in object.values() {
                collect_string_leaves(child, leaves);
            }
        }
        serde_json::Value::Array(array) => {
            for child in array {
                collect_string_leaves(child, leaves);
            }
        }
        _ => {}
    }
}

fn collect_hidden_fields(
    value: &serde_json::Value,
    path: &str,
    line: usize,
    issues: &mut Vec<String>,
) {
    match value {
        serde_json::Value::Object(object) => {
            for (key, child) in object {
                let child_path = format!("{path}.{key}");
                if matches!(
                    key.as_str(),
                    "candidates"
                        | "hidden_outcome"
                        | "outcome"
                        | "evidence"
                        | "verified"
                        | "status"
                ) {
                    issues.push(format!(
                        "preference line {line} contains hidden label field '{child_path}'"
                    ));
                }
                collect_hidden_fields(child, &child_path, line, issues);
            }
        }
        serde_json::Value::Array(array) => {
            for (index, child) in array.iter().enumerate() {
                collect_hidden_fields(child, &format!("{path}[{index}]"), line, issues);
            }
        }
        _ => {}
    }
}

#[derive(Debug, Error)]
pub enum FormatError {
    #[error("malformed trajectory JSON: {0}")]
    MalformedTrajectory(#[source] serde_json::Error),
    #[error("malformed decision-fork JSON: {0}")]
    MalformedDecisionFork(#[source] serde_json::Error),
    #[error("unsupported format '{actual}'; expected '{expected}'")]
    UnsupportedFormat {
        expected: &'static str,
        actual: String,
    },
    #[error("unsupported {format} version {version}; supported version is {FORMAT_VERSION}")]
    UnsupportedVersion { format: String, version: u32 },
    #[error("invalid decision fork: {0}")]
    InvalidDecisionFork(#[from] ForkValidationError),
    #[error("invalid trajectory: {0}")]
    InvalidTrajectory(#[from] TrajectoryValidationError),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourcedTrajectory {
    pub source: String,
    pub trajectory: Trajectory,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SourceReference {
    pub path: String,
    pub trajectory_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ForkSources {
    pub fork_id: String,
    pub sources: Vec<SourceReference>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BatchError {
    pub task_id: String,
    pub sources: Vec<String>,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BatchMining {
    pub forks: Vec<DecisionFork>,
    pub sources: Vec<ForkSources>,
    pub errors: Vec<BatchError>,
    pub skipped: Vec<BatchError>,
}

#[derive(Debug, Error)]
#[non_exhaustive]
pub enum MineError {
    #[error("expected at least 2 trajectories, found {count}")]
    NotEnoughTrajectories { count: usize },
    #[error("invalid trajectory: {0}")]
    InvalidTrajectory(#[source] TrajectoryValidationError),
    #[error("trajectories are for different tasks: '{left}' and '{right}'")]
    TaskMismatch { left: String, right: String },
    #[error("trajectories do not have a common prefix")]
    NoCommonPrefix,
    #[error("trajectory branches never diverge")]
    NoDecisionDivergence,
    #[error("first divergence at step {index} is not exclusively between actions")]
    DivergenceIsNotAction { index: usize },
    #[error("trajectory '{trajectory_id}' does not have a verified outcome")]
    UnverifiedOutcome { trajectory_id: String },
    #[error("trajectory outcomes do not contrast")]
    NoContrastingOutcomes,
    #[error("mined decision fork is invalid: {0}")]
    InvalidFork(#[source] ForkValidationError),
}

pub fn content_free_format_error(error: &FormatError) -> String {
    match error {
        FormatError::MalformedTrajectory(error) => format!(
            "malformed trajectory JSON: {}",
            content_free_json_error(error)
        ),
        FormatError::MalformedDecisionFork(error) => format!(
            "malformed decision-fork JSON: {}",
            content_free_json_error(error)
        ),
        FormatError::UnsupportedFormat { expected, .. } => {
            format!("unsupported format; expected '{expected}'")
        }
        FormatError::UnsupportedVersion { version, .. } => {
            format!("unsupported format version {version}")
        }
        FormatError::InvalidDecisionFork(error) => {
            format!("invalid decision fork: {}", content_free_fork_error(error))
        }
        FormatError::InvalidTrajectory(error) => format!("invalid trajectory: {error}"),
    }
}

pub fn content_free_json_error(error: &serde_json::Error) -> String {
    let category = match error.classify() {
        serde_json::error::Category::Io => "JSON input/output error",
        serde_json::error::Category::Syntax => "invalid JSON syntax",
        serde_json::error::Category::Data => "record data does not match the selected schema",
        serde_json::error::Category::Eof => "unexpected end of JSON",
    };
    format!(
        "{category} at line {}, column {}",
        error.line(),
        error.column()
    )
}

pub fn content_free_mine_error(error: &MineError) -> String {
    match error {
        MineError::NotEnoughTrajectories { count } => {
            format!("expected at least 2 trajectories, found {count}")
        }
        MineError::InvalidTrajectory(error) => format!("invalid trajectory: {error}"),
        MineError::TaskMismatch { .. } => "trajectories are for different tasks".to_owned(),
        MineError::NoCommonPrefix => "trajectories do not have a common prefix".to_owned(),
        MineError::NoDecisionDivergence => "trajectory branches never diverge".to_owned(),
        MineError::DivergenceIsNotAction { index } => {
            format!("first divergence at step {index} is not exclusively between actions")
        }
        MineError::UnverifiedOutcome { .. } => {
            "a trajectory does not have a verified outcome".to_owned()
        }
        MineError::NoContrastingOutcomes => "trajectory outcomes do not contrast".to_owned(),
        MineError::InvalidFork(error) => format!(
            "mined decision fork is invalid: {}",
            content_free_fork_error(error)
        ),
    }
}

fn content_free_fork_error(error: &ForkValidationError) -> String {
    match error {
        ForkValidationError::EmptyTaskId => "task_id must not be empty".to_owned(),
        ForkValidationError::EmptyForkId => "fork_id must not be empty".to_owned(),
        ForkValidationError::CandidateCount { count } => {
            format!("expected at least 2 candidates, found {count}")
        }
        ForkValidationError::VersionCandidateCount { version, count } => {
            format!("decision-fork version {version} cannot contain {count} candidates")
        }
        ForkValidationError::TooManyCandidates { count, maximum } => {
            format!("expected at most {maximum} candidates, found {count}")
        }
        ForkValidationError::EmptyTrajectoryId => {
            "candidate trajectory_id must not be empty or whitespace-only".to_owned()
        }
        ForkValidationError::DuplicateTrajectoryId { .. } => {
            "candidates share a trajectory_id".to_owned()
        }
        ForkValidationError::DivergenceIndexMismatch {
            divergence_index,
            shared_prefix_len,
        } => format!(
            "divergence_index {divergence_index} does not equal shared_prefix length {shared_prefix_len}"
        ),
        ForkValidationError::EmptySharedPrefix => {
            "shared_prefix must contain at least one step".to_owned()
        }
        ForkValidationError::ForkIdMissingSeparator { .. }
        | ForkValidationError::ForkIdTaskMismatch { .. }
        | ForkValidationError::ForkIdIndexNotInteger { .. }
        | ForkValidationError::ForkIdIndexMismatch { .. } => {
            "fork_id does not match the canonical task_id and divergence_index".to_owned()
        }
        ForkValidationError::EmptyPrefixStepContent { index } => {
            format!("shared_prefix step {index} has empty or whitespace-only content")
        }
        ForkValidationError::EmptyCandidateAction { .. } => {
            "a candidate has an empty or whitespace-only action".to_owned()
        }
        ForkValidationError::IdenticalCandidateActions => {
            "candidate actions are identical, so there is no decision divergence".to_owned()
        }
        ForkValidationError::UnverifiedOutcome { .. } => {
            "a candidate does not have a verified outcome".to_owned()
        }
        ForkValidationError::NoContrastingOutcomes => {
            "candidate outcomes do not contrast; expected at least one success and one failure"
                .to_owned()
        }
    }
}

/// Mine the first action divergence from two trajectories.
pub fn mine_pair(left: &Trajectory, right: &Trajectory) -> Result<DecisionFork, MineError> {
    mine_all(vec![left, right])
}

pub fn mine_trajectories(trajectories: &[Trajectory]) -> Result<DecisionFork, MineError> {
    mine_all(trajectories.iter().collect())
}

fn mine_all(mut trajectories: Vec<&Trajectory>) -> Result<DecisionFork, MineError> {
    if trajectories.len() < 2 {
        return Err(MineError::NotEnoughTrajectories {
            count: trajectories.len(),
        });
    }
    let task_id = &trajectories[0].task_id;
    if let Some(other) = trajectories
        .iter()
        .find(|trajectory| trajectory.task_id != *task_id)
    {
        return Err(MineError::TaskMismatch {
            left: task_id.clone(),
            right: other.task_id.clone(),
        });
    }
    trajectories.sort_by(|left, right| {
        (left.trajectory_id.as_str(), left.outcome.status)
            .cmp(&(right.trajectory_id.as_str(), right.outcome.status))
    });

    for trajectory in &trajectories {
        trajectory
            .validate()
            .map_err(MineError::InvalidTrajectory)?;
        if !trajectory.outcome.verified {
            return Err(MineError::UnverifiedOutcome {
                trajectory_id: trajectory.trajectory_id.clone(),
            });
        }
    }
    let has_success = trajectories
        .iter()
        .any(|trajectory| trajectory.outcome.status == OutcomeStatus::Success);
    let has_failure = trajectories
        .iter()
        .any(|trajectory| trajectory.outcome.status == OutcomeStatus::Failure);
    if !has_success || !has_failure {
        return Err(MineError::NoContrastingOutcomes);
    }

    let first = trajectories[0];
    let minimum_len = trajectories
        .iter()
        .map(|trajectory| trajectory.steps.len())
        .min()
        .expect("at least two trajectories");
    let mut divergence_index = 0;
    while divergence_index < minimum_len
        && trajectories
            .iter()
            .all(|trajectory| trajectory.steps[divergence_index] == first.steps[divergence_index])
    {
        divergence_index += 1;
    }
    if divergence_index == 0 {
        return Err(MineError::NoCommonPrefix);
    }
    if trajectories
        .iter()
        .any(|trajectory| trajectory.steps.len() == divergence_index)
    {
        return Err(MineError::NoDecisionDivergence);
    }
    if trajectories
        .iter()
        .any(|trajectory| trajectory.steps[divergence_index].kind != StepKind::Action)
    {
        return Err(MineError::DivergenceIsNotAction {
            index: divergence_index,
        });
    }

    let mut fork = DecisionFork {
        format: DECISION_FORK_FORMAT.to_owned(),
        version: if trajectories.len() == 2 {
            FORMAT_VERSION
        } else {
            DECISION_FORK_NWAY_VERSION
        },
        task_id: first.task_id.clone(),
        fork_id: String::new(),
        divergence_index,
        shared_prefix: first.steps[..divergence_index].to_vec(),
        candidates: trajectories
            .iter()
            .map(|trajectory| Candidate {
                trajectory_id: trajectory.trajectory_id.clone(),
                action: trajectory.steps[divergence_index].content.clone(),
                hidden_outcome: trajectory.outcome.clone(),
            })
            .collect(),
    };
    fork.fork_id = fork.expected_fork_id();
    fork.canonicalize();
    fork.validate().map_err(MineError::InvalidFork)?;
    Ok(fork)
}

pub fn mine_batch(trajectories: &[SourcedTrajectory]) -> BatchMining {
    let mut grouped: BTreeMap<&str, Vec<&SourcedTrajectory>> = BTreeMap::new();
    for sourced in trajectories {
        grouped
            .entry(sourced.trajectory.task_id.as_str())
            .or_default()
            .push(sourced);
    }

    let mut batch = BatchMining {
        forks: Vec::new(),
        sources: Vec::new(),
        errors: Vec::new(),
        skipped: Vec::new(),
    };
    for (task_id, mut group) in grouped {
        group.sort_by(|left, right| {
            (left.trajectory.trajectory_id.as_str(), left.source.as_str()).cmp(&(
                right.trajectory.trajectory_id.as_str(),
                right.source.as_str(),
            ))
        });
        let sources = || {
            let mut sources = group
                .iter()
                .map(|sourced| sourced.source.clone())
                .collect::<Vec<_>>();
            sources.sort();
            sources
        };
        if group.len() < 2 {
            batch.errors.push(BatchError {
                task_id: task_id.to_owned(),
                sources: sources(),
                message: format!(
                    "expected at least 2 trajectories for one task, found {}",
                    group.len()
                ),
            });
            continue;
        }
        let group_result = mine_all(group.iter().map(|sourced| &sourced.trajectory).collect());
        let (result, skipped) = match group_result {
            Ok(fork) => (Ok(fork), Vec::new()),
            Err(group_error) => {
                let mut fallback = None;
                for left in 0..group.len() {
                    for right in left + 1..group.len() {
                        if let Ok(fork) =
                            mine_all(vec![&group[left].trajectory, &group[right].trajectory])
                        {
                            fallback = Some((left, right, fork));
                            break;
                        }
                    }
                    if fallback.is_some() {
                        break;
                    }
                }
                if let Some((left, right, fork)) = fallback {
                    let skipped = group
                        .iter()
                        .enumerate()
                        .filter(|(index, _)| *index != left && *index != right)
                        .map(|(_, sourced)| BatchError {
                            task_id: task_id.to_owned(),
                            sources: vec![sourced.source.clone()],
                            message: format!(
                                "skipped after mining all attempts failed: {}",
                                content_free_mine_error(&group_error)
                            ),
                        })
                        .collect();
                    (Ok(fork), skipped)
                } else {
                    (Err(group_error), Vec::new())
                }
            }
        };
        batch.skipped.extend(skipped);
        match result {
            Ok(fork) => {
                let references = fork
                    .candidates
                    .iter()
                    .map(|candidate| {
                        let sourced = group
                            .iter()
                            .find(|sourced| {
                                sourced.trajectory.trajectory_id == candidate.trajectory_id
                            })
                            .expect("candidate came from this group");
                        SourceReference {
                            path: sourced.source.clone(),
                            trajectory_id: candidate.trajectory_id.clone(),
                        }
                    })
                    .collect();
                batch.sources.push(ForkSources {
                    fork_id: fork.fork_id.clone(),
                    sources: references,
                });
                batch.forks.push(fork);
            }
            Err(error) => batch.errors.push(BatchError {
                task_id: task_id.to_owned(),
                sources: sources(),
                message: content_free_mine_error(&error),
            }),
        }
    }
    batch
        .forks
        .sort_by(|left, right| left.fork_id.cmp(&right.fork_id));
    batch
        .sources
        .sort_by(|left, right| left.fork_id.cmp(&right.fork_id));
    batch.errors.sort_by(|left, right| {
        (&left.task_id, &left.sources, &left.message).cmp(&(
            &right.task_id,
            &right.sources,
            &right.message,
        ))
    });
    batch.skipped.sort_by(|left, right| {
        (&left.task_id, &left.sources, &left.message).cmp(&(
            &right.task_id,
            &right.sources,
            &right.message,
        ))
    });
    batch
}

#[derive(Debug, Error)]
pub enum DatasetError {
    #[error("invalid decision fork in dataset: {0}")]
    InvalidFork(#[from] FormatError),
    #[error("conflicting decision forks share fork_id '{fork_id}'")]
    ConflictingFork { fork_id: String },
    #[error("could not serialize decision-fork dataset: {0}")]
    Serialize(#[from] serde_json::Error),
}

pub fn dedup_forks(forks: &[DecisionFork]) -> Result<Vec<DecisionFork>, DatasetError> {
    let mut unique = BTreeMap::new();
    for fork in forks {
        let mut fork = fork.clone();
        fork.canonicalize();
        let json = serde_json::to_string(&fork)?;
        let fork = DecisionFork::from_json(&json)?;
        if let Some(existing) = unique.insert(fork.fork_id.clone(), fork.clone()) {
            if existing != fork {
                return Err(DatasetError::ConflictingFork {
                    fork_id: fork.fork_id,
                });
            }
        }
    }
    Ok(unique.into_values().collect())
}

pub fn decision_forks_jsonl(forks: &[DecisionFork]) -> Result<String, DatasetError> {
    let mut jsonl = String::new();
    for fork in dedup_forks(forks)? {
        jsonl.push_str(&serde_json::to_string(&fork)?);
        jsonl.push('\n');
    }
    Ok(jsonl)
}

/// Return the number of exactly matching steps at the start of two trajectories.
pub fn common_prefix(left: &Trajectory, right: &Trajectory) -> usize {
    left.steps
        .iter()
        .zip(&right.steps)
        .take_while(|(left_step, right_step)| left_step == right_step)
        .count()
}
