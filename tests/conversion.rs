use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};

use choicegraph::{
    ConversionError, FORMAT_VERSION, MAX_GENERIC_LOG_BYTES, MAX_GENERIC_LOG_ID_BYTES,
    MAX_GENERIC_LOG_LINE_BYTES, MAX_GENERIC_LOG_RECORDS, MAX_GENERIC_LOG_STEPS,
    MAX_GENERIC_LOG_TEXT_BYTES, TRAJECTORY_FORMAT, Trajectory, convert_generic_jsonl,
    native_trajectories_jsonl,
};
use serde_json::{Value, json};

fn project_root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
}

fn output_dir(test_name: &str) -> PathBuf {
    let directory = project_root()
        .join("target/conversion-tests")
        .join(format!("{test_name}-{}", std::process::id()));
    fs::create_dir_all(&directory).expect("create conversion test directory");
    directory
}

fn run_cli(arguments: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_choicegraph"))
        .current_dir(project_root())
        .args(arguments)
        .output()
        .expect("run choicegraph CLI")
}

fn record(index: usize) -> Value {
    json!({
        "task_id": format!("task-{}", index % 2),
        "trajectory_id": format!("attempt-{index}"),
        "steps": [{"kind":"observation","content":format!("observation {index}")}],
        "outcome": {
            "status": if index % 2 == 0 { "success" } else { "failure" },
            "verified": true,
            "evidence": format!("evidence {index}")
        }
    })
}

fn jsonl(records: &[Value]) -> Vec<u8> {
    records
        .iter()
        .map(|record| record.to_string() + "\n")
        .collect::<String>()
        .into_bytes()
}

#[test]
fn converts_generic_records_to_sorted_valid_native_jsonl() {
    let input = include_bytes!("../fixtures/logs/minimal.jsonl");
    let conversion = convert_generic_jsonl(input).expect("convert fixture");

    assert_eq!(conversion.report.format, "choicegraph.conversion-report");
    assert_eq!(conversion.report.version, FORMAT_VERSION);
    assert_eq!(conversion.report.records, 2);
    assert_eq!(conversion.report.converted, 2);
    assert!(conversion.report.issues.is_empty());
    assert_eq!(
        conversion.trajectories[0].trajectory_id,
        "attempt-disable-validation"
    );
    assert_eq!(
        conversion.trajectories[1].trajectory_id,
        "attempt-empty-input-guard"
    );
    for trajectory in &conversion.trajectories {
        assert_eq!(trajectory.format, TRAJECTORY_FORMAT);
        assert_eq!(trajectory.version, FORMAT_VERSION);
        trajectory.validate().expect("valid native trajectory");
    }

    let output = native_trajectories_jsonl(&conversion.trajectories).expect("native JSONL");
    assert_eq!(output.lines().count(), 2);
    assert!(output.ends_with('\n'));
    for line in output.lines() {
        Trajectory::from_json(line).expect("native line reloads");
    }
    assert_eq!(
        output,
        native_trajectories_jsonl(
            &convert_generic_jsonl(input)
                .expect("second conversion")
                .trajectories
        )
        .expect("second native JSONL")
    );
}

#[test]
fn every_input_record_permutation_has_identical_output_and_report() {
    let records = (0..4).map(record).collect::<Vec<_>>();
    let mut expected = None;
    let mut permutations = 0;

    for first in 0..4 {
        for second in 0..4 {
            for third in 0..4 {
                for fourth in 0..4 {
                    let order = [first, second, third, fourth];
                    let mut unique = order;
                    unique.sort_unstable();
                    if unique != [0, 1, 2, 3] {
                        continue;
                    }
                    let input = jsonl(
                        &order
                            .into_iter()
                            .map(|index| records[index].clone())
                            .collect::<Vec<_>>(),
                    );
                    let conversion = convert_generic_jsonl(&input).expect("valid conversion");
                    let actual = (
                        native_trajectories_jsonl(&conversion.trajectories).expect("native JSONL"),
                        serde_json::to_string(&conversion.report).expect("report JSON"),
                    );
                    if let Some(reference) = &expected {
                        assert_eq!(&actual, reference);
                    } else {
                        expected = Some(actual);
                    }
                    permutations += 1;
                }
            }
        }
    }
    assert_eq!(permutations, 24);
}

