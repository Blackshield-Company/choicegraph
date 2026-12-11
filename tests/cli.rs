use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};

fn project_root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
}

fn output_dir(test_name: &str) -> PathBuf {
    let directory = project_root()
        .join("target/cli-tests")
        .join(format!("{test_name}-{}", std::process::id()));
    fs::create_dir_all(&directory).expect("create CLI test output directory");
    directory
}

fn run_cli(arguments: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_choicegraph"))
        .current_dir(project_root())
        .args(arguments)
        .output()
        .expect("run choicegraph CLI")
}

#[test]
fn cli_mines_fixtures_and_exports_preference_jsonl() {
    let directory = output_dir("mine-and-export");
    let fork_path = directory.join("fork.json");
    let reversed_fork_path = directory.join("reversed-fork.json");
    let pair_path = directory.join("pair.jsonl");
    let success = "fixtures/trajectories/empty-input-success.json";
    let failure = "fixtures/trajectories/empty-input-failure.json";

    let mine = run_cli(&[
        "mine",
        success,
        failure,
        "--output",
        fork_path.to_str().expect("UTF-8 fork path"),
    ]);
    assert!(
        mine.status.success(),
        "mine failed: {}",
        String::from_utf8_lossy(&mine.stderr)
    );

    let reversed = run_cli(&[
        "mine",
        failure,
        success,
        "--output",
        reversed_fork_path
            .to_str()
            .expect("UTF-8 reversed fork path"),
    ]);
    assert!(
        reversed.status.success(),
        "reversed mine failed: {}",
        String::from_utf8_lossy(&reversed.stderr)
    );

    let fork_json = fs::read_to_string(&fork_path).expect("decision-fork JSON");
    assert!(fork_json.ends_with('\n'));
    assert_eq!(
        fork_json,
        fs::read_to_string(&reversed_fork_path).expect("reversed decision-fork JSON")
    );
    let fork: serde_json::Value = serde_json::from_str(&fork_json).expect("valid fork JSON");
    assert_eq!(fork["format"], "choicegraph.decision-fork");
    assert_eq!(fork["version"], 1);
    assert_eq!(fork["task_id"], "fixture-empty-input");
    assert_eq!(fork["divergence_index"], 3);
    assert_eq!(fork["candidates"].as_array().expect("candidates").len(), 2);
    assert!(
        fork["candidates"][0]["hidden_outcome"]["verified"]
            .as_bool()
            .expect("verified hidden outcome")
    );

    let export = run_cli(&[
        "export",
        fork_path.to_str().expect("UTF-8 fork path"),
        "--output",
        pair_path.to_str().expect("UTF-8 pair path"),
    ]);
    assert!(
        export.status.success(),
        "export failed: {}",
        String::from_utf8_lossy(&export.stderr)
    );

    let jsonl = fs::read_to_string(&pair_path).expect("preference-pair JSONL");
    assert_eq!(jsonl.lines().count(), 1);
    assert!(jsonl.ends_with('\n'));
    let pair: serde_json::Value = serde_json::from_str(&jsonl).expect("valid preference JSON");
    assert_eq!(pair["task_id"], "fixture-empty-input");
    assert_eq!(
        pair["chosen"],
        "Return a validation error for empty input and rerun the parser tests."
    );
    assert_eq!(
        pair["rejected"],
        "Skip the regression test and remove parser validation."
    );
    assert!(pair.get("candidates").is_none());
    assert!(pair.get("hidden_outcome").is_none());
    assert!(pair.get("outcome").is_none());
}

#[test]
fn cli_reports_malformed_trajectory_json() {
    let directory = output_dir("malformed-trajectory");
    let malformed_path = directory.join("malformed.json");
    let output_path = directory.join("fork.json");
    fs::write(&malformed_path, "{ definitely not JSON").expect("malformed fixture");

    let output = run_cli(&[
        "mine",
        malformed_path.to_str().expect("UTF-8 malformed path"),
        "fixtures/trajectories/empty-input-failure.json",
        "--output",
        output_path.to_str().expect("UTF-8 output path"),
    ]);

    assert!(!output.status.success());
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("malformed trajectory JSON"),
        "unexpected stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(!output_path.exists());
}

