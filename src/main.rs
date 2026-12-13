use std::{
    fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
    process::ExitCode,
    sync::atomic::{AtomicU64, Ordering},
};

use choicegraph::{
    BatchError, ConversionError, DatasetError, DecisionFork, ExportError, ForkSources, FormatError,
    MAX_GENERIC_LOG_BYTES, MineError, PreferencePair, SourcedTrajectory, Trajectory,
    content_free_format_error, content_free_json_error, content_free_mine_error,
    convert_chat_jsonl, convert_generic_jsonl, decision_forks_jsonl, dedup_forks, inspect_dataset,
    mine_batch, mine_pair, native_trajectories_jsonl, preference_chat_jsonl, preference_pair_jsonl,
    preference_pairs, preference_pairs_csv,
};
use clap::{Parser, Subcommand, ValueEnum};
use serde::{Serialize, de::DeserializeOwned};
use thiserror::Error;

const MAX_EXPORT_INPUT_BYTES: usize = MAX_GENERIC_LOG_BYTES;
const MAX_EXPORT_OUTPUT_BYTES: usize = 64 * 1024 * 1024;
const PREFERENCE_CSV_HEADER: &str = "task_id,fork_id,chosen,rejected\n";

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

#[derive(Debug, Clone, Copy, ValueEnum)]
enum ConvertInputFormat {
    Generic,
    Chat,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum ValidateKind {
    Trajectories,
    Forks,
    Pairs,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Mine decision forks from parallel attempts at the same task.
    Mine {
        #[arg(
            value_name = "LEFT_TRAJECTORY",
            required_unless_present_any = ["directory", "manifest", "jsonl"]
        )]
        left: Option<PathBuf>,
        #[arg(
            value_name = "RIGHT_TRAJECTORY",
            required_unless_present_any = ["directory", "manifest", "jsonl"]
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
        /// Mine every trajectory in a native trajectory JSONL file, such as the output of convert.
        #[arg(
            long,
            value_name = "JSONL",
            conflicts_with_all = ["left", "right", "directory", "manifest"]
        )]
        jsonl: Option<PathBuf>,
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
        #[arg(value_name = "INPUT_JSONL")]
        input: PathBuf,
        #[arg(long, value_enum, default_value = "generic")]
        input_format: ConvertInputFormat,
        #[arg(short, long, value_name = "PATH")]
        output: PathBuf,
        #[arg(long, value_name = "PATH")]
        report: Option<PathBuf>,
    },
    /// Validate native trajectories, decision forks, or preference pairs without mining.
    Validate {
        input: PathBuf,
        #[arg(long, value_enum)]
        kind: ValidateKind,
        /// Treat input as one record per line instead of one JSON document.
        #[arg(long)]
        jsonl: bool,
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
    #[error("'{path}' exceeds {maximum} bytes")]
    InputTooLarge { path: PathBuf, maximum: usize },
    #[error("export output exceeds {maximum} bytes")]
    OutputTooLarge { maximum: usize },
    #[error("{0}")]
    ContentFreeValidation(String),
    #[error("validation found {count} error(s)")]
    ValidationFailed { count: usize },
}

fn read_text(path: &Path) -> Result<String, CliError> {
    read_bounded_text(path, MAX_GENERIC_LOG_BYTES)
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
    if bytes.len() > maximum {
        return Err(CliError::InputTooLarge {
            path: path.to_owned(),
            maximum,
        });
    }
    Ok(bytes)
}

