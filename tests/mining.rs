use choicegraph::{
    DECISION_FORK_FORMAT, DatasetError, ExportError, FORMAT_VERSION, ForkValidationError,
    FormatError, MineError, Outcome, OutcomeStatus, SourcedTrajectory, Step, StepKind,
    TRAJECTORY_FORMAT, Trajectory, TrajectoryValidationError, common_prefix, decision_forks_jsonl,
    dedup_forks, inspect_dataset, mine_batch, mine_pair, mine_trajectories, preference_pair,
    preference_pair_jsonl, preference_pairs, preference_pairs_jsonl,
};

fn trajectory(id: &str, status: OutcomeStatus, steps: Vec<Step>) -> Trajectory {
    Trajectory {
        format: TRAJECTORY_FORMAT.to_owned(),
        version: FORMAT_VERSION,
        task_id: "task-1".to_owned(),
        trajectory_id: id.to_owned(),
        steps,
        outcome: Outcome {
            status,
            verified: true,
            evidence: format!("verified result for {id}"),
        },
    }
}

fn step(kind: StepKind, content: &str) -> Step {
    Step {
        kind,
        content: content.to_owned(),
    }
}

fn contrasting_trajectories() -> (Trajectory, Trajectory) {
    let prefix = vec![
        step(StepKind::Observation, "The repository has a failing test."),
        step(StepKind::Action, "Read the failing test."),
        step(StepKind::Observation, "The parser rejects empty input."),
    ];
    let mut success_steps = prefix.clone();
    success_steps.push(step(StepKind::Action, "Add an empty-input guard."));
    let mut failure_steps = prefix;
    failure_steps.push(step(StepKind::Action, "Delete the parser."));

    (
        trajectory("successful-attempt", OutcomeStatus::Success, success_steps),
        trajectory("failed-attempt", OutcomeStatus::Failure, failure_steps),
    )
}

#[test]
fn aligns_the_exact_common_prefix() {
    let (success, failure) = contrasting_trajectories();

    assert_eq!(common_prefix(&success, &failure), 3);
}

#[test]
fn extracts_candidate_actions_and_hidden_outcomes_at_the_first_divergence() {
    let (success, failure) = contrasting_trajectories();

    let fork = mine_pair(&success, &failure).expect("a verified decision fork");

    assert_eq!(fork.format, DECISION_FORK_FORMAT);
    assert_eq!(fork.version, FORMAT_VERSION);
    assert_eq!(fork.task_id, "task-1");
    assert_eq!(fork.fork_id, "task-1@3");
    assert_eq!(fork.divergence_index, 3);
    assert_eq!(fork.shared_prefix, success.steps[..3]);
    assert_eq!(fork.candidates.len(), 2);

    let successful = fork
        .candidates
        .iter()
        .find(|candidate| candidate.trajectory_id == "successful-attempt")
        .expect("successful candidate");
    assert_eq!(successful.action, "Add an empty-input guard.");
    assert_eq!(successful.hidden_outcome, success.outcome);

    let failed = fork
        .candidates
        .iter()
        .find(|candidate| candidate.trajectory_id == "failed-attempt")
        .expect("failed candidate");
    assert_eq!(failed.action, "Delete the parser.");
    assert_eq!(failed.hidden_outcome, failure.outcome);
}

#[test]
fn rejects_trajectories_without_a_common_prefix() {
    let (success, mut failure) = contrasting_trajectories();
    failure.steps[0] = step(
        StepKind::Observation,
        "A completely different initial state.",
    );

    let error = mine_pair(&success, &failure).expect_err("no shared prefix");

    assert!(matches!(error, MineError::NoCommonPrefix));
}

#[test]
fn requires_verified_contrasting_outcomes() {
    let (success, mut failure) = contrasting_trajectories();
    failure.outcome.verified = false;

    let error = mine_pair(&success, &failure).expect_err("unverified outcome");
    assert!(matches!(
        error,
        MineError::UnverifiedOutcome { ref trajectory_id } if trajectory_id == "failed-attempt"
    ));

    let (mut success, failure) = contrasting_trajectories();
    success.outcome.status = OutcomeStatus::Failure;

    let error = mine_pair(&success, &failure).expect_err("matching outcomes");
    assert!(matches!(error, MineError::NoContrastingOutcomes));
}

