# Changelog

## Unreleased

- Breaking: inspection reports are now `choicegraph.inspection-report` version 2. `TaskQuality` and `InspectionReport` gained public fields, so library code that builds them with struct literals must be updated.
- Breaking: input files are now limited to 16 MiB when read by pairwise `mine`, manifests, batch `.json` inputs, and `inspect`; larger inputs that used to load now fail.
- A leading UTF-8 byte order mark is stripped once at the start of a file. Library parsers no longer strip a mark from each document or JSONL line, so a mark inside a line is rejected.
- Accept one leading UTF-8 BOM and CRLF across native document/JSONL readers and both converters; preserve physical line numbers and emit canonical LF-only output.
- Reject Unix hard-link and same-file collisions by device/inode in addition to canonical paths for mine, convert, export, and inspect input/output/report paths.
- Make `mine` error strings content-free, including batch file/task/skipped messages; explicit structured lineage fields remain unchanged.
- Add `validate --kind trajectories|forks|pairs [--jsonl]` with bounded input, per-line content-free errors, and nonzero status for invalid or empty input.
- Extend inspection reports with per-task attempt counts and success/failure balance, global outcomes, and shortest/longest/total shared-prefix statistics with longest-fork IDs.
- Add `convert --input-format chat` for the separately documented generic chat-transcript shape with tool-call/result roles, shared bounds, deterministic native output, and loss reporting; no external-format compatibility is claimed.
- Add an executable getting-started guide covering convert, native JSONL mining, inspection, export, chat conversion, and validation.

- Add `mine --jsonl FILE.jsonl` so the native trajectory JSONL written by `convert` can be mined directly. Records are validated per line and reported as `FILE.jsonl:LINE`; an empty JSONL file is an error. Directory mode still loads only `.json` files, so existing directory inputs behave as before. Existing formats and fork rules are unchanged.
- Add bounded generic JSONL trajectory conversion with canonical native staging output, content-free per-line loss reports, order-independent conflicting-duplicate rejection, and partial-valid-output reporting; no external log compatibility is claimed.

- Add opt-in chat/DPO-style JSONL and flat CSV exports, golden fixtures, and sorted, deduplicated multi-fork dataset export with `--dataset`; the default preference-pair CLI remains compatible. Bound export input to 16 MiB and output to 64 MiB, write one rendered pair at a time, and reject a fork before building its pairs if the cloned task id, fork id and action bytes would exceed 64 MiB, and reject input/output collisions. Breaking library change: `PreferencePair` now has a lifetime and its `shared_prefix` is a `Cow<'a, [Step]>`, borrowed by `preference_pairs` and owned after deserialization.

- Synchronize temporary files and parent directories during publication, reject symlink destinations, and constrain temporary files to the destination directory; report and dataset publication remain separate operations.

- Add decision-fork version 2 for N-way forks while retaining version 1 for pairwise forks.
- Preserve minable batch forks through deterministic pairwise fallback and report skipped attempts.
- Scope evidence-leakage checks to decoded strings and the preference's own fork.
- Exclude generated files from directory inputs and reject report path collisions.
- Limit forks to 64 candidates and preference exports to 256 pairs.
- Preserve permissions during replacement writes and write batch reports before dataset publication.
- Add a dedicated pairwise-export error, skip blank JSONL lines, and mark `MineError` non-exhaustive.
