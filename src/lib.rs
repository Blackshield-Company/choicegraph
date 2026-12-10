use serde::{Deserialize, Serialize};
use thiserror::Error;

pub const TRAJECTORY_FORMAT: &str = "choicegraph.trajectory";
pub const DECISION_FORK_FORMAT: &str = "choicegraph.decision-fork";
pub const FORMAT_VERSION: u32 = 1;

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
        Ok(trajectory)
    }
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
        let fork: Self = serde_json::from_str(json).map_err(FormatError::MalformedDecisionFork)?;
        if fork.format != DECISION_FORK_FORMAT {
            return Err(FormatError::UnsupportedFormat {
                expected: DECISION_FORK_FORMAT,
                actual: fork.format,
            });
        }
        if fork.version != FORMAT_VERSION {
            return Err(FormatError::UnsupportedVersion {
                format: fork.format,
                version: fork.version,
            });
        }
        fork.validate()?;
        Ok(fork)
    }

    /// Check the semantic rules a version 1 decision fork must satisfy.
    ///
    /// Rules are checked in a fixed order and the first violation is
    /// returned, so the same broken document always yields the same error.
    /// Step and outcome kinds are already constrained by deserialization.
    pub fn validate(&self) -> Result<(), ForkValidationError> {
        if self.task_id.is_empty() {
            return Err(ForkValidationError::EmptyTaskId);
        }
        if self.fork_id.is_empty() {
            return Err(ForkValidationError::EmptyForkId);
        }
        let [first, second] = self.candidates.as_slice() else {
            return Err(ForkValidationError::CandidateCount {
                count: self.candidates.len(),
            });
        };
        if first.trajectory_id == second.trajectory_id {
            return Err(ForkValidationError::DuplicateTrajectoryId {
                trajectory_id: first.trajectory_id.clone(),
            });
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
        for candidate in [first, second] {
            if candidate.action.is_empty() {
                return Err(ForkValidationError::EmptyCandidateAction {
                    trajectory_id: candidate.trajectory_id.clone(),
                });
            }
        }
        if first.action == second.action {
            return Err(ForkValidationError::IdenticalCandidateActions);
        }
        for candidate in [first, second] {
            if !candidate.hidden_outcome.verified {
                return Err(ForkValidationError::UnverifiedOutcome {
                    trajectory_id: candidate.trajectory_id.clone(),
                });
            }
        }
        if first.hidden_outcome.status == second.hidden_outcome.status {
            return Err(ForkValidationError::NoContrastingOutcomes);
        }
        Ok(())
    }
}

/// A semantic rule violated by a structurally valid decision-fork document.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum ForkValidationError {
    #[error("task_id must not be empty")]
    EmptyTaskId,
    #[error("fork_id must not be empty")]
    EmptyForkId,
    #[error("expected exactly 2 candidates, found {count}")]
    CandidateCount { count: usize },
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
    #[error("candidate '{trajectory_id}' has an empty action")]
    EmptyCandidateAction { trajectory_id: String },
    #[error("candidate actions are identical, so there is no decision divergence")]
    IdenticalCandidateActions,
    #[error("candidate '{trajectory_id}' does not have a verified outcome")]
    UnverifiedOutcome { trajectory_id: String },
    #[error("candidate outcomes do not contrast; expected one success and one failure")]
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
pub struct PreferencePair {
    pub task_id: String,
    pub fork_id: String,
    pub shared_prefix: Vec<Step>,
    pub chosen: String,
    pub rejected: String,
}