#[test]
fn returns_no_fork_when_branches_never_diverge() {
    let (success, mut failure) = contrasting_trajectories();
    failure.steps = success.steps.clone();

    let error = mine_pair(&success, &failure).expect_err("identical branches");

    assert!(matches!(error, MineError::NoDecisionDivergence));
}

#[test]
fn rejects_a_divergence_that_is_not_between_candidate_actions() {
    let (success, mut failure) = contrasting_trajectories();
    failure.steps[3] = step(
        StepKind::Observation,
        "The tool returned a different observation.",
    );

    let error = mine_pair(&success, &failure).expect_err("non-action divergence");

    assert!(matches!(
        error,
        MineError::DivergenceIsNotAction { index: 3 }
    ));
}

#[test]
fn rejects_trajectories_from_different_tasks() {
    let (success, mut failure) = contrasting_trajectories();
    failure.task_id = "task-2".to_owned();

    let error = mine_pair(&success, &failure).expect_err("task mismatch");

    assert!(matches!(
        error,
        MineError::TaskMismatch { ref left, ref right } if left == "task-1" && right == "task-2"
    ));
}

#[test]
fn produces_identical_json_regardless_of_input_order() {
    let (success, failure) = contrasting_trajectories();

    let forward = mine_pair(&success, &failure).expect("forward fork");
    let reversed = mine_pair(&failure, &success).expect("reversed fork");

    assert_eq!(forward, reversed);
    assert_eq!(
        serde_json::to_string_pretty(&forward).expect("forward JSON"),
        serde_json::to_string_pretty(&reversed).expect("reversed JSON")
    );
    assert_eq!(forward.candidates[0].trajectory_id, "failed-attempt");
    assert_eq!(forward.candidates[1].trajectory_id, "successful-attempt");
}

#[test]
fn n_way_mining_is_deterministic_and_exports_every_contrast() {
    let (success, failure) = contrasting_trajectories();
    let mut other_failure = failure.clone();
    other_failure.trajectory_id = "other-failed-attempt".to_owned();
    other_failure.steps[3].content = "Rewrite the parser without a regression test.".to_owned();

    let forward = mine_trajectories(&[success.clone(), other_failure.clone(), failure.clone()])
        .expect("three-way decision fork");
    let reversed = mine_trajectories(&[failure.clone(), success.clone(), other_failure.clone()])
        .expect("reversed three-way decision fork");

    assert_eq!(forward, reversed);
    assert_eq!(forward.fork_id, "task-1@3");
    assert_eq!(forward.version, 2);
    assert_eq!(forward.candidates.len(), 3);
    let pairs = preference_pairs(&forward).expect("N-way preference pairs");
    assert_eq!(pairs.len(), 2);
    assert_eq!(pairs[0].rejected, "Delete the parser.");
    assert_eq!(
        pairs[1].rejected,
        "Rewrite the parser without a regression test."
    );
    assert_eq!(
        preference_pairs_jsonl(&pairs).expect("N-way JSONL"),
        preference_pairs_jsonl(&preference_pairs(&reversed).expect("reversed pairs"))
            .expect("reversed JSONL")
    );
    assert!(matches!(
        preference_pair(&forward),
        Err(ExportError::RequiresPairwiseFork { count: 3 })
    ));

    let sourced = |source: &str, trajectory: Trajectory| SourcedTrajectory {
        source: source.to_owned(),
        trajectory,
    };
    let batch = mine_batch(&[
        sourced("success.json", success),
        sourced("other.json", other_failure),
        sourced("failure.json", failure),
    ]);
    assert!(batch.errors.is_empty());
    assert_eq!(batch.forks.len(), 1);
    assert_eq!(batch.forks[0].candidates.len(), 3);
    assert_eq!(batch.sources[0].sources.len(), 3);
}