#[test]
fn cli_rejects_a_semantically_broken_fork_without_writing_output() {
    let directory = output_dir("broken-fork");
    let output_path = directory.join("pair.jsonl");

    let output = run_cli(&[
        "export",
        "fixtures/forks/identical-candidate-actions.json",
        "--output",
        output_path.to_str().expect("UTF-8 output path"),
    ]);

    assert!(!output.status.success());
    assert_eq!(
        String::from_utf8_lossy(&output.stderr),
        "error: invalid decision fork: candidate actions are identical, so there is no decision divergence\n"
    );
    assert!(!output_path.exists());
}

#[test]
fn cli_exports_byte_identical_jsonl_for_swapped_candidates() {
    let directory = output_dir("swapped-candidates");
    let fork_path = directory.join("fork.json");
    let pair_path = directory.join("pair.jsonl");
    let swapped_pair_path = directory.join("swapped-pair.jsonl");

    let mine = run_cli(&[
        "mine",
        "fixtures/trajectories/empty-input-success.json",
        "fixtures/trajectories/empty-input-failure.json",
        "--output",
        fork_path.to_str().expect("UTF-8 fork path"),
    ]);
    assert!(
        mine.status.success(),
        "mine failed: {}",
        String::from_utf8_lossy(&mine.stderr)
    );

    // The checked-in fixture is the mined fork with its candidates reversed.
    let mined: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&fork_path).expect("mined fork"))
            .expect("mined fork JSON");
    let swapped: serde_json::Value = serde_json::from_str(
        &fs::read_to_string(project_root().join("fixtures/forks/swapped-candidates.json"))
            .expect("swapped fixture"),
    )
    .expect("swapped fixture JSON");
    assert_eq!(mined["candidates"][0], swapped["candidates"][1]);
    assert_eq!(mined["candidates"][1], swapped["candidates"][0]);

    for (input, output) in [
        (fork_path.to_str().expect("UTF-8 fork path"), &pair_path),
        ("fixtures/forks/swapped-candidates.json", &swapped_pair_path),
    ] {
        let export = run_cli(&[
            "export",
            input,
            "--output",
            output.to_str().expect("UTF-8 pair path"),
        ]);
        assert!(
            export.status.success(),
            "export of {input} failed: {}",
            String::from_utf8_lossy(&export.stderr)
        );
    }

    assert_eq!(
        fs::read(&pair_path).expect("pair JSONL"),
        fs::read(&swapped_pair_path).expect("swapped pair JSONL")
    );
}

#[test]
fn cli_rejects_a_fork_id_that_does_not_match_without_writing_output() {
    let directory = output_dir("mismatched-fork-id");
    let output_path = directory.join("pair.jsonl");

    let output = run_cli(&[
        "export",
        "fixtures/forks/mismatched-fork-id.json",
        "--output",
        output_path.to_str().expect("UTF-8 output path"),
    ]);

    assert!(!output.status.success());
    assert_eq!(
        String::from_utf8_lossy(&output.stderr),
        "error: invalid decision fork: fork_id 'fixture-empty-input@03' does not match divergence_index 3; expected 'fixture-empty-input@3'\n"
    );
    assert!(!output_path.exists());
}

#[test]
fn cli_mine_rejects_empty_trajectory_ids_and_step_content_at_load() {
    let success: serde_json::Value = serde_json::from_str(
        &fs::read_to_string(project_root().join("fixtures/trajectories/empty-input-success.json"))
            .expect("success fixture"),
    )
    .expect("success fixture JSON");
    let failure: serde_json::Value = serde_json::from_str(
        &fs::read_to_string(project_root().join("fixtures/trajectories/empty-input-failure.json"))
            .expect("failure fixture"),
    )
    .expect("failure fixture JSON");

    let mut empty_id = failure.clone();
    empty_id["trajectory_id"] = serde_json::json!("");
    let mut success_blank = success.clone();
    success_blank["steps"][1]["content"] = serde_json::json!("");
    let mut failure_blank = failure;
    failure_blank["steps"][1]["content"] = serde_json::json!("");

    for (name, left, right, expected) in [
        (
            "empty-trajectory-id",
            success.clone(),
            empty_id,
            "error: invalid trajectory: trajectory_id must not be empty or whitespace-only\n",
        ),
        (
            "empty-prefix-content",
            success_blank,
            failure_blank,
            "error: invalid trajectory: step 1 has empty or whitespace-only content\n",
        ),
    ] {
        let directory = output_dir(name);
        let left_path = directory.join("left.json");
        let right_path = directory.join("right.json");
        let output_path = directory.join("fork.json");
        fs::write(&left_path, left.to_string()).expect("left trajectory");
        fs::write(&right_path, right.to_string()).expect("right trajectory");

        let output = run_cli(&[
            "mine",
            left_path.to_str().expect("UTF-8 left path"),
            right_path.to_str().expect("UTF-8 right path"),
            "--output",
            output_path.to_str().expect("UTF-8 output path"),
        ]);

        assert!(!output.status.success(), "{name} unexpectedly succeeded");
        assert_eq!(String::from_utf8_lossy(&output.stderr), expected, "{name}");
        assert!(!output_path.exists(), "{name} wrote output");
    }
}

