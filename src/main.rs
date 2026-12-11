use std::{
    fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
    process::ExitCode,
    sync::atomic::{AtomicU64, Ordering},
};

use choicegraph::{
    BatchError, ConversionError, DatasetError, DecisionFork, ExportError, ForkSources, FormatError,
    MAX_GENERIC_LOG_BYTES, MineError, SourcedTrajectory, Trajectory, convert_generic_jsonl,
    decision_forks_jsonl, dedup_forks, inspect_dataset, mine_batch, mine_pair,
    native_trajectories_jsonl, preference_chat_jsonl, preference_pairs, preference_pairs_csv,
    preference_pairs_jsonl,
};
use clap::{Parser, Subcommand, ValueEnum};
use serde::{Serialize, de::DeserializeOwned};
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

#[derive(Debug, Clone, Copy, ValueEnum)]
enum ExportFormat {
    Pairs,
    Chat,
    Csv,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Mine decision forks from parallel attempts at the same task.
    Mine {
        #[arg(
            value_name = "LEFT_TRAJECTORY",
            required_unless_present_any = ["directory", "manifest"]
        )]
        left: Option<PathBuf>,
        #[arg(
            value_name = "RIGHT_TRAJECTORY",
            required_unless_present_any = ["directory", "manifest"]
        )]
        right: Option<PathBuf>,
        #[arg(
            long,
            value_name = "DIRECTORY",
            conflicts_with_all = ["left", "right", "manifest"]
        )]
        directory: Option<PathBuf>,
        #[arg(
            long,
            value_name = "MANIFEST",
            conflicts_with_all = ["left", "right", "directory"]
        )]
        manifest: Option<PathBuf>,
        #[arg(short, long, value_name = "PATH")]
        output: PathBuf,
        #[arg(
            long,
            value_name = "PATH",
            conflicts_with_all = ["left", "right"]
        )]
        report: Option<PathBuf>,
    },
    /// Export one decision fork or a sorted decision-fork dataset.
    Export {
        #[arg(value_name = "DECISION_FORK")]
        input: PathBuf,
        #[arg(long)]
        dataset: bool,
        #[arg(long, value_enum, default_value = "pairs")]
        format: ExportFormat,
        #[arg(short, long, value_name = "PATH")]
        output: PathBuf,
    },
    /// Convert bounded generic JSONL logs into native trajectory JSONL.
    Convert {
        #[arg(value_name = "GENERIC_JSONL")]
        input: PathBuf,
        #[arg(short, long, value_name = "PATH")]
        output: PathBuf,
        #[arg(long, value_name = "PATH")]
        report: Option<PathBuf>,
    },
    /// Inspect a decision-fork dataset and its preference export.
    Inspect {
        #[arg(value_name = "DECISION_FORKS_JSONL")]
        dataset: PathBuf,
        #[arg(value_name = "PREFERENCES_JSONL")]
        preferences: PathBuf,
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
    #[error(transparent)]
    Dataset(#[from] DatasetError),
    #[error(transparent)]
    Conversion(#[from] ConversionError),
    #[error("conversion rejected {count} record(s); see '{report}'")]
    ConversionValidation { count: usize, report: PathBuf },
    #[error("could not parse manifest '{path}': {source}")]
    Manifest {
        path: PathBuf,
        #[source]
        source: serde_json::Error,
    },
    #[error("batch validation found {count} error(s); see '{report}'")]
    BatchValidation { count: usize, report: PathBuf },
    #[error("{0}")]
    InvalidPath(String),
    #[error("could not parse '{path}' at JSONL line {line}: {source}")]
    Jsonl {
        path: PathBuf,
        line: usize,
        #[source]
        source: serde_json::Error,
    },
    #[error("inspection found {count} quality issue(s); see '{report}'")]
    Inspection { count: usize, report: PathBuf },
    #[error("could not serialize JSON output: {0}")]
    Serialize(#[from] serde_json::Error),
}

fn read_text(path: &Path) -> Result<String, CliError> {
    fs::read_to_string(path).map_err(|source| CliError::Read {
        path: path.to_owned(),
        source,
    })
}

fn read_bounded(path: &Path, maximum: usize) -> Result<Vec<u8>, CliError> {
    let mut bytes = Vec::new();
    fs::File::open(path)
        .and_then(|file| {
            file.take(maximum as u64 + 1)
                .read_to_end(&mut bytes)
                .map(|_| ())
        })
        .map_err(|source| CliError::Read {
            path: path.to_owned(),
            source,
        })?;
    Ok(bytes)
}

fn comparable_path(path: &Path) -> PathBuf {
    let absolute = if path.is_absolute() {
        path.to_owned()
    } else {
        std::env::current_dir()
            .unwrap_or_else(|_| PathBuf::from("."))
            .join(path)
    };
    fs::canonicalize(&absolute).unwrap_or(absolute)
}

fn read_jsonl<T: DeserializeOwned>(path: &Path) -> Result<Vec<T>, CliError> {
    let text = read_text(path)?;
    text.lines()
        .enumerate()
        .filter(|(_, line)| !line.trim().is_empty())
        .map(|(index, line)| {
            serde_json::from_str(line).map_err(|source| CliError::Jsonl {
                path: path.to_owned(),
                line: index + 1,
                source,
            })
        })
        .collect()
}

static NEXT_TEMP_ID: AtomicU64 = AtomicU64::new(0);

fn write_text(path: &Path, contents: String) -> Result<(), CliError> {
    let parent = output_parent(path)?;
    let name = path
        .file_name()
        .ok_or_else(|| CliError::InvalidPath(format!("'{}' is not a file path", path.display())))?
        .to_string_lossy();
    let temp_id = NEXT_TEMP_ID.fetch_add(1, Ordering::Relaxed);
    let temp_path = parent.join(format!(".{name}.{}.{}.tmp", std::process::id(), temp_id));
    write_text_with_temp(path, contents, &temp_path)
}

fn output_parent(path: &Path) -> Result<&Path, CliError> {
    if path.file_name().is_none() {
        return Err(CliError::InvalidPath(format!(
            "'{}' is not a file path",
            path.display()
        )));
    }
    Ok(path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new(".")))
}

fn write_text_with_temp(path: &Path, contents: String, temp_path: &Path) -> Result<(), CliError> {
    let parent = output_parent(path)?;
    let temp_parent = output_parent(temp_path)?;
    if comparable_path(parent) != comparable_path(temp_parent)
        || comparable_path(path) == comparable_path(temp_path)
    {
        return Err(CliError::InvalidPath(
            "temporary output must be a distinct file in the destination directory".to_owned(),
        ));
    }
    let permissions = match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.file_type().is_symlink() => {
            return Err(CliError::InvalidPath(format!(
                "refusing to replace symlink output '{}'",
                path.display()
            )));
        }
        Ok(metadata) => Some(metadata.permissions()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => None,
        Err(source) => {
            return Err(CliError::Write {
                path: path.to_owned(),
                source,
            });
        }
    };
    let result = (|| -> io::Result<()> {
        let mut temp = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(temp_path)?;
        if let Some(permissions) = permissions {
            fs::set_permissions(temp_path, permissions)?;
        }
        temp.write_all(contents.as_bytes())?;
        temp.sync_all()?;
        drop(temp);
        fs::rename(temp_path, path)?;
        sync_directory(parent)
    })();
    if result.is_err() {
        let _ = fs::remove_file(temp_path);
    }
    result.map_err(|source| CliError::Write {
        path: path.to_owned(),
        source,
    })
}

#[cfg(unix)]
fn sync_directory(path: &Path) -> io::Result<()> {
    fs::File::open(path)?.sync_all()
}

#[cfg(not(unix))]
fn sync_directory(_path: &Path) -> io::Result<()> {
    Ok(())
}

#[derive(Serialize)]
struct FileValidation {
    path: String,
    valid: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
}

#[derive(Serialize)]
struct ValidationReport<'a> {
    format: &'static str,
    version: u32,
    files: Vec<FileValidation>,
    forks: &'a [ForkSources],
    errors: &'a [BatchError],
    skipped: &'a [BatchError],
}

fn run_batch_mine(
    directory: Option<PathBuf>,
    manifest: Option<PathBuf>,
    output: PathBuf,
    report: Option<PathBuf>,
) -> Result<String, CliError> {
    let report_explicit = report.is_some();
    let report_path = report.unwrap_or_else(|| output.with_extension("report.json"));
    let output_key = comparable_path(&output);
    let report_key = comparable_path(&report_path);
    if output_key == report_key {
        return Err(CliError::InvalidPath(
            "--report must differ from --output".to_owned(),
        ));
    }
    let mut inputs = if let Some(directory) = directory {
        let entries = fs::read_dir(&directory).map_err(|source| CliError::Read {
            path: directory.clone(),
            source,
        })?;
        let mut inputs = Vec::new();
        for entry in entries {
            let entry = entry.map_err(|source| CliError::Read {
                path: directory.clone(),
                source,
            })?;
            let path = entry.path();
            if path.is_file()
                && path
                    .extension()
                    .is_some_and(|extension| extension == "json")
            {
                let source = entry.file_name().to_string_lossy().into_owned();
                inputs.push((path, source));
            }
        }
        inputs
    } else if let Some(manifest) = manifest {
        let entries: Vec<String> =
            serde_json::from_str(&read_text(&manifest)?).map_err(|source| CliError::Manifest {
                path: manifest.clone(),
                source,
            })?;
        let base = manifest.parent().unwrap_or_else(|| Path::new("."));
        entries
            .into_iter()
            .map(|source| (base.join(&source), source))
            .collect()
    } else {
        Vec::new()
    };
    if let Some((path, _)) = inputs
        .iter()
        .find(|(path, _)| report_explicit && comparable_path(path) == report_key)
    {
        return Err(CliError::InvalidPath(format!(
            "--report must not overwrite input '{}'",
            path.display()
        )));
    }
    inputs.retain(|(path, _)| {
        let path = comparable_path(path);
        path != output_key && path != report_key
    });
    inputs.sort_by(|left, right| left.1.cmp(&right.1));

    let mut trajectories = Vec::new();
    let mut files = Vec::new();
    for (path, source) in inputs {
        let result = fs::read_to_string(&path)
            .map_err(|error| format!("could not read '{}': {error}", path.display()))
            .and_then(|json| {
                Trajectory::from_json(&json).map_err(|error| format!("{}: {error}", path.display()))
            });
        match result {
            Ok(trajectory) => {
                trajectories.push(SourcedTrajectory {
                    source: source.clone(),
                    trajectory,
                });
                files.push(FileValidation {
                    path: source,
                    valid: true,
                    error: None,
                });
            }
            Err(error) => files.push(FileValidation {
                path: source,
                valid: false,
                error: Some(error),
            }),
        }
    }

    let mut batch = mine_batch(&trajectories);
    if files.is_empty() {
        batch.errors.push(BatchError {
            task_id: String::new(),
            sources: Vec::new(),
            message: "no trajectory JSON files were supplied".to_owned(),
        });
    }
    let file_errors = files.iter().filter(|file| !file.valid).count();
    let error_count = file_errors + batch.errors.len();
    let report_json = {
        let validation = ValidationReport {
            format: "choicegraph.validation-report",
            version: 1,
            files,
            forks: &batch.sources,
            errors: &batch.errors,
            skipped: &batch.skipped,
        };
        let mut json = serde_json::to_string_pretty(&validation)?;
        json.push('\n');
        json
    };
    write_text(&report_path, report_json)?;
    let jsonl = decision_forks_jsonl(&batch.forks)?;
    write_text(&output, jsonl)?;
    if error_count > 0 {
        return Err(CliError::BatchValidation {
            count: error_count,
            report: report_path,
        });
    }
    Ok(format!(
        "wrote {} decision fork(s) to {} and validation report to {}",
        batch.forks.len(),
        output.display(),
        report_path.display()
    ))
}

fn run_convert(
    input: PathBuf,
    output: PathBuf,
    report: Option<PathBuf>,
) -> Result<String, CliError> {
    let report_path = report.unwrap_or_else(|| output.with_extension("conversion-report.json"));
    let input_key = comparable_path(&input);
    let output_key = comparable_path(&output);
    let report_key = comparable_path(&report_path);
    if output_key == report_key || input_key == output_key || input_key == report_key {
        return Err(CliError::InvalidPath(
            "convert input, output, and report must be distinct paths".to_owned(),
        ));
    }
    let bytes = read_bounded(&input, MAX_GENERIC_LOG_BYTES)?;
    let conversion = convert_generic_jsonl(&bytes)?;
    let issue_count = conversion.report.issues.len();
    let converted = conversion.report.converted;
    let records = conversion.report.records;
    let mut report_json = serde_json::to_string_pretty(&conversion.report)?;
    report_json.push('\n');
    write_text(&report_path, report_json)?;
    let jsonl = native_trajectories_jsonl(&conversion.trajectories)?;
    write_text(&output, jsonl)?;
    if issue_count > 0 {
        return Err(CliError::ConversionValidation {
            count: issue_count,
            report: report_path,
        });
    }
    Ok(format!(
        "converted {converted} of {records} record(s) to {} and wrote loss report to {}",
        output.display(),
        report_path.display()
    ))
}

fn run(cli: Cli) -> Result<String, CliError> {
    match cli.command {
        Command::Mine {
            left: Some(left),
            right: Some(right),
            output,
            ..
        } => {
            let left = Trajectory::from_json(&read_text(&left)?)?;
            let right = Trajectory::from_json(&read_text(&right)?)?;
            let fork = mine_pair(&left, &right)?;
            let mut json = serde_json::to_string_pretty(&fork)?;
            json.push('\n');
            write_text(&output, json)?;
            Ok(format!("wrote decision fork to {}", output.display()))
        }
        Command::Mine {
            directory,
            manifest,
            output,
            report,
            ..
        } => run_batch_mine(directory, manifest, output, report),
        Command::Export {
            input,
            dataset,
            format,
            output,
        } => {
            let forks = if dataset {
                dedup_forks(&read_jsonl::<DecisionFork>(&input)?)?
            } else {
                vec![DecisionFork::from_json(&read_text(&input)?)?]
            };
            let mut pairs = Vec::new();
            for fork in &forks {
                pairs.extend(preference_pairs(fork)?);
            }
            let pair_count = pairs.len();
            let contents = match format {
                ExportFormat::Pairs => preference_pairs_jsonl(&pairs)?,
                ExportFormat::Chat => preference_chat_jsonl(&pairs)?,
                ExportFormat::Csv => preference_pairs_csv(&pairs),
            };
            write_text(&output, contents)?;
            Ok(format!(
                "wrote {pair_count} preference pair(s) to {}",
                output.display()
            ))
        }
        Command::Convert {
            input,
            output,
            report,
        } => run_convert(input, output, report),
        Command::Inspect {
            dataset,
            preferences,
            output,
        } => {
            let forks: Vec<DecisionFork> = read_jsonl(&dataset)?;
            let preferences_json: Vec<serde_json::Value> = read_jsonl(&preferences)?;
            let report = inspect_dataset(&forks, &preferences_json);
            let issue_count = report.invalid_forks + report.label_leakage.len();
            let mut json = serde_json::to_string_pretty(&report)?;
            json.push('\n');
            write_text(&output, json)?;
            if issue_count > 0 {
                return Err(CliError::Inspection {
                    count: issue_count,
                    report: output,
                });
            }
            Ok(format!("wrote inspection report to {}", output.display()))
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

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;

            fs::set_permissions(&output, fs::Permissions::from_mode(0o640))
                .expect("set existing permissions");
            write_text_with_temp(&output, "newer contents\n".to_owned(), &temp)
                .expect("replace with preserved permissions");
            assert_eq!(
                fs::metadata(&output)
                    .expect("output metadata")
                    .permissions()
                    .mode()
                    & 0o777,
                0o640
            );
        }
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

    #[test]
    fn jsonl_reader_skips_blank_lines() {
        let directory = test_dir("blank-jsonl");
        let input = directory.join("input.jsonl");
        fs::write(&input, "\n{}\n  \t\n{\"ok\":true}\n").expect("JSONL with blanks");

        let values: Vec<serde_json::Value> = read_jsonl(&input).expect("read JSONL");

        assert_eq!(values.len(), 2);
        assert_eq!(values[1]["ok"], true);
    }

    #[test]
    fn temporary_output_cannot_escape_the_destination_directory() {
        let directory = test_dir("temp-parent");
        let output = directory.join("dataset.jsonl");
        let outside = directory.join("outside");
        fs::create_dir(&outside).expect("outside directory");
        let temp = outside.join("dataset.tmp");

        write_text_with_temp(&output, "contents\n".to_owned(), &temp)
            .expect_err("different temporary parent");

        assert!(!output.exists());
        assert!(!temp.exists());
    }

    #[cfg(unix)]
    #[test]
    fn output_symlinks_are_rejected_without_touching_their_targets() {
        use std::os::unix::fs::symlink;

        let directory = test_dir("output-symlink");
        let target = directory.join("target.jsonl");
        let output = directory.join("dataset.jsonl");
        let temp = directory.join("dataset.tmp");
        fs::write(&target, "original\n").expect("symlink target");
        symlink(&target, &output).expect("output symlink");

        write_text_with_temp(&output, "replacement\n".to_owned(), &temp)
            .expect_err("symlink output");

        assert_eq!(
            fs::read_to_string(&target).expect("preserved target"),
            "original\n"
        );
        assert!(
            fs::symlink_metadata(&output)
                .expect("output metadata")
                .file_type()
                .is_symlink()
        );
        assert!(!temp.exists());
    }
}