#[test]
fn n_way_mining_rejects_duplicate_candidates_and_small_inputs() {
    let (success, failure) = contrasting_trajectories();
    let mut duplicate = failure.clone();
    duplicate.trajectory_id = success.trajectory_id.clone();
    duplicate.steps[3].content = "Rewrite the parser.".to_owned();

    assert!(matches!(
        mine_trajectories(&[success.clone(), failure.clone(), duplicate]),
        Err(MineError::InvalidFork(
            ForkValidationError::DuplicateTrajectoryId { ref trajectory_id }
        )) if trajectory_id == "successful-attempt"
    ));
    assert!(matches!(
        mine_trajectories(&[success]),
        Err(MineError::NotEnoughTrajectories { count: 1 })
    ));
    assert!(matches!(
        mine_trajectories(&[]),
        Err(MineError::NotEnoughTrajectories { count: 0 })
    ));
}

#[test]
fn rejects_blank_steps_after_divergence_for_in_memory_inputs() {
    for invalid_left in [false, true] {
        let (mut success, mut failure) = contrasting_trajectories();
        if invalid_left {
            success.steps.push(step(StepKind::Observation, "\t"));
        } else {
            failure.steps.push(step(StepKind::Observation, "\t"));
        }

        for result in [mine_pair(&success, &failure), mine_pair(&failure, &success)] {
            assert!(matches!(
                result,
                Err(MineError::InvalidTrajectory(
                    TrajectoryValidationError::EmptyStepContent { index: 4 }
                ))
            ));
        }
    }
}

#[test]
fn batch_mining_groups_tasks_and_is_order_independent() {
    let (success, failure) = contrasting_trajectories();
    let (mut other_success, mut other_failure) = (success.clone(), failure.clone());
    other_success.task_id = "task-2".to_owned();
    other_failure.task_id = "task-2".to_owned();
    other_success.trajectory_id = "other-success".to_owned();
    other_failure.trajectory_id = "other-failure".to_owned();
    let sourced = |source: &str, trajectory: Trajectory| SourcedTrajectory {
        source: source.to_owned(),
        trajectory,
    };
    let inputs = vec![
        sourced("other-success.json", other_success),
        sourced("failure.json", failure),
        sourced("other-failure.json", other_failure),
        sourced("success.json", success),
    ];
    let mut reversed = inputs.clone();
    reversed.reverse();

    let forward = mine_batch(&inputs);
    let backward = mine_batch(&reversed);

    assert_eq!(forward, backward);
    assert!(forward.errors.is_empty());
    assert_eq!(forward.forks.len(), 2);
    assert_eq!(forward.forks[0].fork_id, "task-1@3");
    assert_eq!(forward.forks[1].fork_id, "task-2@3");
    assert_eq!(forward.sources[0].sources[0].path, "failure.json");
    assert_eq!(forward.sources[0].sources[1].path, "success.json");
    let jsonl = decision_forks_jsonl(&forward.forks).expect("dataset JSONL");
    assert_eq!(jsonl.lines().count(), 2);
    assert_eq!(
        jsonl,
        decision_forks_jsonl(&backward.forks).expect("reversed dataset JSONL")
    );
}

#[test]
fn batch_mining_reports_non_pair_task_groups() {
    let (success, _) = contrasting_trajectories();
    let batch = mine_batch(&[SourcedTrajectory {
        source: "only.json".to_owned(),
        trajectory: success,
    }]);

    assert!(batch.forks.is_empty());
    assert_eq!(batch.errors.len(), 1);
    assert_eq!(batch.errors[0].task_id, "task-1");
    assert_eq!(batch.errors[0].sources, ["only.json"]);
    assert!(batch.errors[0].message.contains("found 1"));
}