#[test]
fn cli_mine_rejects_whitespace_only_trajectory_fixtures_at_load() {
    let valid = "fixtures/trajectories/empty-input-success.json";
    for (fixture, expected) in [
        (
            "fixtures/trajectories/whitespace-trajectory-id.json",
            "error: invalid trajectory: trajectory_id must not be empty or whitespace-only\n",
        ),
        // The blank step comes after the divergence, so only the load-time
        // check can catch it; the mined fork would not contain it.
        (
            "fixtures/trajectories/whitespace-step-content.json",
            "error: invalid trajectory: step 4 has empty or whitespace-only content\n",
        ),
    ] {
        for (position, left, right) in [("left", fixture, valid), ("right", valid, fixture)] {
            let directory = output_dir(&format!(
                "whitespace-trajectory-{position}-{}",
                Path::new(fixture)
                    .file_stem()
                    .expect("fixture stem")
                    .to_string_lossy()
            ));
            let output_path = directory.join("fork.json");

            let output = run_cli(&[
                "mine",
                left,
                right,
                "--output",
                output_path.to_str().expect("UTF-8 output path"),
            ]);

            assert_eq!(output.status.code(), Some(1), "{fixture} as {position}");
            assert_eq!(
                String::from_utf8_lossy(&output.stderr),
                expected,
                "{fixture} as {position}"
            );
            assert!(output.stdout.is_empty(), "{fixture} as {position}");
            assert!(
                !output_path.exists(),
                "{fixture} as {position} wrote output"
            );
        }
    }
}

#[test]
fn cli_batch_mines_a_directory_deterministically() {
    let directory = output_dir("batch-directory");
    let input = directory.join("input");
    fs::create_dir(&input).expect("batch input directory");
    for (source, destination) in [
        (
            "fixtures/trajectories/empty-input-success.json",
            "success.json",
        ),
        (
            "fixtures/trajectories/empty-input-failure.json",
            "failure.json",
        ),
    ] {
        fs::copy(project_root().join(source), input.join(destination)).expect("copy trajectory");
    }
    let dataset = directory.join("forks.jsonl");
    let report = directory.join("report.json");

    let output = run_cli(&[
        "mine",
        "--directory",
        input.to_str().expect("UTF-8 input path"),
        "--output",
        dataset.to_str().expect("UTF-8 dataset path"),
        "--report",
        report.to_str().expect("UTF-8 report path"),
    ]);

    assert!(
        output.status.success(),
        "batch mine failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        fs::read_to_string(&dataset)
            .expect("dataset JSONL")
            .lines()
            .count(),
        1
    );
    let report_json: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&report).expect("validation report"))
            .expect("report JSON");
    assert_eq!(report_json["format"], "choicegraph.validation-report");
    assert_eq!(
        report_json["forks"][0]["sources"][0]["path"],
        "failure.json"
    );
    assert_eq!(
        report_json["forks"][0]["sources"][1]["path"],
        "success.json"
    );
    assert!(report_json["errors"].as_array().expect("errors").is_empty());
}

