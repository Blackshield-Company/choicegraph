use choicegraph::{
    DecisionFork, ExportError, FORMAT_VERSION, ForkValidationError, FormatError, MineError,
    Outcome, OutcomeStatus, Step, StepKind, TRAJECTORY_FORMAT, Trajectory, mine_pair,
    preference_pair,
};
use serde_json::{Value, json};

/// A semantically valid decision fork, as `choicegraph mine` would write it.
fn valid_fork() -> Value {
    json!({
        "format": "choicegraph.decision-fork",
        "version": 1,
        "task_id": "task-1",
        "fork_id": "task-1@3",
        "divergence_index": 3,
        "shared_prefix": [
            { "kind": "observation", "content": "The repository has a failing test." },
            { "kind": "action", "content": "Read the failing test." },
            { "kind": "observation", "content": "The parser rejects empty input." }
        ],
        "candidates": [
            {
                "trajectory_id": "failed-attempt",
                "action": "Delete the parser.",
                "hidden_outcome": {
                    "status": "failure",
                    "verified": true,
                    "evidence": "verified result for failed-attempt"
                }
            },
            {
                "trajectory_id": "successful-attempt",
                "action": "Add an empty-input guard.",
                "hidden_outcome": {
                    "status": "success",
                    "verified": true,
                    "evidence": "verified result for successful-attempt"
                }
            }
        ]
    })
}

fn load(fork: &Value) -> Result<DecisionFork, FormatError> {
    DecisionFork::from_json(&serde_json::to_string(fork).expect("fork JSON"))
}

/// Load a broken fork and return its validation error and display message.
fn rejection(fork: &Value) -> (ForkValidationError, String) {
    match load(fork) {
        Err(FormatError::InvalidDecisionFork(error)) => {
            let message = FormatError::InvalidDecisionFork(error.clone()).to_string();
            (error, message)
        }
        other => panic!("expected an invalid-fork error, got {other:?}"),
    }
}

/// Build a fork in memory without going through the loader's validation.
fn unchecked(fork: &Value) -> DecisionFork {
    serde_json::from_value(fork.clone()).expect("structurally valid fork")
}

#[test]
fn accepts_a_valid_fork_and_exports_it_unchanged() {
    let fork = load(&valid_fork()).expect("valid fork");
    assert_eq!(fork.validate(), Ok(()));

    let pair = preference_pair(&fork).expect("preference pair");
    assert_eq!(pair.chosen, "Add an empty-input guard.");
    assert_eq!(pair.rejected, "Delete the parser.");
}

#[test]
fn rejects_an_empty_task_id() {
    let mut fork = valid_fork();
    fork["task_id"] = json!("");

    let (error, message) = rejection(&fork);
    assert_eq!(error, ForkValidationError::EmptyTaskId);
    assert_eq!(message, "invalid decision fork: task_id must not be empty");
}

#[test]
fn rejects_an_empty_fork_id() {
    let mut fork = valid_fork();
    fork["fork_id"] = json!("");

    let (error, message) = rejection(&fork);
    assert_eq!(error, ForkValidationError::EmptyForkId);
    assert_eq!(message, "invalid decision fork: fork_id must not be empty");
}

#[test]
fn rejects_fewer_or_more_than_two_candidates() {
    let mut one = valid_fork();
    one["candidates"].as_array_mut().expect("candidates").pop();
    let (error, message) = rejection(&one);
    assert_eq!(error, ForkValidationError::CandidateCount { count: 1 });
    assert_eq!(
        message,
        "invalid decision fork: expected exactly 2 candidates, found 1"
    );

    let mut none = valid_fork();
    none["candidates"] = json!([]);
    let (error, _) = rejection(&none);
    assert_eq!(error, ForkValidationError::CandidateCount { count: 0 });

    let mut three = valid_fork();
    let mut extra = three["candidates"][0].clone();
    extra["trajectory_id"] = json!("third-attempt");
    extra["action"] = json!("Rewrite the parser.");
    three["candidates"]
        .as_array_mut()
        .expect("candidates")
        .push(extra);
    let (error, _) = rejection(&three);
    assert_eq!(error, ForkValidationError::CandidateCount { count: 3 });
}