#[test]
fn malformed_records_have_explicit_sorted_line_losses_and_valid_records_survive() {
    let mut unknown = record(8);
    unknown["metadata"] = json!({"discarded": true});
    let mut blank_id = record(9);
    blank_id["trajectory_id"] = json!(" \t");
    let mut blank_step = record(10);
    blank_step["steps"][0]["content"] = json!("");
    let mut bad_kind = record(11);
    bad_kind["steps"][0]["kind"] = json!("thought");
    let lines = [
        record(0).to_string(),
        "{not JSON}".to_owned(),
        unknown.to_string(),
        blank_id.to_string(),
        blank_step.to_string(),
        bad_kind.to_string(),
        record(1).to_string(),
    ];
    let input = lines.join("\n") + "\n";

    let first = convert_generic_jsonl(input.as_bytes()).expect("partial conversion");
    let second = convert_generic_jsonl(input.as_bytes()).expect("repeat conversion");

    assert_eq!(first, second);
    assert_eq!(first.report.records, 7);
    assert_eq!(first.report.converted, 2);
    assert_eq!(
        first
            .report
            .issues
            .iter()
            .map(|issue| issue.line)
            .collect::<Vec<_>>(),
        [2, 3, 4, 5, 6]
    );
    assert!(
        first.report.issues[0]
            .message
            .contains("invalid JSON syntax")
    );
    assert!(first.report.issues[0].message.contains("column"));
    assert!(
        first.report.issues[1]
            .message
            .contains("record data does not match generic schema")
    );
    assert!(first.report.issues[2].message.contains("trajectory_id"));
    assert!(first.report.issues[3].message.contains("step 0"));
    assert!(
        first.report.issues[4]
            .message
            .contains("record data does not match generic schema")
    );
    assert_eq!(first.trajectories.len(), 2);
}

#[test]
fn rejected_record_data_never_reaches_the_conversion_report() {
    let sentinel = "sentinel-do-not-copy-7f3c91";
    let mut rejected = record(0);
    rejected["outcome"] = json!(sentinel);

    let conversion = convert_generic_jsonl(&jsonl(&[rejected])).expect("rejected record");
    let report = serde_json::to_string(&conversion.report).expect("report JSON");

    assert!(!report.contains(sentinel));
    assert_eq!(conversion.report.issues.len(), 1);
    assert!(
        conversion.report.issues[0]
            .message
            .starts_with("record data does not match generic schema at column ")
    );
}

#[test]
fn duplicate_native_identities_are_rejected_and_reported() {
    let input = jsonl(&[record(0), record(0), record(1)]);
    let conversion = convert_generic_jsonl(&input).expect("partial conversion");

    assert_eq!(conversion.report.records, 3);
    assert_eq!(conversion.report.converted, 2);
    assert_eq!(conversion.report.issues.len(), 1);
    assert_eq!(conversion.report.issues[0].line, 2);
    assert_eq!(
        conversion.report.issues[0].message,
        "duplicate task_id and trajectory_id"
    );
}

#[test]
fn conflicting_duplicate_identities_reject_every_record_under_permutation() {
    let mut conflicting = record(0);
    conflicting["steps"][0]["content"] = json!("different observation");
    let forward = convert_generic_jsonl(&jsonl(&[record(0), conflicting.clone(), record(1)]))
        .expect("forward conversion");
    let reversed = convert_generic_jsonl(&jsonl(&[conflicting, record(0), record(1)]))
        .expect("reversed conversion");

    assert_eq!(forward, reversed);
    assert_eq!(forward.report.converted, 1);
    assert_eq!(forward.trajectories.len(), 1);
    assert_eq!(forward.trajectories[0].trajectory_id, "attempt-1");
    assert_eq!(forward.report.issues.len(), 2);
    assert_eq!(
        forward
            .report
            .issues
            .iter()
            .map(|issue| issue.line)
            .collect::<Vec<_>>(),
        [1, 2]
    );
    assert!(
        forward
            .report
            .issues
            .iter()
            .all(|issue| issue.message == "conflicting duplicate task_id and trajectory_id")
    );
}

#[test]
fn untrusted_input_limits_are_enforced_without_unbounded_reads() {
    let oversize =
        convert_generic_jsonl(&vec![b' '; MAX_GENERIC_LOG_BYTES + 1]).expect_err("oversize input");
    assert!(matches!(oversize, ConversionError::InputTooLarge { .. }));
    assert_eq!(
        oversize.to_string(),
        format!("generic log input exceeds {MAX_GENERIC_LOG_BYTES} bytes")
    );
    assert!(matches!(
        convert_generic_jsonl(&[0xff]),
        Err(ConversionError::InvalidUtf8)
    ));
    assert!(matches!(
        convert_generic_jsonl("{}\n".repeat(MAX_GENERIC_LOG_RECORDS + 1).as_bytes()),
        Err(ConversionError::TooManyRecords { .. })
    ));

    let long_line = vec![b'x'; MAX_GENERIC_LOG_LINE_BYTES + 1];
    let conversion = convert_generic_jsonl(&long_line).expect("line-level loss");
    assert_eq!(conversion.report.converted, 0);
    assert!(conversion.report.issues[0].message.contains("maximum"));

    let mut too_many_steps = record(0);
    too_many_steps["steps"] = json!(vec![
        json!({"kind":"action","content":"step"});
        MAX_GENERIC_LOG_STEPS + 1
    ]);
    let conversion = convert_generic_jsonl(&jsonl(&[too_many_steps])).expect("step-level loss");
    assert!(conversion.report.issues[0].message.contains("steps"));

    for (field, maximum) in [
        ("trajectory_id", MAX_GENERIC_LOG_ID_BYTES),
        ("task_id", MAX_GENERIC_LOG_ID_BYTES),
    ] {
        let mut long_id = record(0);
        long_id[field] = json!("x".repeat(maximum + 1));
        let conversion = convert_generic_jsonl(&jsonl(&[long_id])).expect("ID-level loss");
        assert!(conversion.report.issues[0].message.contains(field));
    }

    let mut long_content = record(0);
    long_content["steps"][0]["content"] = json!("x".repeat(MAX_GENERIC_LOG_TEXT_BYTES + 1));
    let conversion = convert_generic_jsonl(&jsonl(&[long_content])).expect("content-level loss");
    assert!(conversion.report.issues[0].message.contains("content"));

    let mut long_evidence = record(0);
    long_evidence["outcome"]["evidence"] = json!("x".repeat(MAX_GENERIC_LOG_TEXT_BYTES + 1));
    let conversion = convert_generic_jsonl(&jsonl(&[long_evidence])).expect("evidence-level loss");
    assert!(conversion.report.issues[0].message.contains("evidence"));
}

