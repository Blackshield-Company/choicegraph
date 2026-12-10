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