#[test]
fn rejects_candidates_with_the_same_trajectory_id() {
    let mut fork = valid_fork();
    fork["candidates"][1]["trajectory_id"] = json!("failed-attempt");

    let (error, message) = rejection(&fork);
    assert_eq!(
        error,
        ForkValidationError::DuplicateTrajectoryId {
            trajectory_id: "failed-attempt".to_owned()
        }
    );
    assert_eq!(
        message,
        "invalid decision fork: candidates share trajectory_id 'failed-attempt'"
    );
}

#[test]
fn rejects_a_divergence_index_that_does_not_match_the_shared_prefix() {
    let mut fork = valid_fork();
    fork["divergence_index"] = json!(2);

    let (error, message) = rejection(&fork);
    assert_eq!(
        error,
        ForkValidationError::DivergenceIndexMismatch {
            divergence_index: 2,
            shared_prefix_len: 3
        }
    );
    assert_eq!(
        message,
        "invalid decision fork: divergence_index 2 does not equal shared_prefix length 3"
    );

    let mut truncated = valid_fork();
    truncated["shared_prefix"]
        .as_array_mut()
        .expect("shared prefix")
        .pop();
    let (error, _) = rejection(&truncated);
    assert_eq!(
        error,
        ForkValidationError::DivergenceIndexMismatch {
            divergence_index: 3,
            shared_prefix_len: 2
        }
    );
}

#[test]
fn rejects_an_empty_shared_prefix() {
    let mut fork = valid_fork();
    fork["divergence_index"] = json!(0);
    fork["shared_prefix"] = json!([]);

    let (error, message) = rejection(&fork);
    assert_eq!(error, ForkValidationError::EmptySharedPrefix);
    assert_eq!(
        message,
        "invalid decision fork: shared_prefix must contain at least one step"
    );
}

#[test]
fn rejects_shared_prefix_steps_that_are_not_observations_or_actions() {
    let mut fork = valid_fork();
    fork["shared_prefix"][1]["kind"] = json!("decision");

    let error = load(&fork).expect_err("unknown step kind");
    assert!(
        matches!(error, FormatError::MalformedDecisionFork(_)),
        "unexpected error: {error:?}"
    );
    assert!(error.to_string().contains("unknown variant `decision`"));
}

#[test]
fn rejects_an_empty_candidate_action() {
    let mut fork = valid_fork();
    fork["candidates"][1]["action"] = json!("");

    let (error, message) = rejection(&fork);
    assert_eq!(
        error,
        ForkValidationError::EmptyCandidateAction {
            trajectory_id: "successful-attempt".to_owned()
        }
    );
    assert_eq!(
        message,
        "invalid decision fork: candidate 'successful-attempt' has an empty action"
    );
}

#[test]
fn rejects_identical_candidate_actions() {
    let mut fork = valid_fork();
    fork["candidates"][1]["action"] = json!("Delete the parser.");

    let (error, message) = rejection(&fork);
    assert_eq!(error, ForkValidationError::IdenticalCandidateActions);
    assert_eq!(
        message,
        "invalid decision fork: candidate actions are identical, so there is no decision divergence"
    );
}

#[test]
fn rejects_an_unverified_candidate_outcome() {
    let mut fork = valid_fork();
    fork["candidates"][0]["hidden_outcome"]["verified"] = json!(false);

    let (error, message) = rejection(&fork);
    assert_eq!(
        error,
        ForkValidationError::UnverifiedOutcome {
            trajectory_id: "failed-attempt".to_owned()
        }
    );
    assert_eq!(
        message,
        "invalid decision fork: candidate 'failed-attempt' does not have a verified outcome"
    );
}

