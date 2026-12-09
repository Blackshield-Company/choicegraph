use std::{
    fs, io,
    path::{Path, PathBuf},
    process::ExitCode,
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

fn write_text(path: &Path, contents: String) -> Result<(), CliError> {
    fs::write(path, contents).map_err(|source| CliError::Write {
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