#[test]
fn batch_third_attempt_does_not_destroy_a_minable_pair() {
    let (success, failure) = contrasting_trajectories();
    let sourced = |source: &str, trajectory: Trajectory| SourcedTrajectory {
        source: source.to_owned(),
        trajectory,
    };
    let baseline = mine_batch(&[
        sourced("success.json", success.clone()),
        sourced("failure.json", failure.clone()),
    ]);

    for earlier_observation in [false, true] {
        let mut third = failure.clone();
        third.trajectory_id = "zzz-third".to_owned();
        if earlier_observation {
            third.steps[2].content = "A different observation.".to_owned();
        } else {
            third.steps[3].content = failure.steps[3].content.clone();
        }
        let batch = mine_batch(&[
            sourced("success.json", success.clone()),
            sourced("failure.json", failure.clone()),
            sourced("third.json", third),
        ]);

        assert!(batch.errors.is_empty());
        assert_eq!(batch.forks, baseline.forks);
        assert_eq!(batch.skipped.len(), 1);
        assert_eq!(batch.skipped[0].sources, ["third.json"]);
        assert!(batch.skipped[0].message.contains("skipped"));
    }
}

#[test]
fn dataset_export_dedups_identical_forks_in_any_candidate_order() {
    let (success, failure) = contrasting_trajectories();
    let fork = mine_pair(&success, &failure).expect("decision fork");
    let mut swapped = fork.clone();
    swapped.candidates.reverse();

    let unique = dedup_forks(&[fork.clone(), swapped]).expect("deduplicated forks");

    assert_eq!(unique, vec![fork.clone()]);
    assert_eq!(
        decision_forks_jsonl(&[fork.clone(), fork])
            .expect("dataset JSONL")
            .lines()
            .count(),
        1
    );
}

#[test]
fn dataset_export_rejects_conflicting_forks_with_the_same_id() {
    let (success, failure) = contrasting_trajectories();
    let fork = mine_pair(&success, &failure).expect("decision fork");
    let mut conflicting = fork.clone();
    conflicting.candidates[0].action = "A different failed action.".to_owned();

    let error = dedup_forks(&[fork, conflicting]).expect_err("conflicting fork ID");

    assert!(matches!(
        error,
        DatasetError::ConflictingFork { ref fork_id } if fork_id == "task-1@3"
    ));
}

#[test]
fn inspection_summarizes_quality_and_detects_hidden_labels() {
    let (success, failure) = contrasting_trajectories();
    let fork = mine_pair(&success, &failure).expect("decision fork");
    let valid_preference = serde_json::to_value(preference_pair(&fork).expect("preference pair"))
        .expect("preference JSON");
    let mut unverified = fork.clone();
    unverified.candidates[0].hidden_outcome.verified = false;
    let mut leaked = valid_preference.clone();
    leaked["hidden_outcome"] =
        serde_json::to_value(&fork.candidates[0].hidden_outcome).expect("hidden outcome JSON");
    leaked["chosen"] =
        serde_json::Value::String(fork.candidates[0].hidden_outcome.evidence.clone());

    let report = inspect_dataset(&[fork, unverified], &[valid_preference, leaked]);

    assert_eq!(report.forks, 2);
    assert_eq!(report.valid_forks, 1);
    assert_eq!(report.invalid_forks, 1);
    assert_eq!(report.tasks[0].task_id, "task-1");
    assert_eq!(report.tasks[0].forks, 2);
    assert_eq!(report.divergence_depths[0].divergence_index, 3);
    assert_eq!(report.divergence_depths[0].forks, 2);
    assert_eq!(report.verified_candidates, 3);
    assert_eq!(report.unverified_candidates, 1);
    assert_eq!(report.preference_pairs, 2);
    assert!(
        report
            .label_leakage
            .iter()
            .any(|issue| issue.contains("hidden label field"))
    );
    assert!(
        report
            .label_leakage
            .iter()
            .any(|issue| issue.contains("hidden evidence"))
    );
}

