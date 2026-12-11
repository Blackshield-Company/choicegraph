use choicegraph::{
    DecisionFork, ExportError, FORMAT_VERSION, ForkValidationError, FormatError, MineError,
    Outcome, OutcomeStatus, Step, StepKind, TRAJECTORY_FORMAT, Trajectory,
    TrajectoryValidationError, mine_pair, preference_pair, preference_pair_jsonl, preference_pairs,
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

fn with_candidate_count(count: usize) -> Value {
    let mut fork = valid_fork();
    let templates = fork["candidates"].as_array().expect("candidates").clone();
    fork["candidates"] = (0..count)
        .map(|index| {
            let mut candidate = templates[index % 2].clone();
            candidate["trajectory_id"] = json!(format!("candidate-{index:03}"));
            candidate["action"] = json!(format!("action-{index:03}"));
            candidate
        })
        .collect();
    if count > 2 {
        fork["version"] = json!(2);
    }
    fork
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
fn rejects_fewer_than_two_candidates_and_accepts_n_way_forks() {
    let mut one = valid_fork();
    one["candidates"].as_array_mut().expect("candidates").pop();
    let (error, message) = rejection(&one);
    assert_eq!(error, ForkValidationError::CandidateCount { count: 1 });
    assert_eq!(
        message,
        "invalid decision fork: expected at least 2 candidates, found 1"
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
    assert!(matches!(
        rejection(&three).0,
        ForkValidationError::VersionCandidateCount {
            version: 1,
            count: 3
        }
    ));
    three["version"] = json!(2);
    let loaded = load(&three).expect("three contrasting candidates");
    assert_eq!(loaded.candidates.len(), 3);
    assert!(loaded.candidates.iter().any(|candidate| {
        candidate.trajectory_id == "third-attempt"
            && candidate.hidden_outcome.status == OutcomeStatus::Failure
    }));
}

#[test]
fn caps_candidate_count_and_preference_pair_expansion() {
    let too_many = with_candidate_count(65);
    assert_eq!(
        rejection(&too_many).0,
        ForkValidationError::TooManyCandidates {
            count: 65,
            maximum: 64
        }
    );

    let expansion = with_candidate_count(64);
    assert!(matches!(
        preference_pairs(&unchecked(&expansion)),
        Err(ExportError::TooManyPairs {
            count: 1024,
            maximum: 256
        })
    ));
}

#[test]
fn rejects_pair_exports_whose_cloned_fields_exceed_the_byte_budget() {
    let mut fork = with_candidate_count(32);
    let long_task = "t".repeat(300_000);
    fork["fork_id"] = json!(format!("{long_task}@3"));
    fork["task_id"] = json!(long_task);
    let loaded = unchecked(&fork);
    assert!(matches!(
        preference_pairs(&loaded),
        Err(ExportError::PairsTooLarge { .. })
    ));

    let small = unchecked(&with_candidate_count(32));
    assert!(preference_pairs(&small).is_ok());
}

#[test]
fn rejects_non_adjacent_duplicate_actions_in_three_way_forks() {
    let mut fork = with_candidate_count(3);
    fork["candidates"][0]["action"] = json!("A");
    fork["candidates"][1]["action"] = json!("B");
    fork["candidates"][2]["action"] = json!("A");

    assert_eq!(
        rejection(&fork).0,
        ForkValidationError::IdenticalCandidateActions
    );
}

#[test]
fn permuted_three_way_forks_serialize_to_identical_bytes() {
    let original = with_candidate_count(3);
    let mut permuted = original.clone();
    let candidates = permuted["candidates"].as_array_mut().expect("candidates");
    candidates.rotate_left(1);

    let original = load(&original).expect("original three-way fork");
    let permuted = load(&permuted).expect("permuted three-way fork");
    assert_eq!(
        serde_json::to_vec_pretty(&original).expect("original bytes"),
        serde_json::to_vec_pretty(&permuted).expect("permuted bytes")
    );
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
        "invalid decision fork: candidate 'successful-attempt' has an empty or whitespace-only action"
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
        "invalid decision fork: candidate outcomes do not contrast; expected at least one success and one failure"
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
        MineError::InvalidTrajectory(TrajectoryValidationError::EmptyStepContent { index: 1 })
    ));
}

#[test]
fn rejects_an_empty_candidate_trajectory_id() {
    for position in [0, 1] {
        let mut fork = valid_fork();
        fork["candidates"][position]["trajectory_id"] = json!("");

        let (error, message) = rejection(&fork);
        assert_eq!(error, ForkValidationError::EmptyTrajectoryId);
        assert_eq!(
            message,
            "invalid decision fork: candidate trajectory_id must not be empty or whitespace-only"
        );
    }

    let mut both = valid_fork();
    both["candidates"][0]["trajectory_id"] = json!("");
    both["candidates"][1]["trajectory_id"] = json!("");
    assert_eq!(rejection(&both).0, ForkValidationError::EmptyTrajectoryId);
}

#[test]
fn rejects_a_fully_duplicated_candidate_as_a_shared_trajectory_id() {
    let mut fork = valid_fork();
    fork["candidates"][1] = fork["candidates"][0].clone();

    let (error, _) = rejection(&fork);
    assert_eq!(
        error,
        ForkValidationError::DuplicateTrajectoryId {
            trajectory_id: "failed-attempt".to_owned()
        }
    );
}

#[test]
fn accepts_fork_ids_whose_task_id_contains_at_signs() {
    let mut fork = valid_fork();
    fork["task_id"] = json!("org@repo#12");
    fork["fork_id"] = json!("org@repo#12@3");

    let fork = load(&fork).expect("valid fork with '@' in task_id");
    assert_eq!(fork.fork_id, fork.expected_fork_id());
}

#[test]
fn rejects_a_fork_id_without_an_at_separator() {
    let mut fork = valid_fork();
    fork["fork_id"] = json!("task-1-3");

    let (error, message) = rejection(&fork);
    assert_eq!(
        error,
        ForkValidationError::ForkIdMissingSeparator {
            fork_id: "task-1-3".to_owned()
        }
    );
    assert_eq!(
        message,
        "invalid decision fork: fork_id 'task-1-3' must have the form '<task_id>@<divergence_index>'"
    );
}

#[test]
fn rejects_a_fork_id_naming_a_different_task() {
    for fork_id in ["task-2@3", "@3", "task-1@extra@3", "TASK-1@3"] {
        let mut fork = valid_fork();
        fork["fork_id"] = json!(fork_id);

        let (error, message) = rejection(&fork);
        assert_eq!(
            error,
            ForkValidationError::ForkIdTaskMismatch {
                fork_id: fork_id.to_owned(),
                task_id: "task-1".to_owned(),
                expected: "task-1@3".to_owned(),
            }
        );
        assert_eq!(
            message,
            format!(
                "invalid decision fork: fork_id '{fork_id}' does not match task_id 'task-1'; expected 'task-1@3'"
            )
        );
    }
}

#[test]
fn rejects_a_fork_id_whose_index_is_not_a_non_negative_integer() {
    for (fork_id, found) in [
        ("task-1@", ""),
        ("task-1@-3", "-3"),
        ("task-1@+3", "+3"),
        ("task-1@3a", "3a"),
        ("task-1@ 3", " 3"),
        ("task-1@3.0", "3.0"),
        ("task-1@three", "three"),
        ("task-1@\u{0663}", "\u{0663}"),
    ] {
        let mut fork = valid_fork();
        fork["fork_id"] = json!(fork_id);

        let (error, message) = rejection(&fork);
        assert_eq!(
            error,
            ForkValidationError::ForkIdIndexNotInteger {
                fork_id: fork_id.to_owned(),
                found: found.to_owned(),
            },
            "fork_id {fork_id:?}"
        );
        assert_eq!(
            message,
            format!(
                "invalid decision fork: fork_id '{fork_id}' must end in a non-negative base-10 integer after its last '@', found '{found}'"
            )
        );
    }
}

#[test]
fn rejects_a_fork_id_whose_index_differs_from_divergence_index() {
    for fork_id in [
        "task-1@2",
        "task-1@4",
        "task-1@03",
        "task-1@99999999999999999999999",
    ] {
        let mut fork = valid_fork();
        fork["fork_id"] = json!(fork_id);

        let (error, message) = rejection(&fork);
        assert_eq!(
            error,
            ForkValidationError::ForkIdIndexMismatch {
                fork_id: fork_id.to_owned(),
                divergence_index: 3,
                expected: "task-1@3".to_owned(),
            }
        );
        assert_eq!(
            message,
            format!(
                "invalid decision fork: fork_id '{fork_id}' does not match divergence_index 3; expected 'task-1@3'"
            )
        );
    }
}

#[test]
fn checks_the_divergence_index_against_the_prefix_before_the_fork_id() {
    // A stale fork_id and a wrong divergence_index: the structural
    // mismatch is reported first, because fork_id is checked against an
    // already-consistent divergence_index.
    let mut fork = valid_fork();
    fork["divergence_index"] = json!(5);
    fork["fork_id"] = json!("task-1@5");

    assert_eq!(
        rejection(&fork).0,
        ForkValidationError::DivergenceIndexMismatch {
            divergence_index: 5,
            shared_prefix_len: 3
        }
    );
}

#[test]
fn rejects_empty_shared_prefix_step_content() {
    let mut fork = valid_fork();
    fork["shared_prefix"][1]["content"] = json!("");
    fork["shared_prefix"][2]["content"] = json!("");

    let (error, message) = rejection(&fork);
    assert_eq!(
        error,
        ForkValidationError::EmptyPrefixStepContent { index: 1 }
    );
    assert_eq!(
        message,
        "invalid decision fork: shared_prefix step 1 has empty or whitespace-only content"
    );
}

#[test]
fn accepts_candidates_in_either_order_and_loads_them_canonically() {
    let original = valid_fork();
    let mut swapped = original.clone();
    swapped["candidates"]
        .as_array_mut()
        .expect("candidates")
        .reverse();
    assert_ne!(original, swapped);

    let from_original = load(&original).expect("original order");
    let from_swapped = load(&swapped).expect("swapped order");
    assert_eq!(from_original, from_swapped);
    assert_eq!(from_swapped.candidates[0].trajectory_id, "failed-attempt");
    assert_eq!(
        from_swapped.candidates[1].trajectory_id,
        "successful-attempt"
    );
    assert_eq!(
        serde_json::to_string_pretty(&from_original).expect("original JSON"),
        serde_json::to_string_pretty(&from_swapped).expect("swapped JSON")
    );
}

#[test]
fn exports_byte_identical_preference_jsonl_for_swapped_candidates() {
    let original = valid_fork();
    let mut swapped = original.clone();
    swapped["candidates"]
        .as_array_mut()
        .expect("candidates")
        .reverse();

    let jsonl = |fork: DecisionFork| {
        preference_pair_jsonl(&preference_pair(&fork).expect("pair")).expect("JSONL")
    };
    let expected = jsonl(load(&original).expect("original"));
    assert_eq!(jsonl(load(&swapped).expect("swapped")), expected);
    // Export does not depend on stored order even without load-time
    // canonicalization.
    assert_eq!(jsonl(unchecked(&swapped)), expected);
}

#[test]
fn reports_the_same_per_candidate_error_regardless_of_candidate_order() {
    let mut fork = valid_fork();
    fork["candidates"][0]["action"] = json!("");
    fork["candidates"][1]["action"] = json!("");
    let mut swapped = fork.clone();
    swapped["candidates"]
        .as_array_mut()
        .expect("candidates")
        .reverse();

    let expected = ForkValidationError::EmptyCandidateAction {
        trajectory_id: "failed-attempt".to_owned(),
    };
    assert_eq!(rejection(&fork).0, expected);
    assert_eq!(rejection(&swapped).0, expected);
    assert_eq!(unchecked(&swapped).validate(), Err(expected));

    let mut unverified = valid_fork();
    unverified["candidates"][0]["hidden_outcome"]["verified"] = json!(false);
    unverified["candidates"][1]["hidden_outcome"]["verified"] = json!(false);
    unverified["candidates"]
        .as_array_mut()
        .expect("candidates")
        .reverse();
    assert_eq!(
        unchecked(&unverified).validate(),
        Err(ForkValidationError::UnverifiedOutcome {
            trajectory_id: "failed-attempt".to_owned()
        })
    );
}

/// Two trajectories that share a three-step prefix and diverge on an action.
fn mining_pair() -> (Trajectory, Trajectory) {
    let attempt = |id: &str, status: OutcomeStatus, action: &str| Trajectory {
        format: TRAJECTORY_FORMAT.to_owned(),
        version: FORMAT_VERSION,
        task_id: "task-1".to_owned(),
        trajectory_id: id.to_owned(),
        steps: vec![
            Step {
                kind: StepKind::Observation,
                content: "The repository has a failing test.".to_owned(),
            },
            Step {
                kind: StepKind::Action,
                content: "Read the failing test.".to_owned(),
            },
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
    (
        attempt(
            "successful-attempt",
            OutcomeStatus::Success,
            "Add an empty-input guard.",
        ),
        attempt(
            "failed-attempt",
            OutcomeStatus::Failure,
            "Delete the parser.",
        ),
    )
}

#[test]
fn mining_produces_a_compliant_fork_id() {
    let (mut success, mut failure) = mining_pair();
    success.task_id = "org@repo#12".to_owned();
    failure.task_id = "org@repo#12".to_owned();

    let fork = mine_pair(&success, &failure).expect("decision fork");
    assert_eq!(fork.fork_id, "org@repo#12@3");
    assert_eq!(fork.validate(), Ok(()));

    let json = serde_json::to_string(&fork).expect("fork JSON");
    assert_eq!(DecisionFork::from_json(&json).expect("reloaded fork"), fork);
}

#[test]
fn mining_refuses_an_empty_trajectory_id() {
    let (success, mut failure) = mining_pair();
    failure.trajectory_id = String::new();

    let error = mine_pair(&success, &failure).expect_err("empty trajectory_id");
    assert!(
        matches!(
            error,
            MineError::InvalidTrajectory(TrajectoryValidationError::EmptyTrajectoryId)
        ),
        "unexpected error: {error:?}"
    );
}

#[test]
fn mining_refuses_duplicate_trajectory_ids() {
    let (success, mut failure) = mining_pair();
    failure.trajectory_id = success.trajectory_id.clone();

    let error = mine_pair(&success, &failure).expect_err("duplicate trajectory_id");
    assert!(
        matches!(
            error,
            MineError::InvalidFork(ForkValidationError::DuplicateTrajectoryId { ref trajectory_id })
                if trajectory_id == "successful-attempt"
        ),
        "unexpected error: {error:?}"
    );
}

#[test]
fn mining_refuses_empty_shared_prefix_step_content() {
    let (mut success, mut failure) = mining_pair();
    success.steps[2].content = String::new();
    failure.steps[2].content = String::new();

    let error = mine_pair(&success, &failure).expect_err("empty prefix content");
    assert!(
        matches!(
            error,
            MineError::InvalidTrajectory(TrajectoryValidationError::EmptyStepContent { index: 2 })
        ),
        "unexpected error: {error:?}"
    );
}

#[test]
fn mining_requires_both_trajectories_to_reach_the_divergence_index() {
    let (success, mut failure) = mining_pair();
    failure.steps.truncate(3);

    let error = mine_pair(&success, &failure).expect_err("short trajectory");
    assert!(
        matches!(error, MineError::NoDecisionDivergence),
        "unexpected error: {error:?}"
    );
}

/// Whitespace-only strings, including non-ASCII Unicode whitespace.
const BLANKS: [&str; 5] = [" ", "   ", "\t\n", "\u{00A0}", "\u{3000}\u{2003}"];

#[test]
fn rejects_a_whitespace_only_candidate_trajectory_id() {
    for blank in BLANKS {
        for position in [0, 1] {
            let mut fork = valid_fork();
            fork["candidates"][position]["trajectory_id"] = json!(blank);

            let (error, message) = rejection(&fork);
            assert_eq!(
                error,
                ForkValidationError::EmptyTrajectoryId,
                "{blank:?} at {position}"
            );
            assert_eq!(
                message,
                "invalid decision fork: candidate trajectory_id must not be empty or whitespace-only"
            );
        }
    }
}

#[test]
fn rejects_whitespace_only_shared_prefix_step_content() {
    for blank in BLANKS {
        let mut fork = valid_fork();
        fork["shared_prefix"][2]["content"] = json!(blank);

        let (error, message) = rejection(&fork);
        assert_eq!(
            error,
            ForkValidationError::EmptyPrefixStepContent { index: 2 },
            "{blank:?}"
        );
        assert_eq!(
            message,
            "invalid decision fork: shared_prefix step 2 has empty or whitespace-only content"
        );
    }
}

#[test]
fn rejects_a_whitespace_only_candidate_action() {
    for blank in BLANKS {
        let mut fork = valid_fork();
        fork["candidates"][0]["action"] = json!(blank);

        let (error, message) = rejection(&fork);
        assert_eq!(
            error,
            ForkValidationError::EmptyCandidateAction {
                trajectory_id: "failed-attempt".to_owned()
            },
            "{blank:?}"
        );
        assert_eq!(
            message,
            "invalid decision fork: candidate 'failed-attempt' has an empty or whitespace-only action"
        );
    }
}

#[test]
fn keeps_non_blank_values_with_surrounding_whitespace_exactly() {
    let mut fork = valid_fork();
    fork["candidates"][0]["trajectory_id"] = json!(" failed-attempt ");
    fork["shared_prefix"][0]["content"] = json!("  The repository has a failing test.\n");
    fork["candidates"][1]["action"] = json!("\tAdd an empty-input guard.");

    let loaded = load(&fork).expect("non-blank values are valid");
    assert_eq!(loaded.candidates[0].trajectory_id, " failed-attempt ");
    assert_eq!(
        loaded.shared_prefix[0].content,
        "  The repository has a failing test.\n"
    );
    assert_eq!(loaded.candidates[1].action, "\tAdd an empty-input guard.");
}

#[test]
fn rejects_a_whitespace_only_fork_id_by_its_form() {
    let mut fork = valid_fork();
    fork["fork_id"] = json!("   ");

    assert_eq!(
        rejection(&fork).0,
        ForkValidationError::ForkIdMissingSeparator {
            fork_id: "   ".to_owned()
        }
    );
}

#[test]
fn rejects_a_fork_id_with_leading_zeros_in_its_index() {
    // Each fork has exactly one canonical fork_id: "task-1@3", never "@03".
    for fork_id in ["task-1@03", "task-1@003", "task-1@0003"] {
        let mut fork = valid_fork();
        fork["fork_id"] = json!(fork_id);

        let (error, message) = rejection(&fork);
        assert_eq!(
            error,
            ForkValidationError::ForkIdIndexMismatch {
                fork_id: fork_id.to_owned(),
                divergence_index: 3,
                expected: "task-1@3".to_owned(),
            }
        );
        assert_eq!(
            message,
            format!(
                "invalid decision fork: fork_id '{fork_id}' does not match divergence_index 3; expected 'task-1@3'"
            )
        );
    }

    let mut canonical = valid_fork();
    canonical["fork_id"] = json!("task-1@3");
    load(&canonical).expect("canonical fork_id");
}

#[test]
fn mining_refuses_whitespace_only_ids_prefix_content_and_actions() {
    // Trajectories built in memory skip `Trajectory::from_json`, so the
    // mining-time fork validation must still catch blank values.
    let (success, mut failure) = mining_pair();
    failure.trajectory_id = " \t".to_owned();
    assert!(matches!(
        mine_pair(&success, &failure),
        Err(MineError::InvalidTrajectory(
            TrajectoryValidationError::EmptyTrajectoryId
        ))
    ));

    let (mut success, mut failure) = mining_pair();
    success.steps[1].content = "  ".to_owned();
    failure.steps[1].content = "  ".to_owned();
    assert!(matches!(
        mine_pair(&success, &failure),
        Err(MineError::InvalidTrajectory(
            TrajectoryValidationError::EmptyStepContent { index: 1 }
        ))
    ));

    let (mut success, failure) = mining_pair();
    success.steps[3].content = "\n".to_owned();
    assert!(matches!(
        mine_pair(&success, &failure),
        Err(MineError::InvalidTrajectory(
            TrajectoryValidationError::EmptyStepContent { index: 3 }
        ))
    ));
}
