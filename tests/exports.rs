use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};

use choicegraph::{
    DecisionFork, MAX_GENERIC_LOG_BYTES, PreferencePair, preference_chat_jsonl, preference_pairs,
    preference_pairs_csv, preference_pairs_jsonl,
};
use serde_json::{Value, json};

fn project_root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
}

fn output_dir(test_name: &str) -> PathBuf {
    let directory = project_root()
        .join("target/export-tests")
        .join(format!("{test_name}-{}", std::process::id()));
    fs::create_dir_all(&directory).expect("create export test directory");
    directory
}

fn run_cli(arguments: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_choicegraph"))
        .current_dir(project_root())
        .args(arguments)
        .output()
        .expect("run choicegraph CLI")
}

fn fixture_fork() -> DecisionFork {
    DecisionFork::from_json(include_str!("../fixtures/forks/swapped-candidates.json"))
        .expect("fixture fork")
}

fn outputs(pairs: &[PreferencePair]) -> (String, String, String) {
    (
        preference_pairs_jsonl(pairs).expect("preference JSONL"),
        preference_chat_jsonl(pairs).expect("chat JSONL"),
        preference_pairs_csv(pairs),
    )
}

#[test]
fn all_export_formats_match_golden_fixtures_and_omit_hidden_labels() {
    let fork = fixture_fork();
    let pairs = preference_pairs(&fork).expect("preference pairs");
    assert!(
        pairs
            .iter()
            .all(|pair| matches!(pair.shared_prefix, std::borrow::Cow::Borrowed(_)))
    );
    let (pairs_jsonl, chat_jsonl, csv) = outputs(&pairs);

    assert_eq!(
        pairs_jsonl,
        include_str!("../fixtures/exports/empty-input-preference.jsonl")
    );
    assert_eq!(
        chat_jsonl,
        include_str!("../fixtures/exports/empty-input-chat.jsonl")
    );
    assert_eq!(
        csv,
        include_str!("../fixtures/exports/empty-input-summary.csv")
    );

    for exported in [&pairs_jsonl, &chat_jsonl, &csv] {
        for candidate in &fork.candidates {
            assert!(!exported.contains(&candidate.trajectory_id));
            assert!(!exported.contains(&candidate.hidden_outcome.evidence));
        }
        for hidden_field in [
            "candidates",
            "hidden_outcome",
            "outcome",
            "evidence",
            "verified",
            "status",
        ] {
            assert!(!exported.contains(hidden_field));
        }
    }

    let chat: Value = serde_json::from_str(&chat_jsonl).expect("chat JSON");
    let mut chat_keys = chat
        .as_object()
        .expect("chat object")
        .keys()
        .map(String::as_str)
        .collect::<Vec<_>>();
    chat_keys.sort_unstable();
    assert_eq!(
        chat_keys,
        ["chosen", "fork_id", "prompt", "rejected", "task_id"]
    );
    assert_eq!(chat["prompt"][0]["role"], "user");
    assert_eq!(chat["prompt"][1]["role"], "assistant");
    assert_eq!(chat["chosen"]["role"], "assistant");
    assert_eq!(chat["rejected"]["role"], "assistant");
}

#[test]
fn every_three_way_candidate_permutation_has_identical_exports() {
    let mut value = serde_json::to_value(fixture_fork()).expect("fork JSON");
    value["version"] = json!(2);
    let mut third = value["candidates"][0].clone();
    third["trajectory_id"] = json!("attempt-rewrite-parser");
    third["action"] = json!("Rewrite the parser without adding a regression test.");
    third["hidden_outcome"]["evidence"] = json!("The parser rewrite fails its regression test.");
    value["candidates"]
        .as_array_mut()
        .expect("candidates")
        .push(third);
    let candidates = value["candidates"].as_array().expect("candidates").clone();
    let mut expected = None;

    for first in 0..3 {
        for second in 0..3 {
            for third in 0..3 {
                if first == second || first == third || second == third {
                    continue;
                }
                let mut permuted = value.clone();
                permuted["candidates"] =
                    json!([candidates[first], candidates[second], candidates[third]]);
                let fork = DecisionFork::from_json(&permuted.to_string()).expect("valid fork");
                assert_eq!(fork.fork_id, "fixture-empty-input@3");
                let actual = outputs(&preference_pairs(&fork).expect("preference pairs"));
                if let Some(reference) = &expected {
                    assert_eq!(&actual, reference);
                } else {
                    expected = Some(actual);
                }
            }
        }
    }

    let (pairs, chat, csv) = expected.expect("six permutations");
    assert_eq!(pairs.lines().count(), 2);
    assert_eq!(chat.lines().count(), 2);
    assert_eq!(csv.lines().count(), 3);
}