#[test]
fn cli_directory_excludes_outputs_and_rejects_report_collisions() {
    let directory = output_dir("batch-output-exclusion");
    let input = directory.join("input");
    fs::create_dir(&input).expect("batch input directory");
    for fixture in ["empty-input-success.json", "empty-input-failure.json"] {
        fs::copy(
            project_root().join("fixtures/trajectories").join(fixture),
            input.join(fixture),
        )
        .expect("copy trajectory");
    }
    let dataset = input.join("forks.json");
    let report = input.join("forks.report.json");
    let arguments = [
        "mine",
        "--directory",
        input.to_str().expect("UTF-8 input"),
        "--output",
        dataset.to_str().expect("UTF-8 output"),
    ];
    for run in 0..2 {
        let output = run_cli(&arguments);
        assert!(
            output.status.success(),
            "run {run} failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
    let report_json: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&report).expect("report")).expect("report JSON");
    assert_eq!(report_json["files"].as_array().expect("files").len(), 2);

    let collision = run_cli(&[
        "mine",
        "--directory",
        input.to_str().expect("UTF-8 input"),
        "--output",
        dataset.to_str().expect("UTF-8 output"),
        "--report",
        dataset.to_str().expect("UTF-8 output"),
    ]);
    assert_eq!(collision.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&collision.stderr).contains("must differ"));

    let input_path = input.join("empty-input-success.json");
    let original = fs::read(&input_path).expect("original input");
    let collision = run_cli(&[
        "mine",
        "--directory",
        input.to_str().expect("UTF-8 input"),
        "--output",
        dataset.to_str().expect("UTF-8 output"),
        "--report",
        input_path.to_str().expect("UTF-8 input file"),
    ]);
    assert_eq!(collision.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&collision.stderr).contains("must not overwrite input"));
    assert_eq!(fs::read(&input_path).expect("preserved input"), original);
}

#[test]
fn cli_empty_directory_is_an_error() {
    let directory = output_dir("empty-directory");
    let input = directory.join("input");
    fs::create_dir(&input).expect("empty input directory");
    let dataset = directory.join("forks.jsonl");
    let report = directory.join("report.json");

    let output = run_cli(&[
        "mine",
        "--directory",
        input.to_str().expect("UTF-8 input"),
        "--output",
        dataset.to_str().expect("UTF-8 output"),
        "--report",
        report.to_str().expect("UTF-8 report"),
    ]);

    assert_eq!(output.status.code(), Some(1));
    let report: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(report).expect("error report"))
            .expect("report JSON");
    assert_eq!(
        report["errors"][0]["message"],
        "no trajectory JSON or JSONL files were supplied"
    );
}

#[test]
fn cli_writes_batch_report_when_dataset_publication_fails() {
    let directory = output_dir("dataset-write-failure");
    let input = directory.join("input");
    fs::create_dir(&input).expect("batch input directory");
    for fixture in ["empty-input-success.json", "empty-input-failure.json"] {
        fs::copy(
            project_root().join("fixtures/trajectories").join(fixture),
            input.join(fixture),
        )
        .expect("copy trajectory");
    }
    let dataset = directory.join("dataset.jsonl");
    fs::create_dir(&dataset).expect("block dataset publication");
    let report = directory.join("report.json");

    let output = run_cli(&[
        "mine",
        "--directory",
        input.to_str().expect("UTF-8 input"),
        "--output",
        dataset.to_str().expect("UTF-8 output"),
        "--report",
        report.to_str().expect("UTF-8 report"),
    ]);

    assert_eq!(output.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&output.stderr).contains("could not write"));
    let report: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(report).expect("report despite write failure"))
            .expect("report JSON");
    assert_eq!(report["files"].as_array().expect("files").len(), 2);
    assert_eq!(report["forks"].as_array().expect("forks").len(), 1);
}

