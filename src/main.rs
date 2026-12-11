use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    process::ExitCode,
    sync::atomic::{AtomicU64, Ordering},
};

use choicegraph::{
    DecisionFork, ExportError, FormatError, MineError, Trajectory, mine_pair, preference_pair,
    preference_pair_jsonl,
};
use clap::{Parser, Subcommand};
use thiserror::Error;

#[derive(Debug, Parser)]
#[command(
    version,
    about = "Mine verified decision forks from parallel agent trajectories"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Mine one decision fork from two attempts at the same task.
    Mine {
        #[arg(value_name = "LEFT_TRAJECTORY")]
        left: PathBuf,
        #[arg(value_name = "RIGHT_TRAJECTORY")]
        right: PathBuf,
        #[arg(short, long, value_name = "PATH")]
        output: PathBuf,
    },
    /// Export one decision fork as a preference-pair JSONL record.
    Export {
        #[arg(value_name = "DECISION_FORK")]
        input: PathBuf,
        #[arg(short, long, value_name = "PATH")]
        output: PathBuf,
    },
}

#[derive(Debug, Error)]
enum CliError {
    #[error("could not read '{path}': {source}")]
    Read {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("could not write '{path}': {source}")]
    Write {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error(transparent)]
    Format(#[from] FormatError),
    #[error(transparent)]
    Mine(#[from] MineError),
    #[error(transparent)]
    Export(#[from] ExportError),
    #[error("could not serialize JSON output: {0}")]
    Serialize(#[from] serde_json::Error),
}

fn read_text(path: &Path) -> Result<String, CliError> {
    fs::read_to_string(path).map_err(|source| CliError::Read {
        path: path.to_owned(),
        source,
    })
}

static NEXT_TEMP_ID: AtomicU64 = AtomicU64::new(0);

fn write_text(path: &Path, contents: String) -> Result<(), CliError> {
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let temp_id = NEXT_TEMP_ID.fetch_add(1, Ordering::Relaxed);
    let temp_path = parent.join(format!(".{name}.{}.{}.tmp", std::process::id(), temp_id));
    write_text_with_temp(path, contents, &temp_path)
}

fn write_text_with_temp(path: &Path, contents: String, temp_path: &Path) -> Result<(), CliError> {
    let result = (|| -> io::Result<()> {
        let mut temp = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(temp_path)?;
        temp.write_all(contents.as_bytes())?;
        temp.sync_all()?;
        drop(temp);
        fs::rename(temp_path, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(temp_path);
    }
    result.map_err(|source| CliError::Write {
        path: path.to_owned(),
        source,
    })
}

fn run(cli: Cli) -> Result<String, CliError> {
    match cli.command {
        Command::Mine {
            left,
            right,
            output,
        } => {
            let left = Trajectory::from_json(&read_text(&left)?)?;
            let right = Trajectory::from_json(&read_text(&right)?)?;
            let fork = mine_pair(&left, &right)?;
            let mut json = serde_json::to_string_pretty(&fork)?;
            json.push('\n');
            write_text(&output, json)?;
            Ok(format!("wrote decision fork to {}", output.display()))
        }
        Command::Export { input, output } => {
            let fork = DecisionFork::from_json(&read_text(&input)?)?;
            let pair = preference_pair(&fork)?;
            let jsonl = preference_pair_jsonl(&pair)?;
            write_text(&output, jsonl)?;
            Ok(format!("wrote preference pair to {}", output.display()))
        }
    }
}

fn main() -> ExitCode {
    match run(Cli::parse()) {
        Ok(message) => {
            println!("{message}");
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("error: {error}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_dir(name: &str) -> PathBuf {
        let directory = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("target/atomic-write-tests")
            .join(format!("{name}-{}", std::process::id()));
        fs::create_dir_all(&directory).expect("create test directory");
        directory
    }

    #[test]
    fn atomic_write_replaces_an_existing_file() {
        let directory = test_dir("replace");
        let output = directory.join("dataset.jsonl");
        let temp = directory.join("dataset.tmp");
        fs::write(&output, "old contents").expect("existing dataset");

        write_text_with_temp(&output, "new contents\n".to_owned(), &temp)
            .expect("atomic replacement");

        assert_eq!(
            fs::read_to_string(&output).expect("published dataset"),
            "new contents\n"
        );
        assert!(!temp.exists());
    }

    #[test]
    fn failed_temporary_write_preserves_an_existing_file() {
        let directory = test_dir("failure");
        let output = directory.join("dataset.jsonl");
        let temp = directory.join("blocked.tmp");
        fs::write(&output, "original\n").expect("existing dataset");
        fs::create_dir(&temp).expect("block temporary file creation");

        write_text_with_temp(&output, "replacement\n".to_owned(), &temp)
            .expect_err("temporary path is a directory");

        assert_eq!(
            fs::read_to_string(&output).expect("preserved dataset"),
            "original\n"
        );
    }
}
