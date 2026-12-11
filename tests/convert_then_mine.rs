use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};

use serde_json::Value;

fn project_root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
}

fn output_dir(test_name: &str) -> PathBuf {
    let directory = project_root()
        .join("target/convert-then-mine-tests")
        .join(format!("{test_name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&directory);
    fs::create_dir_all(&directory).expect("create test directory");
    directory
}

fn run_cli(arguments: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_choicegraph"))
        .current_dir(project_root())
        .args(arguments)
        .output()
        .expect("run choicegraph")
}

fn text(path: &Path) -> String {
    path.to_str().expect("UTF-8 path").to_owned()
}

fn convert_fixture(directory: &Path) -> PathBuf {
    let native = directory.join("native.jsonl");
    let output = run_cli(&[
        "convert",
        "fixtures/logs/minimal.jsonl",
        "--output",
        &text(&native),
    ]);
    assert!(output.status.success(), "{output:?}");
    native
}

#[test]
fn convert_output_is_mined_directly_from_a_jsonl_file() {
    let directory = output_dir("jsonl");
    let native = convert_fixture(&directory);
    let forks = directory.join("forks.jsonl");

    let output = run_cli(&["mine", "--jsonl", &text(&native), "--output", &text(&forks)]);
    assert!(output.status.success(), "{output:?}");

    let lines = fs::read_to_string(&forks).expect("read forks");
    let forks_json: Vec<Value> = lines
        .lines()
        .map(|line| serde_json::from_str(line).expect("fork JSON"))
        .collect();
    assert_eq!(forks_json.len(), 1);
    assert_eq!(forks_json[0]["fork_id"], "fixture-empty-input@3");
    assert_eq!(forks_json[0]["task_id"], "fixture-empty-input");

    let report: Value = serde_json::from_str(
        &fs::read_to_string(directory.join("forks.report.json")).expect("read report"),
    )
    .expect("report JSON");
    let paths: Vec<&str> = report["files"]
        .as_array()
        .expect("files")
        .iter()
        .map(|file| file["path"].as_str().expect("path"))
        .collect();
    assert_eq!(paths, ["native.jsonl:1", "native.jsonl:2"]);
}

#[test]
fn jsonl_inputs_without_the_jsonl_extension_are_still_parsed_per_line() {
    let directory = output_dir("extension");
    let native = convert_fixture(&directory);
    let renamed = directory.join("native.ndjson");
    fs::copy(&native, &renamed).expect("copy converted output");

    let forks = directory.join("forks.jsonl");
    let output = run_cli(&[
        "mine",
        "--jsonl",
        &text(&renamed),
        "--output",
        &text(&forks),
    ]);
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        fs::read_to_string(&forks).expect("forks").lines().count(),
        1
    );
}

#[test]
fn mine_refuses_to_overwrite_its_jsonl_input() {
    let directory = output_dir("collision");
    let native = convert_fixture(&directory);
    let before = fs::read(&native).expect("read converted output");

    let output = run_cli(&[
        "mine",
        "--jsonl",
        &text(&native),
        "--output",
        &text(&native),
    ]);
    assert!(!output.status.success());
    assert_eq!(fs::read(&native).expect("input survives"), before);

    let report = directory.join("report.json");
    let output = run_cli(&[
        "mine",
        "--jsonl",
        &text(&native),
        "--output",
        &text(&directory.join("forks.jsonl")),
        "--report",
        &text(&native),
    ]);
    assert!(!output.status.success());
    assert_eq!(fs::read(&native).expect("input survives"), before);
    assert!(!directory.join("forks.jsonl").exists());
    assert!(!directory.join("forks.report.json").exists());
    let _ = report;
}

#[test]
fn directory_mode_still_ignores_jsonl_files() {
    let directory = output_dir("directory");
    let native = convert_fixture(&directory);
    let input = directory.join("input");
    fs::create_dir_all(&input).expect("create input directory");
    fs::copy(&native, input.join("native.jsonl")).expect("copy converted output");

    let forks = directory.join("forks.jsonl");
    let output = run_cli(&[
        "mine",
        "--directory",
        &text(&input),
        "--output",
        &text(&forks),
    ]);
    assert!(!output.status.success());
    let report = fs::read_to_string(directory.join("forks.report.json")).expect("read report");
    assert!(report.contains("no trajectory JSON or JSONL files were supplied"));
}

#[test]
fn invalid_jsonl_lines_are_reported_per_line_and_fail_the_run() {
    let directory = output_dir("invalid");
    let native = convert_fixture(&directory);
    let mut contents = fs::read_to_string(&native).expect("read converted output");
    contents.push_str("{\"format\":\"choicegraph.trajectory\"}\n");
    let broken = directory.join("broken.jsonl");
    fs::write(&broken, contents).expect("write broken JSONL");

    let forks = directory.join("forks.jsonl");
    let output = run_cli(&["mine", "--jsonl", &text(&broken), "--output", &text(&forks)]);
    assert!(!output.status.success());

    let report: Value = serde_json::from_str(
        &fs::read_to_string(directory.join("forks.report.json")).expect("read report"),
    )
    .expect("report JSON");
    let files = report["files"].as_array().expect("files");
    assert_eq!(files.len(), 3);
    assert_eq!(files[2]["path"], "broken.jsonl:3");
    assert_eq!(files[2]["valid"], false);
}

#[test]
fn an_empty_jsonl_file_is_an_error() {
    let directory = output_dir("empty");
    let empty = directory.join("empty.jsonl");
    fs::write(&empty, "\n\n").expect("write empty JSONL");
    let forks = directory.join("forks.jsonl");
    let output = run_cli(&["mine", "--jsonl", &text(&empty), "--output", &text(&forks)]);
    assert!(!output.status.success());
    let report = fs::read_to_string(directory.join("forks.report.json")).expect("read report");
    assert!(report.contains("no trajectory records in JSONL file"));
}