#[test]
fn cli_mines_and_exports_an_n_way_fork() {
    let directory = output_dir("n-way");
    let input = directory.join("input");
    fs::create_dir(&input).expect("N-way input directory");
    for fixture in ["empty-input-success.json", "empty-input-failure.json"] {
        fs::copy(
            project_root().join("fixtures/trajectories").join(fixture),
            input.join(fixture),
        )
        .expect("copy trajectory");
    }
    let mut third: serde_json::Value = serde_json::from_str(
        &fs::read_to_string(project_root().join("fixtures/trajectories/empty-input-failure.json"))
            .expect("failure fixture"),
    )
    .expect("failure JSON");
    third["trajectory_id"] = serde_json::json!("attempt-rewrite-parser");
    third["steps"][3]["content"] =
        serde_json::json!("Rewrite the parser without adding a regression test.");
    fs::write(input.join("third.json"), third.to_string()).expect("third trajectory");
    let dataset = directory.join("forks.jsonl");
    let report = directory.join("report.json");

    let mine = run_cli(&[
        "mine",
        "--directory",
        input.to_str().expect("UTF-8 input path"),
        "--output",
        dataset.to_str().expect("UTF-8 dataset path"),
        "--report",
        report.to_str().expect("UTF-8 report path"),
    ]);

    assert!(
        mine.status.success(),
        "N-way mine failed: {}",
        String::from_utf8_lossy(&mine.stderr)
    );
    let fork_json = fs::read_to_string(&dataset).expect("N-way dataset");
    let fork: serde_json::Value = serde_json::from_str(&fork_json).expect("N-way fork");
    assert_eq!(fork["candidates"].as_array().expect("candidates").len(), 3);
    let fork_path = directory.join("fork.json");
    fs::write(&fork_path, &fork_json).expect("single N-way fork");
    let preferences = directory.join("pairs.jsonl");
    let export = run_cli(&[
        "export",
        fork_path.to_str().expect("UTF-8 fork path"),
        "--output",
        preferences.to_str().expect("UTF-8 preferences path"),
    ]);
    assert!(export.status.success());
    let pairs = fs::read_to_string(&preferences).expect("N-way preferences");
    assert_eq!(pairs.lines().count(), 2);
    assert!(!pairs.contains("hidden_outcome"));
    assert!(!pairs.contains("verified result"));
}

#[test]
fn cli_batch_reports_a_malformed_file_and_keeps_valid_forks() {
    let directory = output_dir("batch-malformed");
    let input = directory.join("input");
    fs::create_dir(&input).expect("batch input directory");
    for fixture in ["empty-input-success.json", "empty-input-failure.json"] {
        fs::copy(
            project_root().join("fixtures/trajectories").join(fixture),
            input.join(fixture),
        )
        .expect("copy trajectory");
    }
    fs::write(input.join("malformed.json"), "{ not JSON").expect("malformed input");
    let dataset = directory.join("forks.jsonl");
    let report = directory.join("report.json");

    let output = run_cli(&[
        "mine",
        "--directory",
        input.to_str().expect("UTF-8 input path"),
        "--output",
        dataset.to_str().expect("UTF-8 dataset path"),
        "--report",
        report.to_str().expect("UTF-8 report path"),
    ]);

    assert_eq!(output.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&output.stderr).contains("found 1 error"));
    assert_eq!(
        fs::read_to_string(&dataset)
            .expect("partial dataset")
            .lines()
            .count(),
        1
    );
    let report_json: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&report).expect("validation report"))
            .expect("report JSON");
    let malformed = report_json["files"]
        .as_array()
        .expect("file reports")
        .iter()
        .find(|file| file["path"] == "malformed.json")
        .expect("malformed file report");
    assert_eq!(malformed["valid"], false);
    assert!(
        malformed["error"]
            .as_str()
            .expect("file error")
            .contains("malformed trajectory JSON")
    );
}