#[test]
fn rejects_candidate_outcomes_that_do_not_contrast() {
    let mut fork = valid_fork();
    fork["candidates"][0]["hidden_outcome"]["status"] = json!("success");

    let (error, message) = rejection(&fork);
    assert_eq!(error, ForkValidationError::NoContrastingOutcomes);
    assert_eq!(
        message,
        "invalid decision fork: candidate outcomes do not contrast; expected one success and one failure"
    );
}

#[test]
fn reports_the_first_violation_in_a_fixed_order() {
    let mut fork = valid_fork();
    fork["task_id"] = json!("");
    fork["fork_id"] = json!("");
    fork["divergence_index"] = json!(9);
    fork["candidates"][1]["action"] = json!("Delete the parser.");

    let (error, _) = rejection(&fork);
    assert_eq!(error, ForkValidationError::EmptyTaskId);
    assert_eq!(rejection(&fork).0, error);
}

#[test]
fn export_keeps_the_verified_contrast_error_for_contrast_violations() {
    let mut unverified = valid_fork();
    unverified["candidates"][1]["hidden_outcome"]["verified"] = json!(false);
    assert!(matches!(
        preference_pair(&unchecked(&unverified)),
        Err(ExportError::RequiresVerifiedContrast)
    ));

    let mut matching = valid_fork();
    matching["candidates"][1]["hidden_outcome"]["status"] = json!("failure");
    assert!(matches!(
        preference_pair(&unchecked(&matching)),
        Err(ExportError::RequiresVerifiedContrast)
    ));

    let mut one = valid_fork();
    one["candidates"].as_array_mut().expect("candidates").pop();
    assert!(matches!(
        preference_pair(&unchecked(&one)),
        Err(ExportError::RequiresVerifiedContrast)
    ));
}

#[test]
fn export_rejects_other_semantic_violations_in_memory() {
    let mut identical = valid_fork();
    identical["candidates"][1]["action"] = json!("Delete the parser.");
    let error = preference_pair(&unchecked(&identical)).expect_err("identical actions");
    assert!(matches!(
        error,
        ExportError::InvalidFork(ForkValidationError::IdenticalCandidateActions)
    ));
    assert_eq!(
        error.to_string(),
        "cannot export invalid decision fork: candidate actions are identical, so there is no decision divergence"
    );

    let mut mismatch = valid_fork();
    mismatch["divergence_index"] = json!(4);
    assert!(matches!(
        preference_pair(&unchecked(&mismatch)),
        Err(ExportError::InvalidFork(
            ForkValidationError::DivergenceIndexMismatch { .. }
        ))
    ));
}

#[test]
fn mining_refuses_to_emit_a_fork_that_loading_would_reject() {
    let attempt = |id: &str, status: OutcomeStatus, action: &str| Trajectory {
        format: TRAJECTORY_FORMAT.to_owned(),
        version: FORMAT_VERSION,
        task_id: "task-1".to_owned(),
        trajectory_id: id.to_owned(),
        steps: vec![
            Step {
                kind: StepKind::Observation,
                content: "The parser rejects empty input.".to_owned(),
            },
            Step {
                kind: StepKind::Action,
                content: action.to_owned(),
            },
        ],
        outcome: Outcome {
            status,
            verified: true,
            evidence: format!("verified result for {id}"),
        },
    };
    let success = attempt("successful-attempt", OutcomeStatus::Success, "");
    let failure = attempt(
        "failed-attempt",
        OutcomeStatus::Failure,
        "Delete the parser.",
    );

    let error = mine_pair(&success, &failure).expect_err("empty candidate action");
    assert!(matches!(
        error,
        MineError::InvalidFork(ForkValidationError::EmptyCandidateAction { ref trajectory_id })
            if trajectory_id == "successful-attempt"
    ));
}