#[derive(Debug, Error)]
pub enum ExportError {
    #[error("preference export requires one verified success and one verified failure")]
    RequiresVerifiedContrast,
    #[error("cannot export invalid decision fork: {0}")]
    InvalidFork(#[source] ForkValidationError),
}

/// Convert a decision fork into one preference pair.
///
/// The verified-contrast check runs first and keeps reporting
/// [`ExportError::RequiresVerifiedContrast`]; any other semantic violation
/// is reported as [`ExportError::InvalidFork`].
pub fn preference_pair(fork: &DecisionFork) -> Result<PreferencePair, ExportError> {
    if fork.candidates.len() != 2
        || fork
            .candidates
            .iter()
            .any(|candidate| !candidate.hidden_outcome.verified)
    {
        return Err(ExportError::RequiresVerifiedContrast);
    }
    let chosen = fork
        .candidates
        .iter()
        .find(|candidate| candidate.hidden_outcome.status == OutcomeStatus::Success)
        .ok_or(ExportError::RequiresVerifiedContrast)?;
    let rejected = fork
        .candidates
        .iter()
        .find(|candidate| candidate.hidden_outcome.status == OutcomeStatus::Failure)
        .ok_or(ExportError::RequiresVerifiedContrast)?;
    fork.validate().map_err(ExportError::InvalidFork)?;

    Ok(PreferencePair {
        task_id: fork.task_id.clone(),
        fork_id: fork.fork_id.clone(),
        shared_prefix: fork.shared_prefix.clone(),
        chosen: chosen.action.clone(),
        rejected: rejected.action.clone(),
    })
}

pub fn preference_pair_jsonl(pair: &PreferencePair) -> Result<String, serde_json::Error> {
    let mut json = serde_json::to_string(pair)?;
    json.push('\n');
    Ok(json)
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
}

#[derive(Debug, Error)]
pub enum MineError {
    #[error("trajectories are for different tasks: '{left}' and '{right}'")]
    TaskMismatch { left: String, right: String },
    #[error("trajectories do not have a common prefix")]
    NoCommonPrefix,
    #[error("trajectory branches never diverge")]
    NoDecisionDivergence,
    #[error("first divergence at step {index} is not between two actions")]
    DivergenceIsNotAction { index: usize },
    #[error("trajectory '{trajectory_id}' does not have a verified outcome")]
    UnverifiedOutcome { trajectory_id: String },
    #[error("trajectory outcomes do not contrast")]
    NoContrastingOutcomes,
    #[error("mined decision fork is invalid: {0}")]
    InvalidFork(#[source] ForkValidationError),
}

/// Mine the first action divergence from two trajectories.
pub fn mine_pair(left: &Trajectory, right: &Trajectory) -> Result<DecisionFork, MineError> {
    if left.task_id != right.task_id {
        return Err(MineError::TaskMismatch {
            left: left.task_id.clone(),
            right: right.task_id.clone(),
        });
    }
    let (left, right) = if (left.trajectory_id.as_str(), left.outcome.status)
        <= (right.trajectory_id.as_str(), right.outcome.status)
    {
        (left, right)
    } else {
        (right, left)
    };

    for trajectory in [left, right] {
        if !trajectory.outcome.verified {
            return Err(MineError::UnverifiedOutcome {
                trajectory_id: trajectory.trajectory_id.clone(),
            });
        }
    }
    if left.outcome.status == right.outcome.status {
        return Err(MineError::NoContrastingOutcomes);
    }

    let divergence_index = common_prefix(left, right);
    if divergence_index == 0 {
        return Err(MineError::NoCommonPrefix);
    }
    let left_action = left
        .steps
        .get(divergence_index)
        .ok_or(MineError::NoDecisionDivergence)?;
    let right_action = right
        .steps
        .get(divergence_index)
        .ok_or(MineError::NoDecisionDivergence)?;
    if left_action.kind != StepKind::Action || right_action.kind != StepKind::Action {
        return Err(MineError::DivergenceIsNotAction {
            index: divergence_index,
        });
    }

    let fork = DecisionFork {
        format: DECISION_FORK_FORMAT.to_owned(),
        version: FORMAT_VERSION,
        task_id: left.task_id.clone(),
        fork_id: format!("{}@{divergence_index}", left.task_id),
        divergence_index,
        shared_prefix: left.steps[..divergence_index].to_vec(),
        candidates: vec![
            Candidate {
                trajectory_id: left.trajectory_id.clone(),
                action: left_action.content.clone(),
                hidden_outcome: left.outcome.clone(),
            },
            Candidate {
                trajectory_id: right.trajectory_id.clone(),
                action: right_action.content.clone(),
                hidden_outcome: right.outcome.clone(),
            },
        ],
    };
    // Never emit a fork that `DecisionFork::from_json` would reject.
    fork.validate().map_err(MineError::InvalidFork)?;
    Ok(fork)
}

/// Return the number of exactly matching steps at the start of two trajectories.
pub fn common_prefix(left: &Trajectory, right: &Trajectory) -> usize {
    left.steps
        .iter()
        .zip(&right.steps)
        .take_while(|(left_step, right_step)| left_step == right_step)
        .count()
}
