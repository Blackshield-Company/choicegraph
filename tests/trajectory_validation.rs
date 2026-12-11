use choicegraph::{FormatError, Trajectory, TrajectoryValidationError};
use serde_json::{Value, json};

/// A valid trajectory document.
fn valid_trajectory() -> Value {
    json!({
        "format": "choicegraph.trajectory",
        "version": 1,
        "task_id": "task-1",
        "trajectory_id": "successful-attempt",
        "steps": [
            { "kind": "observation", "content": "The repository has a failing test." },
            { "kind": "action", "content": "Read the failing test." },
            { "kind": "observation", "content": "The parser rejects empty input." },
            { "kind": "action", "content": "Add an empty-input guard." }
        ],
        "outcome": {
            "status": "success",
            "verified": true,
            "evidence": "verified result for successful-attempt"
        }
    })
}

fn load(trajectory: &Value) -> Result<Trajectory, FormatError> {
    Trajectory::from_json(&serde_json::to_string(trajectory).expect("trajectory JSON"))
}

/// Load a broken trajectory and return its validation error and message.
fn rejection(trajectory: &Value) -> (TrajectoryValidationError, String) {
    match load(trajectory) {
        Err(FormatError::InvalidTrajectory(error)) => {
            let message = FormatError::InvalidTrajectory(error.clone()).to_string();
            (error, message)
        }
        other => panic!("expected an invalid-trajectory error, got {other:?}"),
    }
}

const BLANKS: [&str; 6] = ["", " ", "   ", "\t\n", "\u{00A0}", "\u{3000}\u{2003}"];

#[test]
fn accepts_a_valid_trajectory() {
    let trajectory = load(&valid_trajectory()).expect("valid trajectory");
    assert_eq!(trajectory.validate(), Ok(()));
}

#[test]
fn rejects_an_empty_or_whitespace_only_trajectory_id_at_load() {
    for blank in BLANKS {
        let mut trajectory = valid_trajectory();
        trajectory["trajectory_id"] = json!(blank);

        let (error, message) = rejection(&trajectory);
        assert_eq!(
            error,
            TrajectoryValidationError::EmptyTrajectoryId,
            "{blank:?}"
        );
        assert_eq!(
            message,
            "invalid trajectory: trajectory_id must not be empty or whitespace-only"
        );
    }
}

#[test]
fn rejects_empty_or_whitespace_only_step_content_at_load() {
    for blank in BLANKS {
        for index in [0, 1, 3] {
            let mut trajectory = valid_trajectory();
            trajectory["steps"][index]["content"] = json!(blank);

            let (error, message) = rejection(&trajectory);
            assert_eq!(
                error,
                TrajectoryValidationError::EmptyStepContent { index },
                "{blank:?} at step {index}"
            );
            assert_eq!(
                message,
                format!("invalid trajectory: step {index} has empty or whitespace-only content")
            );
        }
    }
}

#[test]
fn reports_the_first_violation_in_a_fixed_order() {
    let mut trajectory = valid_trajectory();
    trajectory["trajectory_id"] = json!(" ");
    trajectory["steps"][2]["content"] = json!("");
    trajectory["steps"][1]["content"] = json!("\t");
    assert_eq!(
        rejection(&trajectory).0,
        TrajectoryValidationError::EmptyTrajectoryId
    );

    trajectory["trajectory_id"] = json!("successful-attempt");
    assert_eq!(
        rejection(&trajectory).0,
        TrajectoryValidationError::EmptyStepContent { index: 1 }
    );
}

#[test]
fn checks_format_and_version_before_semantic_rules() {
    let mut trajectory = valid_trajectory();
    trajectory["trajectory_id"] = json!("");
    trajectory["version"] = json!(2);

    assert!(matches!(
        load(&trajectory),
        Err(FormatError::UnsupportedVersion { version: 2, .. })
    ));
}

#[test]
fn keeps_non_blank_values_with_surrounding_whitespace_exactly() {
    let mut trajectory = valid_trajectory();
    trajectory["trajectory_id"] = json!(" attempt ");
    trajectory["steps"][0]["content"] = json!("\n  indented observation\n");

    let loaded = load(&trajectory).expect("non-blank values are valid");
    assert_eq!(loaded.trajectory_id, " attempt ");
    assert_eq!(loaded.steps[0].content, "\n  indented observation\n");
}

#[test]
fn rejects_unknown_fields_and_step_kinds() {
    let mut unknown = valid_trajectory();
    unknown["unexpected"] = json!(true);
    assert!(matches!(
        load(&unknown),
        Err(FormatError::MalformedTrajectory(_))
    ));

    let mut unknown_step = valid_trajectory();
    unknown_step["steps"][0]["kind"] = json!("thought");
    let error = load(&unknown_step).expect_err("unknown step kind");
    assert!(matches!(error, FormatError::MalformedTrajectory(_)));
    assert!(error.to_string().contains("unknown variant `thought`"));
}

#[test]
fn accepts_a_trajectory_with_zero_steps() {
    // Zero steps is a valid (if unminable) record of an attempt; mining
    // rejects it later because there is no shared prefix.
    let mut trajectory = valid_trajectory();
    trajectory["steps"] = json!([]);

    let loaded = load(&trajectory).expect("zero-step trajectory loads");
    assert!(loaded.steps.is_empty());
}