#[test]
fn csv_quoting_preserves_commas_quotes_and_newlines() {
    let fork = fixture_fork();
    let mut pair = preference_pairs(&fork).expect("pairs").remove(0);
    pair.task_id = "task,\"one\"\nnext".to_owned();
    pair.fork_id = "fork,+@=-3".to_owned();
    pair.chosen = "choose \"carefully\", then\r\ncontinue".to_owned();
    pair.rejected = "reject".to_owned();

    assert_eq!(
        preference_pairs_csv(&[pair]),
        "task_id,fork_id,chosen,rejected\n\"task,\"\"one\"\"\nnext\",\"fork,+@=-3\",\"choose \"\"carefully\"\", then\r\ncontinue\",\"reject\"\n"
    );
}

#[test]
fn cli_export_formats_match_goldens_and_default_remains_pairs() {
    let directory = output_dir("golden-cli");
    for (format, golden) in [
        (
            "pairs",
            include_str!("../fixtures/exports/empty-input-preference.jsonl"),
        ),
        (
            "chat",
            include_str!("../fixtures/exports/empty-input-chat.jsonl"),
        ),
        (
            "csv",
            include_str!("../fixtures/exports/empty-input-summary.csv"),
        ),
    ] {
        let output_path = directory.join(format!("{format}.out"));
        let output = run_cli(&[
            "export",
            "fixtures/forks/swapped-candidates.json",
            "--format",
            format,
            "--output",
            output_path.to_str().expect("UTF-8 output"),
        ]);
        assert!(output.status.success(), "{format}: {output:?}");
        assert_eq!(fs::read_to_string(output_path).expect("export"), golden);
    }

    let default_path = directory.join("default.out");
    let output = run_cli(&[
        "export",
        "fixtures/forks/swapped-candidates.json",
        "--output",
        default_path.to_str().expect("UTF-8 output"),
    ]);
    assert!(output.status.success());
    assert_eq!(
        fs::read_to_string(default_path).expect("default export"),
        include_str!("../fixtures/exports/empty-input-preference.jsonl")
    );
}

#[test]
fn cli_dataset_exports_are_sorted_deduped_and_order_independent() {
    let directory = output_dir("dataset-order");
    let original = serde_json::to_value(fixture_fork()).expect("fork JSON");
    let mut second = original.clone();
    second["task_id"] = json!("a-task");
    second["fork_id"] = json!("a-task@3");
    let mut duplicate = original.clone();
    duplicate["candidates"]
        .as_array_mut()
        .expect("candidates")
        .reverse();
    let forward = directory.join("forward.jsonl");
    let reversed = directory.join("reversed.jsonl");
    for (path, records) in [
        (&forward, vec![&original, &second, &duplicate]),
        (&reversed, vec![&duplicate, &second, &original]),
    ] {
        let contents = records
            .into_iter()
            .map(|record| record.to_string() + "\n")
            .collect::<String>();
        fs::write(path, contents).expect("dataset input");
    }

    for format in ["pairs", "chat", "csv"] {
        let mut exports = Vec::new();
        for (name, input) in [("forward", &forward), ("reversed", &reversed)] {
            let output_path = directory.join(format!("{name}-{format}.out"));
            let output = run_cli(&[
                "export",
                "--dataset",
                input.to_str().expect("UTF-8 input"),
                "--format",
                format,
                "--output",
                output_path.to_str().expect("UTF-8 output"),
            ]);
            assert!(output.status.success(), "{format}: {output:?}");
            exports.push(fs::read_to_string(output_path).expect("dataset export"));
        }
        assert_eq!(exports[0], exports[1], "{format}");
        let lines = exports[0].lines().collect::<Vec<_>>();
        let offset = usize::from(format == "csv");
        assert_eq!(lines.len(), 2 + offset, "{format}");
        assert!(lines[offset].contains("a-task"), "{format}");
        assert!(
            lines[offset + 1].contains("fixture-empty-input"),
            "{format}"
        );
    }
}