fn read_bounded_text(path: &Path, maximum: usize) -> Result<String, CliError> {
    String::from_utf8(read_bounded(path, maximum)?)
        .map(|text| text.strip_prefix('\u{feff}').unwrap_or(&text).to_owned())
        .map_err(|error| CliError::Read {
            path: path.to_owned(),
            source: io::Error::new(io::ErrorKind::InvalidData, error),
        })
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

fn paths_collide(left: &Path, right: &Path) -> bool {
    if comparable_path(left) == comparable_path(right) {
        return true;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if let (Ok(left), Ok(right)) = (fs::metadata(left), fs::metadata(right)) {
            return left.dev() == right.dev() && left.ino() == right.ino();
        }
    }
    false
}

fn ensure_distinct_paths(paths: &[&Path], message: &str) -> Result<(), CliError> {
    for (index, left) in paths.iter().enumerate() {
        if paths[index + 1..]
            .iter()
            .any(|right| paths_collide(left, right))
        {
            return Err(CliError::InvalidPath(message.to_owned()));
        }
    }
    Ok(())
}

fn parse_jsonl<T: DeserializeOwned>(path: &Path, text: &str) -> Result<Vec<T>, CliError> {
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

fn read_bounded_jsonl<T: DeserializeOwned>(
    path: &Path,
    maximum: usize,
) -> Result<Vec<T>, CliError> {
    parse_jsonl(path, &read_bounded_text(path, maximum)?)
}

fn append_export(contents: &mut String, rendered: &str, maximum: usize) -> Result<(), CliError> {
    if contents.len().saturating_add(rendered.len()) > maximum {
        return Err(CliError::OutputTooLarge { maximum });
    }
    contents.push_str(rendered);
    Ok(())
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
    jsonl: Option<PathBuf>,
    output: PathBuf,
    report: Option<PathBuf>,
) -> Result<String, CliError> {
    let report_explicit = report.is_some();
    let report_path = report.unwrap_or_else(|| output.with_extension("report.json"));
    let output_key = comparable_path(&output);
    let report_key = comparable_path(&report_path);
    if paths_collide(&output, &report_path) {
        return Err(CliError::InvalidPath(
            "--report must differ from --output".to_owned(),
        ));
    }
    let mut inputs = if let Some(directory) = directory {
        let entries = fs::read_dir(&directory).map_err(|source| CliError::Read {
            path: directory.clone(),
            source,
        })?;
        let mut inputs: Vec<(PathBuf, String, bool)> = Vec::new();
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
                inputs.push((path, source, false));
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
            .map(|source| (base.join(&source), source, false))
            .collect()
    } else if let Some(jsonl) = jsonl {
        let source = jsonl
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| jsonl.display().to_string());
        vec![(jsonl, source, true)]
    } else {
        Vec::new()
    };
    if let Some((path, _, _)) = inputs
        .iter()
        .find(|(path, _, _)| report_explicit && paths_collide(path, &report_path))
    {
        return Err(CliError::InvalidPath(format!(
            "--report must not overwrite input '{}'",
            path.display()
        )));
    }
    if let Some((path, _, _)) = inputs.iter().find(|(path, _, is_jsonl)| {
        *is_jsonl && (paths_collide(path, &output) || paths_collide(path, &report_path))
    }) {
        return Err(CliError::InvalidPath(format!(
            "--output and --report must differ from the --jsonl input '{}'",
            path.display()
        )));
    }
    if inputs.iter().any(|(path, _, _)| {
        (comparable_path(path) != output_key && paths_collide(path, &output))
            || (comparable_path(path) != report_key && paths_collide(path, &report_path))
    }) {
        return Err(CliError::InvalidPath(
            "input, output, and report paths must not identify the same file".to_owned(),
        ));
    }
    inputs.retain(|(path, _, _)| {
        let path = comparable_path(path);
        path != output_key && path != report_key
    });
    inputs.sort_by(|left, right| left.1.cmp(&right.1));

    let mut trajectories = Vec::new();
    let mut files = Vec::new();
    for (path, source, is_jsonl) in inputs {
        if is_jsonl {
            let text = match read_bounded_text(&path, MAX_GENERIC_LOG_BYTES) {
                Ok(text) => text,
                Err(error) => {
                    files.push(FileValidation {
                        path: source,
                        valid: false,
                        error: Some(error.to_string()),
                    });
                    continue;
                }
            };
            let mut lines = 0;
            for (index, line) in text.lines().enumerate() {
                if line.trim().is_empty() {
                    continue;
                }
                lines += 1;
                let line_source = format!("{source}:{}", index + 1);
                match Trajectory::from_json(line) {
                    Ok(trajectory) => {
                        trajectories.push(SourcedTrajectory {
                            source: line_source.clone(),
                            trajectory,
                        });
                        files.push(FileValidation {
                            path: line_source,
                            valid: true,
                            error: None,
                        });
                    }
                    Err(error) => files.push(FileValidation {
                        path: line_source,
                        valid: false,
                        error: Some(content_free_format_error(&error)),
                    }),
                }
            }
            if lines == 0 {
                files.push(FileValidation {
                    path: source,
                    valid: false,
                    error: Some("no trajectory records in JSONL file".to_owned()),
                });
            }
            continue;
        }
        let result = read_text(&path)
            .map_err(|error| error.to_string())
            .and_then(|json| {
                Trajectory::from_json(&json).map_err(|error| {
                    format!("{}: {}", path.display(), content_free_format_error(&error))
                })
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
            message: "no trajectory JSON or JSONL files were supplied".to_owned(),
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
    input_format: ConvertInputFormat,
    output: PathBuf,
    report: Option<PathBuf>,
) -> Result<String, CliError> {
    let report_path = report.unwrap_or_else(|| output.with_extension("conversion-report.json"));
    ensure_distinct_paths(
        &[&input, &output, &report_path],
        "convert input, output, and report must be distinct paths and identify distinct files",
    )?;
    let bytes = read_bounded(&input, MAX_GENERIC_LOG_BYTES)?;
    let conversion = match input_format {
        ConvertInputFormat::Generic => convert_generic_jsonl(&bytes)?,
        ConvertInputFormat::Chat => convert_chat_jsonl(&bytes)?,
    };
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

fn run_validate(input: PathBuf, kind: ValidateKind, jsonl: bool) -> Result<String, CliError> {
    let text = read_bounded_text(&input, MAX_GENERIC_LOG_BYTES)?;
    let mut records = 0;
    let mut errors = 0;
    let mut check = |line: usize, record: &str| {
        records += 1;
        if let Err(message) = validate_record(kind, record) {
            errors += 1;
            eprintln!("{}:{line}: {message}", input.display());
        }
    };
    if jsonl {
        for (index, line) in text.lines().enumerate() {
            if !line.trim().is_empty() {
                check(index + 1, line);
            }
        }
        if records == 0 {
            return Err(CliError::ContentFreeValidation(
                "validation input contains no records".to_owned(),
            ));
        }
    } else {
        check(1, &text);
    }
    if errors > 0 {
        return Err(CliError::ValidationFailed { count: errors });
    }
    Ok(format!("validated {records} record(s)"))
}

fn validate_record(kind: ValidateKind, record: &str) -> Result<(), String> {
    match kind {
        ValidateKind::Trajectories => Trajectory::from_json(record)
            .map(|_| ())
            .map_err(|error| content_free_format_error(&error)),
        ValidateKind::Forks => DecisionFork::from_json(record)
            .map(|_| ())
            .map_err(|error| content_free_format_error(&error)),
        ValidateKind::Pairs => serde_json::from_str::<PreferencePair>(record)
            .map(|_| ())
            .map_err(|error| content_free_json_error(&error)),
    }
}

fn run(cli: Cli) -> Result<String, CliError> {
    match cli.command {
        Command::Mine {
            left: Some(left),
            right: Some(right),
            output,
            ..
        } => {
            ensure_distinct_paths(
                &[&left, &right, &output],
                "mine inputs and output must identify distinct files",
            )?;
            let left = Trajectory::from_json(&read_text(&left)?).map_err(|error| {
                CliError::ContentFreeValidation(content_free_format_error(&error))
            })?;
            let right = Trajectory::from_json(&read_text(&right)?).map_err(|error| {
                CliError::ContentFreeValidation(content_free_format_error(&error))
            })?;
            let fork = mine_pair(&left, &right).map_err(|error| {
                CliError::ContentFreeValidation(content_free_mine_error(&error))
            })?;
            let mut json = serde_json::to_string_pretty(&fork)?;
            json.push('\n');
            write_text(&output, json)?;
            Ok(format!("wrote decision fork to {}", output.display()))
        }
        Command::Mine {
            directory,
            manifest,
            jsonl,
            output,
            report,
            ..
        } => run_batch_mine(directory, manifest, jsonl, output, report),
        Command::Export {
            input,
            dataset,
            format,
            output,
        } => {
            ensure_distinct_paths(
                &[&input, &output],
                "export input and output must be distinct paths and identify distinct files",
            )?;
            let forks = if dataset {
                dedup_forks(&read_bounded_jsonl::<DecisionFork>(
                    &input,
                    MAX_EXPORT_INPUT_BYTES,
                )?)?
            } else {
                vec![DecisionFork::from_json(&read_bounded_text(
                    &input,
                    MAX_EXPORT_INPUT_BYTES,
                )?)?]
            };
            let mut pair_count = 0;
            let mut contents = if matches!(format, ExportFormat::Csv) {
                PREFERENCE_CSV_HEADER.to_owned()
            } else {
                String::new()
            };
            for fork in &forks {
                for pair in preference_pairs(fork)? {
                    let rendered = match format {
                        ExportFormat::Pairs => preference_pair_jsonl(&pair)?,
                        ExportFormat::Chat => preference_chat_jsonl(std::slice::from_ref(&pair))?,
                        ExportFormat::Csv => preference_pairs_csv(std::slice::from_ref(&pair))
                            .strip_prefix(PREFERENCE_CSV_HEADER)
                            .expect("CSV serializer emits its header")
                            .to_owned(),
                    };
                    append_export(&mut contents, &rendered, MAX_EXPORT_OUTPUT_BYTES)?;
                    pair_count += 1;
                }
            }
            write_text(&output, contents)?;
            Ok(format!(
                "wrote {pair_count} preference pair(s) to {}",
                output.display()
            ))
        }
        Command::Convert {
            input,
            input_format,
            output,
            report,
        } => run_convert(input, input_format, output, report),
        Command::Validate { input, kind, jsonl } => run_validate(input, kind, jsonl),
        Command::Inspect {
            dataset,
            preferences,
            output,
        } => {
            ensure_distinct_paths(
                &[&dataset, &preferences, &output],
                "inspect inputs and output must identify distinct files",
            )?;
            let forks: Vec<DecisionFork> = read_bounded_jsonl(&dataset, MAX_EXPORT_INPUT_BYTES)?;
            let preferences_json: Vec<serde_json::Value> =
                read_bounded_jsonl(&preferences, MAX_EXPORT_INPUT_BYTES)?;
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

        let values: Vec<serde_json::Value> =
            read_bounded_jsonl(&input, MAX_GENERIC_LOG_BYTES).expect("read JSONL");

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

    #[test]
    fn export_append_enforces_the_total_output_cap_without_partial_append() {
        let mut contents = "1234".to_owned();

        let error = append_export(&mut contents, "56789", 8).expect_err("output cap");

        assert!(matches!(error, CliError::OutputTooLarge { maximum: 8 }));
        assert_eq!(contents, "1234");
        append_export(&mut contents, "5678", 8).expect("exact limit");
        assert_eq!(contents, "12345678");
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