#[test]
fn cli_conversion_is_deterministic_and_writes_native_trajectories() {
    let directory = output_dir("cli-success");
    let mut outputs = Vec::new();
    for run in 0..2 {
        let output = directory.join(format!("trajectories-{run}.jsonl"));
        let report = directory.join(format!("report-{run}.json"));
        let result = run_cli(&[
            "convert",
            "fixtures/logs/minimal.jsonl",
            "--output",
            output.to_str().expect("UTF-8 output"),
            "--report",
            report.to_str().expect("UTF-8 report"),
        ]);
        assert!(result.status.success(), "{result:?}");
        outputs.push(fs::read_to_string(&output).expect("native output"));
        let report_json: Value = serde_json::from_str(&fs::read_to_string(report).expect("report"))
            .expect("report JSON");
        assert_eq!(report_json["records"], 2);
        assert_eq!(report_json["converted"], 2);
        assert!(report_json["issues"].as_array().expect("issues").is_empty());
    }
    assert_eq!(outputs[0], outputs[1]);
    for line in outputs[0].lines() {
        Trajectory::from_json(line).expect("native output line");
    }
}

#[test]
fn cli_conversion_reports_losses_and_preserves_valid_output() {
    let directory = output_dir("cli-partial");
    let input = directory.join("input.jsonl");
    let output = directory.join("output.jsonl");
    let report = directory.join("report.json");
    fs::write(&input, format!("{}\n{{not JSON}}\n", record(0))).expect("mixed input");

    let first = run_cli(&[
        "convert",
        input.to_str().expect("UTF-8 input"),
        "--output",
        output.to_str().expect("UTF-8 output"),
        "--report",
        report.to_str().expect("UTF-8 report"),
    ]);

    assert_eq!(first.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&first.stderr).contains("rejected 1 record"));
    let native = fs::read_to_string(&output).expect("valid native output");
    assert_eq!(native.lines().count(), 1);
    Trajectory::from_json(&native).expect("valid native trajectory");
    let report_json: Value =
        serde_json::from_str(&fs::read_to_string(&report).expect("loss report"))
            .expect("report JSON");
    assert_eq!(report_json["records"], 2);
    assert_eq!(report_json["converted"], 1);
    assert_eq!(report_json["issues"][0]["line"], 2);
}

#[test]
fn cli_conversion_report_survives_output_publication_failure() {
    let directory = output_dir("cli-write-failure");
    let output = directory.join("blocked.jsonl");
    let report = directory.join("report.json");
    fs::create_dir(&output).expect("block output publication");

    let result = run_cli(&[
        "convert",
        "fixtures/logs/minimal.jsonl",
        "--output",
        output.to_str().expect("UTF-8 output"),
        "--report",
        report.to_str().expect("UTF-8 report"),
    ]);

    assert_eq!(result.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&result.stderr).contains("could not write"));
    let report_json: Value =
        serde_json::from_str(&fs::read_to_string(report).expect("surviving report"))
            .expect("report JSON");
    assert_eq!(report_json["converted"], 2);
}

#[test]
fn cli_conversion_rejects_input_output_and_report_collisions() {
    let directory = output_dir("cli-collisions");
    let input = directory.join("input.jsonl");
    fs::write(&input, jsonl(&[record(0)])).expect("input");
    let original = fs::read(&input).expect("original input");

    for (output, report) in [
        (input.clone(), directory.join("report.json")),
        (directory.join("output.jsonl"), input.clone()),
        (input.clone(), input.clone()),
    ] {
        let result = run_cli(&[
            "convert",
            input.to_str().expect("UTF-8 input"),
            "--output",
            output.to_str().expect("UTF-8 output"),
            "--report",
            report.to_str().expect("UTF-8 report"),
        ]);
        assert_eq!(result.status.code(), Some(1));
        assert!(String::from_utf8_lossy(&result.stderr).contains("distinct paths"));
        assert_eq!(fs::read(&input).expect("preserved input"), original);
    }
}
