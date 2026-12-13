use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};

use choicegraph::{
    DecisionFork, Trajectory, convert_chat_jsonl, convert_generic_jsonl, native_trajectories_jsonl,
};
use serde_json::{Value, json};

fn root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
}

fn output_dir(name: &str) -> PathBuf {
    let directory = root()
        .join("target/round-3-tests")
        .join(format!("{name}-{}", std::process::id()));
    fs::create_dir_all(&directory).unwrap();
    directory
}

fn run(arguments: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_choicegraph"))
        .current_dir(root())
        .args(arguments)
        .output()
        .unwrap()
}

fn bom_crlf(bytes: &[u8]) -> Vec<u8> {
    let text = String::from_utf8(bytes.to_vec())
        .unwrap()
        .replace('\n', "\r\n");
    let mut output = b"\xef\xbb\xbf".to_vec();
    output.extend_from_slice(text.as_bytes());
    output
}

#[test]
fn bom_and_crlf_are_accepted_without_changing_native_output() {
    let trajectory =
        fs::read_to_string(root().join("fixtures/trajectories/empty-input-success.json")).unwrap();
    let expected = Trajectory::from_json(&trajectory).unwrap();
    assert_eq!(
        Trajectory::from_json(
            String::from_utf8(bom_crlf(trajectory.as_bytes()))
                .unwrap()
                .trim_start_matches('\u{feff}')
        )
        .unwrap(),
        expected
    );
    let fork = fs::read_to_string(root().join("fixtures/forks/swapped-candidates.json")).unwrap();
    let expected = DecisionFork::from_json(&fork).unwrap();
    assert_eq!(
        DecisionFork::from_json(
            String::from_utf8(bom_crlf(fork.as_bytes()))
                .unwrap()
                .trim_start_matches('\u{feff}')
        )
        .unwrap(),
        expected
    );

    let generic = include_bytes!("../fixtures/logs/minimal.jsonl");
    let normal = convert_generic_jsonl(generic).unwrap();
    let tolerant = convert_generic_jsonl(&bom_crlf(generic)).unwrap();
    assert_eq!(normal, tolerant);
    let chat = include_bytes!("../fixtures/logs/chat-minimal.jsonl");
    assert_eq!(convert_chat_jsonl(&bom_crlf(chat)).unwrap(), normal);

    let first = String::from_utf8(generic.to_vec()).unwrap();
    let line = first.lines().next().unwrap();
    let duplicate = format!("\u{feff}{line}\r\n{line}\n");
    let report = convert_generic_jsonl(duplicate.as_bytes()).unwrap().report;
    assert_eq!(report.records, 2);
    assert_eq!(report.converted, 1);
    assert_eq!(
        report.issues[0].message,
        "duplicate task_id and trajectory_id"
    );

    let directory = output_dir("bom-jsonl-mine");
    let input = directory.join("native.jsonl");
    fs::write(
        &input,
        bom_crlf(
            native_trajectories_jsonl(&normal.trajectories)
                .unwrap()
                .as_bytes(),
        ),
    )
    .unwrap();
    let output = directory.join("forks.jsonl");
    let report = directory.join("report.json");
    let mined = run(&[
        "mine",
        "--jsonl",
        input.to_str().unwrap(),
        "--output",
        output.to_str().unwrap(),
        "--report",
        report.to_str().unwrap(),
    ]);
    assert!(mined.status.success(), "{mined:?}");
    assert!(!fs::read(&output).unwrap().is_empty());
}

#[test]
fn chat_adapter_is_deterministic_bounded_and_content_free() {
    let generic = convert_generic_jsonl(include_bytes!("../fixtures/logs/minimal.jsonl")).unwrap();
    let chat = convert_chat_jsonl(include_bytes!("../fixtures/logs/chat-minimal.jsonl")).unwrap();
    assert_eq!(chat, generic);
    assert_eq!(
        chat,
        convert_chat_jsonl(include_bytes!("../fixtures/logs/chat-minimal.jsonl")).unwrap()
    );

    let mut malformed = b"\xef\xbb\xbf".to_vec();
    malformed
        .extend_from_slice(b"{\"task_id\":\"secret-sentinel\",\"unknown\":\"secret-value\"}\r\n");
    let report = convert_chat_jsonl(&malformed).unwrap().report;
    assert_eq!(report.issues.len(), 1);
    assert!(!report.issues[0].message.contains("secret"));

    let oversized = json!({
        "task_id": "task",
        "trajectory_id": "attempt",
        "messages": (0..=choicegraph::MAX_GENERIC_LOG_STEPS)
            .map(|_| json!({"role":"user","content":"x"}))
            .collect::<Vec<_>>(),
        "outcome": {"status":"success","verified":true,"evidence":"checked"}
    });
    let report = convert_chat_jsonl(oversized.to_string().as_bytes())
        .unwrap()
        .report;
    assert_eq!(report.converted, 0);
    assert!(report.issues[0].message.contains("maximum"));

    let directory = output_dir("chat-convert-cli");
    let output = directory.join("trajectories.jsonl");
    let report = directory.join("losses.json");
    let converted = run(&[
        "convert",
        "fixtures/logs/chat-minimal.jsonl",
        "--input-format",
        "chat",
        "--output",
        output.to_str().unwrap(),
        "--report",
        report.to_str().unwrap(),
    ]);
    assert!(converted.status.success(), "{converted:?}");
    assert_eq!(
        fs::read_to_string(output).unwrap(),
        native_trajectories_jsonl(&generic.trajectories).unwrap()
    );
}