#[test]
fn leakage_checks_decoded_strings_only_against_their_own_fork() {
    let (success, failure) = contrasting_trajectories();
    let mut fork = mine_pair(&success, &failure).expect("decision fork");
    let mut other = fork.clone();
    other.task_id = "task-2".to_owned();
    other.fork_id = "task-2@3".to_owned();
    for candidate in &mut fork.candidates {
        candidate.hidden_outcome.evidence = "private \"quoted\"\nresult".to_owned();
    }
    for candidate in &mut other.candidates {
        candidate.hidden_outcome.evidence = "pass".to_owned();
    }
    let mut preference =
        serde_json::to_value(preference_pair(&fork).expect("preference")).expect("preference JSON");
    preference["chosen"] = serde_json::json!(fork.candidates[0].hidden_outcome.evidence);

    let leaked = inspect_dataset(&[fork.clone(), other.clone()], &[preference.clone()]);
    assert_eq!(leaked.label_leakage.len(), 1);
    assert!(leaked.label_leakage[0].contains("task-1@3"));

    for candidate in &mut fork.candidates {
        candidate.hidden_outcome.evidence = "own private evidence".to_owned();
    }
    preference["chosen"] = serde_json::json!("pass");
    let clean = inspect_dataset(&[fork, other], &[preference]);
    assert!(clean.label_leakage.is_empty());
}

#[test]
fn trajectory_json_rejects_malformed_and_unsupported_documents() {
    let error = Trajectory::from_json("{ not valid JSON").expect_err("malformed JSON");
    assert!(matches!(error, FormatError::MalformedTrajectory(_)));

    let (valid, _) = contrasting_trajectories();
    let json = serde_json::to_string(&valid).expect("valid trajectory JSON");
    assert_eq!(
        Trajectory::from_json(&json).expect("valid trajectory"),
        valid
    );

    let mut unsupported = valid.clone();
    unsupported.version = FORMAT_VERSION + 1;
    let json = serde_json::to_string(&unsupported).expect("unsupported trajectory JSON");
    let error = Trajectory::from_json(&json).expect_err("unsupported version");
    assert!(matches!(
        error,
        FormatError::UnsupportedVersion { version: 2, .. }
    ));

    let mut wrong_format = valid;
    wrong_format.format = "some-other-format".to_owned();
    let json = serde_json::to_string(&wrong_format).expect("wrong-format trajectory JSON");
    let error = Trajectory::from_json(&json).expect_err("wrong format");
    assert!(matches!(error, FormatError::UnsupportedFormat { .. }));
}

#[test]
fn exports_chosen_and_rejected_actions_without_outcome_labels() {
    let (success, failure) = contrasting_trajectories();
    let mut fork = mine_pair(&success, &failure).expect("decision fork");
    for candidate in &mut fork.candidates {
        candidate.hidden_outcome.evidence =
            format!("private-label-for-{}", candidate.trajectory_id);
    }

    let pair = preference_pair(&fork).expect("preference pair");
    assert_eq!(pair.task_id, "task-1");
    assert_eq!(pair.fork_id, "task-1@3");
    assert_eq!(pair.shared_prefix, fork.shared_prefix);
    assert_eq!(pair.chosen, "Add an empty-input guard.");
    assert_eq!(pair.rejected, "Delete the parser.");

    let jsonl = preference_pair_jsonl(&pair).expect("preference JSONL");
    assert_eq!(jsonl.lines().count(), 1);
    assert!(jsonl.ends_with('\n'));
    let value: serde_json::Value = serde_json::from_str(&jsonl).expect("JSONL object");
    assert_eq!(value["chosen"], "Add an empty-input guard.");
    assert_eq!(value["rejected"], "Delete the parser.");
    let mut keys = value
        .as_object()
        .expect("preference object")
        .keys()
        .map(String::as_str)
        .collect::<Vec<_>>();
    keys.sort_unstable();
    assert_eq!(
        keys,
        ["chosen", "fork_id", "rejected", "shared_prefix", "task_id"]
    );
    for step in value["shared_prefix"].as_array().expect("prefix steps") {
        let mut step_keys = step
            .as_object()
            .expect("prefix step")
            .keys()
            .map(String::as_str)
            .collect::<Vec<_>>();
        step_keys.sort_unstable();
        assert_eq!(step_keys, ["content", "kind"]);
    }
    for candidate in &fork.candidates {
        assert!(!jsonl.contains(&candidate.trajectory_id));
        assert!(!jsonl.contains(&candidate.hidden_outcome.evidence));
    }
    for hidden_field in [
        "candidates",
        "hidden_outcome",
        "outcome",
        "evidence",
        "verified",
        "status",
    ] {
        assert!(!jsonl.contains(hidden_field), "leaked {hidden_field}");
    }
}