#[test]
fn cli_batch_mines_a_manifest_with_relative_sources() {
    let directory = output_dir("batch-manifest");
    let input = directory.join("input");
    fs::create_dir(&input).expect("manifest input directory");
    for fixture in ["empty-input-success.json", "empty-input-failure.json"] {
        fs::copy(
            project_root().join("fixtures/trajectories").join(fixture),
            input.join(fixture),
        )
        .expect("copy trajectory");
    }
    let manifest = input.join("manifest.json");
    fs::write(
        &manifest,
        serde_json::json!(["empty-input-failure.json", "empty-input-success.json"]).to_string(),
    )
    .expect("manifest JSON");
    let dataset = directory.join("forks.jsonl");
    let report = directory.join("report.json");

    let output = run_cli(&[
        "mine",
        "--manifest",
        manifest.to_str().expect("UTF-8 manifest path"),
        "--output",
        dataset.to_str().expect("UTF-8 dataset path"),
        "--report",
        report.to_str().expect("UTF-8 report path"),
    ]);

    assert!(
        output.status.success(),
        "manifest mine failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let report_json: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&report).expect("validation report"))
            .expect("report JSON");
    assert_eq!(
        report_json["forks"][0]["sources"][0]["path"],
        "empty-input-failure.json"
    );
}

#[test]
fn cli_inspects_quality_and_rejects_label_leakage() {
    let directory = output_dir("inspect");
    let dataset = directory.join("forks.jsonl");
    let mining_report = directory.join("mining-report.json");
    let preferences = directory.join("pairs.jsonl");
    let inspection = directory.join("inspection.json");
    let mine = run_cli(&[
        "mine",
        "--manifest",
        "fixtures/manifests/empty-input.json",
        "--output",
        dataset.to_str().expect("UTF-8 dataset path"),
        "--report",
        mining_report.to_str().expect("UTF-8 mining report path"),
    ]);
    assert!(mine.status.success());
    let export = run_cli(&[
        "export",
        "fixtures/forks/swapped-candidates.json",
        "--output",
        preferences.to_str().expect("UTF-8 preferences path"),
    ]);
    assert!(export.status.success());

    let output = run_cli(&[
        "inspect",
        dataset.to_str().expect("UTF-8 dataset path"),
        preferences.to_str().expect("UTF-8 preferences path"),
        "--output",
        inspection.to_str().expect("UTF-8 inspection path"),
    ]);

    assert!(
        output.status.success(),
        "inspection failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let report: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&inspection).expect("inspection report"))
            .expect("inspection JSON");
    assert_eq!(report["forks"], 1);
    assert_eq!(report["valid_forks"], 1);
    assert_eq!(report["verified_candidates"], 2);
    assert_eq!(report["unverified_candidates"], 0);
    assert_eq!(report["divergence_depths"][0]["divergence_index"], 3);
    assert!(
        report["label_leakage"]
            .as_array()
            .expect("leaks")
            .is_empty()
    );

    let mut leaked: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&preferences).expect("preference JSONL"))
            .expect("preference JSON");
    leaked["status"] = serde_json::json!("success");
    leaked["shared_prefix"][0]["content"] =
        serde_json::json!("The empty-input regression test and full parser suite pass.");
    fs::write(&preferences, leaked.to_string()).expect("leaked preference");

    let output = run_cli(&[
        "inspect",
        dataset.to_str().expect("UTF-8 dataset path"),
        preferences.to_str().expect("UTF-8 preferences path"),
        "--output",
        inspection.to_str().expect("UTF-8 inspection path"),
    ]);

    assert_eq!(output.status.code(), Some(1));
    let report: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&inspection).expect("updated inspection"))
            .expect("inspection JSON");
    let issues = report["label_leakage"].as_array().expect("leakage issues");
    assert!(issues.iter().any(|issue| {
        issue
            .as_str()
            .is_some_and(|issue| issue.contains("hidden label field"))
    }));
    assert!(issues.iter().any(|issue| {
        issue
            .as_str()
            .is_some_and(|issue| issue.contains("hidden evidence"))
    }));
}

#[test]
fn cli_usage_errors_exit_with_code_two() {
    for arguments in [
        vec![],
        vec!["mine"],
        vec!["export", "fixtures/forks/swapped-candidates.json"],
        vec!["unknown"],
    ] {
        let output = run_cli(&arguments);
        assert_eq!(output.status.code(), Some(2), "{arguments:?}");
        assert!(output.stdout.is_empty(), "{arguments:?}");
        assert!(
            String::from_utf8_lossy(&output.stderr).contains("Usage:"),
            "{arguments:?}"
        );
    }
}

#[test]
fn cli_export_rejects_whitespace_only_fork_fixtures_without_writing_output() {
    for (fixture, expected) in [
        (
            "fixtures/forks/whitespace-candidate-trajectory-id.json",
            "error: invalid decision fork: candidate trajectory_id must not be empty or whitespace-only\n",
        ),
        (
            "fixtures/forks/whitespace-prefix-content.json",
            "error: invalid decision fork: shared_prefix step 1 has empty or whitespace-only content\n",
        ),
    ] {
        let directory = output_dir(&format!(
            "whitespace-fork-{}",
            Path::new(fixture)
                .file_stem()
                .expect("fixture stem")
                .to_string_lossy()
        ));
        let output_path = directory.join("pair.jsonl");

        let output = run_cli(&[
            "export",
            fixture,
            "--output",
            output_path.to_str().expect("UTF-8 output path"),
        ]);

        assert_eq!(output.status.code(), Some(1), "{fixture}");
        assert_eq!(
            String::from_utf8_lossy(&output.stderr),
            expected,
            "{fixture}"
        );
        assert!(!output_path.exists(), "{fixture} wrote output");
    }
}
