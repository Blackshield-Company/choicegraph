use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::{FORMAT_VERSION, Outcome, Step, TRAJECTORY_FORMAT, Trajectory};

pub const MAX_GENERIC_LOG_BYTES: usize = 16 * 1024 * 1024;
pub const MAX_GENERIC_LOG_RECORDS: usize = 10_000;
pub const MAX_GENERIC_LOG_LINE_BYTES: usize = 2 * 1024 * 1024;
pub const MAX_GENERIC_LOG_STEPS: usize = 4_096;
pub const MAX_GENERIC_LOG_ID_BYTES: usize = 4_096;
pub const MAX_GENERIC_LOG_TEXT_BYTES: usize = 1024 * 1024;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct GenericLogRecord {
    task_id: String,
    trajectory_id: String,
    steps: Vec<Step>,
    outcome: Outcome,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConversionIssue {
    pub line: usize,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConversionReport {
    pub format: String,
    pub version: u32,
    pub records: usize,
    pub converted: usize,
    pub issues: Vec<ConversionIssue>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Conversion {
    pub trajectories: Vec<Trajectory>,
    pub report: ConversionReport,
}

#[derive(Debug, Error)]
pub enum ConversionError {
    #[error("generic log input exceeds {maximum} bytes")]
    InputTooLarge { actual: usize, maximum: usize },
    #[error("generic log input is not valid UTF-8")]
    InvalidUtf8,
    #[error("generic log input has more than {maximum} non-blank records")]
    TooManyRecords { maximum: usize },
}

pub fn convert_generic_jsonl(input: &[u8]) -> Result<Conversion, ConversionError> {
    if input.len() > MAX_GENERIC_LOG_BYTES {
        return Err(ConversionError::InputTooLarge {
            actual: input.len(),
            maximum: MAX_GENERIC_LOG_BYTES,
        });
    }
    let text = std::str::from_utf8(input).map_err(|_| ConversionError::InvalidUtf8)?;
    let mut issues = Vec::new();
    let mut records = 0;
    let mut identities = BTreeMap::<(String, String), Vec<(usize, &str, Trajectory)>>::new();

    for (index, line) in text.split('\n').enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        records += 1;
        if records > MAX_GENERIC_LOG_RECORDS {
            return Err(ConversionError::TooManyRecords {
                maximum: MAX_GENERIC_LOG_RECORDS,
            });
        }
        let line_number = index + 1;
        if line.len() > MAX_GENERIC_LOG_LINE_BYTES {
            issues.push(ConversionIssue {
                line: line_number,
                message: format!(
                    "record is {} bytes; maximum is {MAX_GENERIC_LOG_LINE_BYTES}",
                    line.len()
                ),
            });
            continue;
        }
        let converted = serde_json::from_str::<GenericLogRecord>(line)
            .map_err(|error| {
                let category = match error.classify() {
                    serde_json::error::Category::Io => "JSON input/output error",
                    serde_json::error::Category::Syntax => "invalid JSON syntax",
                    serde_json::error::Category::Data => {
                        "record data does not match generic schema"
                    }
                    serde_json::error::Category::Eof => "unexpected end of JSON",
                };
                format!("{category} at column {}", error.column())
            })
            .and_then(convert_record);
        match converted {
            Ok(trajectory) => {
                let identity = (trajectory.task_id.clone(), trajectory.trajectory_id.clone());
                identities
                    .entry(identity)
                    .or_default()
                    .push((line_number, line, trajectory));
            }
            Err(message) => issues.push(ConversionIssue {
                line: line_number,
                message,
            }),
        }
    }

    let mut trajectories = Vec::new();
    for (_, duplicates) in identities {
        if duplicates.iter().all(|(_, raw, _)| *raw == duplicates[0].1) {
            let mut duplicates = duplicates.into_iter();
            trajectories.push(duplicates.next().expect("one record").2);
            for (line, _, _) in duplicates {
                issues.push(ConversionIssue {
                    line,
                    message: "duplicate task_id and trajectory_id".to_owned(),
                });
            }
        } else {
            for (line, _, _) in duplicates {
                issues.push(ConversionIssue {
                    line,
                    message: "conflicting duplicate task_id and trajectory_id".to_owned(),
                });
            }
        }
    }
    trajectories.sort_by(|left, right| {
        (&left.task_id, &left.trajectory_id).cmp(&(&right.task_id, &right.trajectory_id))
    });
    issues.sort_by_key(|issue| issue.line);
    let report = ConversionReport {
        format: "choicegraph.conversion-report".to_owned(),
        version: FORMAT_VERSION,
        records,
        converted: trajectories.len(),
        issues,
    };
    Ok(Conversion {
        trajectories,
        report,
    })
}

fn convert_record(record: GenericLogRecord) -> Result<Trajectory, String> {
    if record.task_id.trim().is_empty() {
        return Err("task_id must not be empty or whitespace-only".to_owned());
    }
    for (name, value) in [
        ("task_id", &record.task_id),
        ("trajectory_id", &record.trajectory_id),
    ] {
        if value.len() > MAX_GENERIC_LOG_ID_BYTES {
            return Err(format!(
                "{name} is {} bytes; maximum is {MAX_GENERIC_LOG_ID_BYTES}",
                value.len()
            ));
        }
    }
    if record.steps.len() > MAX_GENERIC_LOG_STEPS {
        return Err(format!(
            "record has {} steps; maximum is {MAX_GENERIC_LOG_STEPS}",
            record.steps.len()
        ));
    }
    if let Some((index, step)) = record
        .steps
        .iter()
        .enumerate()
        .find(|(_, step)| step.content.len() > MAX_GENERIC_LOG_TEXT_BYTES)
    {
        return Err(format!(
            "step {index} content is {} bytes; maximum is {MAX_GENERIC_LOG_TEXT_BYTES}",
            step.content.len()
        ));
    }
    if record.outcome.evidence.len() > MAX_GENERIC_LOG_TEXT_BYTES {
        return Err(format!(
            "evidence is {} bytes; maximum is {MAX_GENERIC_LOG_TEXT_BYTES}",
            record.outcome.evidence.len()
        ));
    }
    let trajectory = Trajectory {
        format: TRAJECTORY_FORMAT.to_owned(),
        version: FORMAT_VERSION,
        task_id: record.task_id,
        trajectory_id: record.trajectory_id,
        steps: record.steps,
        outcome: record.outcome,
    };
    trajectory
        .validate()
        .map_err(|error| format!("invalid trajectory: {error}"))?;
    Ok(trajectory)
}

pub fn native_trajectories_jsonl(trajectories: &[Trajectory]) -> Result<String, serde_json::Error> {
    let mut jsonl = String::new();
    for trajectory in trajectories {
        jsonl.push_str(&serde_json::to_string(trajectory)?);
        jsonl.push('\n');
    }
    Ok(jsonl)
}