#[test]
fn validate_checks_all_shapes_with_per_line_content_free_errors() {
    for arguments in [
        vec![
            "validate",
            "fixtures/trajectories/empty-input-success.json",
            "--kind",
            "trajectories",
        ],
        vec![
            "validate",
            "fixtures/forks/swapped-candidates.json",
            "--kind",
            "forks",
        ],
        vec![
            "validate",
            "fixtures/exports/empty-input-preference.jsonl",
            "--kind",
            "pairs",
            "--jsonl",
        ],
    ] {
        let output = run(&arguments);
        assert!(output.status.success(), "{arguments:?}: {output:?}");
    }

    let directory = output_dir("validate");
    let valid: Value = serde_json::from_str(
        &fs::read_to_string(root().join("fixtures/trajectories/empty-input-success.json")).unwrap(),
    )
    .unwrap();
    let mut blank = valid.clone();
    blank["steps"][0]["content"] = json!("   ");
    blank["steps"][1]["content"] = json!("secret-step-sentinel");
    let mut unknown = valid;
    unknown["secret-field-sentinel"] = json!("secret-value");
    let input = directory.join("invalid.jsonl");
    fs::write(
        &input,
        bom_crlf(format!("{}\n{}\n", blank, unknown).as_bytes()),
    )
    .unwrap();
    let output = run(&[
        "validate",
        input.to_str().unwrap(),
        "--kind",
        "trajectories",
        "--jsonl",
    ]);
    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.contains(":1:"), "{stderr}");
    assert!(stderr.contains(":2:"), "{stderr}");
    assert!(stderr.contains("validation found 2 error(s)"));
    assert!(!stderr.contains("secret"), "{stderr}");

    let empty = directory.join("empty.jsonl");
    fs::write(&empty, "\r\n").unwrap();
    assert_eq!(
        run(&[
            "validate",
            empty.to_str().unwrap(),
            "--kind",
            "pairs",
            "--jsonl"
        ])
        .status
        .code(),
        Some(1)
    );
}

#[test]
fn mine_errors_do_not_quote_record_values() {
    let directory = output_dir("content-free-mine");
    let left = directory.join("left.json");
    let right = directory.join("right.json");
    let mut left_value: Value = serde_json::from_str(
        &fs::read_to_string(root().join("fixtures/trajectories/empty-input-success.json")).unwrap(),
    )
    .unwrap();
    left_value["task_id"] = json!("secret-left-task");
    left_value["steps"][0]["content"] = json!("secret-step-content");
    fs::write(&left, serde_json::to_vec(&left_value).unwrap()).unwrap();
    let mut right_value: Value = serde_json::from_str(
        &fs::read_to_string(root().join("fixtures/trajectories/empty-input-failure.json")).unwrap(),
    )
    .unwrap();
    right_value["task_id"] = json!("secret-right-task");
    fs::write(&right, serde_json::to_vec(&right_value).unwrap()).unwrap();
    let output = run(&[
        "mine",
        left.to_str().unwrap(),
        right.to_str().unwrap(),
        "--output",
        directory.join("fork.json").to_str().unwrap(),
    ]);
    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(!stderr.contains("secret"), "{stderr}");

    let malformed = directory.join("malformed.json");
    fs::write(&malformed, b"{\"secret-sentinel\":\"secret-value\"}").unwrap();
    let manifest = directory.join("manifest.json");
    fs::write(
        &manifest,
        serde_json::to_vec(&json!([
            root().join("fixtures/trajectories/empty-input-success.json"),
            root().join("fixtures/trajectories/empty-input-failure.json"),
            malformed
        ]))
        .unwrap(),
    )
    .unwrap();
    let report = directory.join("batch-report.json");
    let batch = run(&[
        "mine",
        "--manifest",
        manifest.to_str().unwrap(),
        "--output",
        directory.join("forks.jsonl").to_str().unwrap(),
        "--report",
        report.to_str().unwrap(),
    ]);
    assert_eq!(batch.status.code(), Some(1));
    let report: Value = serde_json::from_slice(&fs::read(report).unwrap()).unwrap();
    for error in report["files"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|file| file["error"].as_str())
    {
        assert!(!error.contains("secret"), "{error}");
    }
}