#[test]
fn cli_rejects_malformed_datasets_for_every_format_without_output() {
    let directory = output_dir("malformed-dataset");
    let input = directory.join("malformed.jsonl");
    fs::write(&input, "{not JSON}\n").expect("malformed dataset");

    for format in ["pairs", "chat", "csv"] {
        let output_path = directory.join(format!("{format}.out"));
        let output = run_cli(&[
            "export",
            "--dataset",
            input.to_str().expect("UTF-8 input"),
            "--format",
            format,
            "--output",
            output_path.to_str().expect("UTF-8 output"),
        ]);
        assert_eq!(output.status.code(), Some(1), "{format}");
        assert!(String::from_utf8_lossy(&output.stderr).contains("JSONL line 1"));
        assert!(!output_path.exists(), "{format}");
    }
}

#[test]
fn cli_rejects_duplicate_candidate_actions_for_every_format() {
    let directory = output_dir("invalid-fork");
    for format in ["pairs", "chat", "csv"] {
        let output_path = directory.join(format!("{format}.out"));
        let output = run_cli(&[
            "export",
            "fixtures/forks/identical-candidate-actions.json",
            "--format",
            format,
            "--output",
            output_path.to_str().expect("UTF-8 output"),
        ]);
        assert_eq!(output.status.code(), Some(1), "{format}");
        assert!(
            String::from_utf8_lossy(&output.stderr).contains("candidate actions are identical")
        );
        assert!(!output_path.exists(), "{format}");
    }
}

#[test]
fn cli_export_refuses_to_replace_its_input() {
    let directory = output_dir("input-collision");
    let input = directory.join("input.jsonl");
    fs::write(
        &input,
        include_str!("../fixtures/forks/swapped-candidates.json"),
    )
    .expect("export input");
    let original = fs::read(&input).expect("original input");

    for dataset in [false, true] {
        let mut arguments = vec!["export"];
        if dataset {
            arguments.push("--dataset");
        }
        arguments.extend([
            input.to_str().expect("UTF-8 input"),
            "--output",
            input.to_str().expect("UTF-8 output"),
        ]);
        let output = run_cli(&arguments);

        assert_eq!(output.status.code(), Some(1), "dataset={dataset}");
        assert!(String::from_utf8_lossy(&output.stderr).contains("distinct paths"));
        assert_eq!(fs::read(&input).expect("preserved input"), original);
    }
}

#[test]
fn cli_dataset_export_rejects_oversize_input_without_output() {
    let directory = output_dir("oversize-input");
    let input = directory.join("oversize.jsonl");
    let output_path = directory.join("pairs.jsonl");
    fs::write(&input, vec![b'\n'; MAX_GENERIC_LOG_BYTES + 1]).expect("oversize input");

    let output = run_cli(&[
        "export",
        "--dataset",
        input.to_str().expect("UTF-8 input"),
        "--output",
        output_path.to_str().expect("UTF-8 output"),
    ]);

    assert_eq!(output.status.code(), Some(1));
    assert!(
        String::from_utf8_lossy(&output.stderr)
            .contains(&format!("exceeds {MAX_GENERIC_LOG_BYTES} bytes"))
    );
    assert!(!output_path.exists());
}