#[test]
fn inspection_golden_covers_attempts_outcomes_and_prefix_stats() {
    let conversion =
        convert_generic_jsonl(include_bytes!("../fixtures/logs/minimal.jsonl")).unwrap();
    let directory = output_dir("inspection-stats");
    let native = directory.join("native.jsonl");
    let dataset = directory.join("forks.jsonl");
    let pairs = directory.join("pairs.jsonl");
    let inspection = directory.join("inspection.json");
    fs::write(
        &native,
        native_trajectories_jsonl(&conversion.trajectories).unwrap(),
    )
    .unwrap();
    assert!(
        run(&[
            "mine",
            "--jsonl",
            native.to_str().unwrap(),
            "--output",
            dataset.to_str().unwrap()
        ])
        .status
        .success()
    );
    assert!(
        run(&[
            "export",
            "--dataset",
            dataset.to_str().unwrap(),
            "--output",
            pairs.to_str().unwrap()
        ])
        .status
        .success()
    );
    let inspected = run(&[
        "inspect",
        dataset.to_str().unwrap(),
        pairs.to_str().unwrap(),
        "--output",
        inspection.to_str().unwrap(),
    ]);
    assert!(inspected.status.success(), "{inspected:?}");
    let report: Value = serde_json::from_slice(&fs::read(&inspection).unwrap()).unwrap();
    assert_eq!(
        report["tasks"][0],
        json!({
            "task_id": "fixture-empty-input",
            "forks": 1,
            "attempts": 2,
            "successes": 1,
            "failures": 1,
            "longest_shared_prefix": 3
        })
    );
    assert_eq!(report["outcomes"], json!({"successes":1,"failures":1}));
    assert_eq!(
        report["shared_prefix"],
        json!({
            "shortest": 3,
            "longest": 3,
            "total_steps": 3,
            "longest_fork_ids": ["fixture-empty-input@3"]
        })
    );
    let second = directory.join("inspection-second.json");
    assert!(
        run(&[
            "inspect",
            dataset.to_str().unwrap(),
            pairs.to_str().unwrap(),
            "--output",
            second.to_str().unwrap(),
        ])
        .status
        .success()
    );
    assert_eq!(fs::read(inspection).unwrap(), fs::read(second).unwrap());
}

#[cfg(unix)]
#[test]
fn hard_link_collisions_are_rejected_before_publication() {
    let directory = output_dir("hard-links");
    let fork = directory.join("fork.json");
    fs::copy(root().join("fixtures/forks/swapped-candidates.json"), &fork).unwrap();
    let output = directory.join("pairs.jsonl");
    fs::hard_link(&fork, &output).unwrap();
    let before = fs::read(&fork).unwrap();
    assert_eq!(
        run(&[
            "export",
            fork.to_str().unwrap(),
            "--output",
            output.to_str().unwrap()
        ])
        .status
        .code(),
        Some(1)
    );
    assert_eq!(fs::read(&fork).unwrap(), before);

    let generic = directory.join("generic.jsonl");
    fs::write(&generic, include_bytes!("../fixtures/logs/minimal.jsonl")).unwrap();
    let converted = directory.join("converted.jsonl");
    fs::hard_link(&generic, &converted).unwrap();
    assert_eq!(
        run(&[
            "convert",
            generic.to_str().unwrap(),
            "--output",
            converted.to_str().unwrap(),
            "--report",
            directory.join("conversion.json").to_str().unwrap(),
        ])
        .status
        .code(),
        Some(1)
    );

    let left = directory.join("left.json");
    fs::copy(
        root().join("fixtures/trajectories/empty-input-success.json"),
        &left,
    )
    .unwrap();
    let left_before = fs::read(&left).unwrap();
    let mined = directory.join("mined.json");
    fs::hard_link(&left, &mined).unwrap();
    assert_eq!(
        run(&[
            "mine",
            left.to_str().unwrap(),
            "fixtures/trajectories/empty-input-failure.json",
            "--output",
            mined.to_str().unwrap(),
        ])
        .status
        .code(),
        Some(1)
    );
    assert_eq!(fs::read(&left).unwrap(), left_before);

    let report = directory.join("batch-report.json");
    let linked_input = directory.join("linked-input.json");
    fs::copy(
        root().join("fixtures/trajectories/empty-input-success.json"),
        &linked_input,
    )
    .unwrap();
    fs::hard_link(&linked_input, &report).unwrap();
    let manifest = directory.join("linked-manifest.json");
    fs::write(
        &manifest,
        serde_json::to_vec(&json!([
            linked_input,
            root().join("fixtures/trajectories/empty-input-failure.json")
        ]))
        .unwrap(),
    )
    .unwrap();
    assert_eq!(
        run(&[
            "mine",
            "--manifest",
            manifest.to_str().unwrap(),
            "--output",
            directory.join("batch.jsonl").to_str().unwrap(),
            "--report",
            report.to_str().unwrap(),
        ])
        .status
        .code(),
        Some(1)
    );
}

#[test]
fn library_parsers_reject_a_byte_order_mark_inside_the_document_text() {
    let trajectory =
        fs::read_to_string(root().join("fixtures/trajectories/empty-input-success.json")).unwrap();
    let with_bom = format!("\u{feff}{trajectory}");
    assert!(Trajectory::from_json(&with_bom).is_err());
}
