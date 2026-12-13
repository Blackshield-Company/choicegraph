# Data formats

Choicegraph currently has two versioned JSON document formats, two training-export JSONL shapes, and a flat CSV summary. Format identifiers and integer versions are mandatory in native documents. Native readers reject unknown fields, malformed enum values, other format identifiers, and unsupported versions. Decision-fork readers accept versions `1` and `2`; other native formats currently use version `1`.

All JSON is UTF-8. Native document and JSONL readers accept a leading UTF-8 BOM and CRLF line endings. Conversion emits LF-only JSONL without a BOM. Decision-fork output is deterministic pretty JSON followed by one newline. Preference output is one compact JSON object followed by one newline. CLI replacement writes flush and `fsync` a newly created temporary file in the destination directory, rename it over the destination, and then `fsync` the parent directory on Unix. The rename is atomic on the local filesystem and preserves existing destination permissions. Existing symlinks at the final output path component are rejected rather than followed or replaced; symlinked parent directories are followed. Temporary paths cannot name another directory. A failure before rename preserves the old destination; a directory-synchronization failure can be reported after the new destination is visible. These guarantees do not make a batch report and dataset one atomic transaction: the report is published first and deliberately remains available if dataset publication fails. Readers can observe the new report with the old dataset, and a crash between renames can leave that state.

Input, output, and report collision checks use canonical paths and, on Unix, device/inode identity for existing files. Two hard-link names for one file are therefore rejected just like one repeated path. Non-Unix builds retain canonical-path collision checks. Pairwise mining, conversion, export, and inspection check their input/output paths; batch mining also checks its report. CLI native documents and manifests are also bounded to 16 MiB.

## `choicegraph.trajectory` version 1

A trajectory records one attempt at one task.

| Field | Type | Meaning |
| --- | --- | --- |
| `format` | string | Exactly `choicegraph.trajectory`. |
| `version` | integer | Exactly `1`. |
| `task_id` | string | Stable task identity. Both attempts must match exactly. |
| `trajectory_id` | string | Attempt identity used for provenance and canonical ordering. Must not be blank (see below); enforced at load. Must be unique across all attempts for mining to succeed. |
| `steps` | array of steps | Ordered observations and actions. May be empty at load; such a trajectory cannot be mined, because mining needs a shared step. |
| `outcome` | object | Final status, verification label, and evidence. |

Each step has:

| Field | Type | Meaning |
| --- | --- | --- |
| `kind` | string | `observation` or `action`. |
| `content` | string | Exact text used for alignment and candidate preservation. Must not be blank (see below); enforced at load for every step. |

Each outcome has:

| Field | Type | Meaning |
| --- | --- | --- |
| `status` | string | `success` or `failure`. |
| `verified` | boolean | Both inputs must set this to `true`. |
| `evidence` | string | Producer-supplied verification summary, preserved in hidden fork labels. |

Choicegraph does not execute or validate the evidence. An ingestion adapter must set `verified` only after its own verification process succeeds.

### Trajectory validation

After the format and version checks, `Trajectory::from_json` (and therefore `choicegraph mine`, for each input) runs `Trajectory::validate`, which checks these rules in this order and reports only the first violation:

| # | Rule | Error message (after `invalid trajectory: `) |
| --- | --- | --- |
| T1 | `trajectory_id` is not blank. | `trajectory_id must not be empty or whitespace-only` |
| T2 | Every step's `content` is not blank (first offending zero-based index reported). | `step <index> has empty or whitespace-only content` |

**Blank** means empty or containing only whitespace, as Rust's `str::trim` defines it (the Unicode `White_Space` property, so a no-break space or an ideographic space also counts). Values are never trimmed or rewritten: a non-blank value such as `"  attempt "` is accepted and kept exactly, and alignment still compares content byte for byte.

A trajectory with zero steps passes validation. It is a well-formed record of an attempt that did nothing, so it loads; mining it fails with `trajectories do not have a common prefix`. `task_id` is only required to match across the attempts; trajectory validation does not check it for blankness.

[`whitespace-trajectory-id.json`](../fixtures/trajectories/whitespace-trajectory-id.json) and [`whitespace-step-content.json`](../fixtures/trajectories/whitespace-step-content.json) are fixtures that fail rules T1 and T2.

The checked-in [`empty-input-success.json`](../fixtures/trajectories/empty-input-success.json) and [`empty-input-failure.json`](../fixtures/trajectories/empty-input-failure.json) files are complete examples.

## `choicegraph.decision-fork` versions 1 and 2

A decision fork captures the first meaningful choice where two or more attempts separate. Version `1` contains exactly two candidates. Version `2` contains three or more candidates and is written for N-way mining; readers accept both versions.

| Field | Type | Meaning |
| --- | --- | --- |
| `format` | string | Exactly `choicegraph.decision-fork`. |
| `version` | integer | `1` for exactly two candidates, or `2` for three or more. |
| `task_id` | string | Shared task identity. |
| `fork_id` | string | Exactly `<task_id>@<divergence_index>`, with the index in canonical decimal form (ASCII digits, no sign, no leading zeros). Enforced at load. |
| `divergence_index` | integer | Zero-based index of the candidate actions in the original aligned trajectories. |
| `shared_prefix` | array of steps | Exact steps before divergence; its length equals `divergence_index`. |
| `candidates` | array | Exactly two records in version 1; three through 64 in version 2. Accepted in any order and written in canonical order. |

Each candidate contains `trajectory_id`, `action`, and `hidden_outcome`. `trajectory_id` must not be blank and must be unique within the fork. `action` is the exact content of that trajectory's action at `divergence_index`. `hidden_outcome` retains the complete outcome object (`status`, `verified`, and `evidence`) used to construct preferences.

**Hidden means excluded from the preference JSONL, not encrypted or access-controlled.** Keep decision-fork files out of evaluation prompts and any other context visible to an agent whose judgment is being measured.

### Semantic validation

A decision fork can be well-formed JSON with the right format and version and still be unusable. After the format and version checks, `DecisionFork::from_json` (and therefore `choicegraph export`) runs `DecisionFork::validate`, which checks these rules in this fixed order and reports only the first violation, so a given broken document always produces the same error:

| # | Rule | Error message (after `invalid decision fork: `) |
| --- | --- | --- |
| 1 | `task_id` is non-empty. | `task_id must not be empty` |
| 2 | `fork_id` is non-empty. | `fork_id must not be empty` |
| 3a | `candidates` has at least two records. | `expected at least 2 candidates, found <n>` |
| 3b | `candidates` has at most 64 records. | `expected at most 64 candidates, found <n>` |
| 3c | Version 1 has exactly two candidates; version 2 has at least three. | `decision-fork version <v> cannot contain <n> candidates` |
| 4 | Each candidate `trajectory_id` is not blank. | `candidate trajectory_id must not be empty or whitespace-only` |
| 5 | Every candidate has a different `trajectory_id` value. | `candidates share trajectory_id '<id>'` |
| 6 | `divergence_index` equals the length of `shared_prefix`. | `divergence_index <i> does not equal shared_prefix length <n>` |
| 7 | `shared_prefix` has at least one step, matching mining rule 4 below. | `shared_prefix must contain at least one step` |
| 8a | `fork_id` contains an `@`. | `fork_id '<fork_id>' must have the form '<task_id>@<divergence_index>'` |
| 8b | The part of `fork_id` before its last `@` equals `task_id`. | `fork_id '<fork_id>' does not match task_id '<task_id>'; expected '<task_id>@<i>'` |
| 8c | The part after the last `@` is one or more ASCII digits (no sign, space, or decimal point). | `fork_id '<fork_id>' must end in a non-negative base-10 integer after its last '@', found '<suffix>'` |
| 8d | The suffix is exactly the canonical decimal form of `divergence_index` (no sign, no leading zeros). | `fork_id '<fork_id>' does not match divergence_index <i>; expected '<task_id>@<i>'` |
| 9 | Every `shared_prefix` step's `content` is not blank (first offending zero-based index reported). | `shared_prefix step <index> has empty or whitespace-only content` |
| 10 | Each candidate `action` is not blank. | `candidate '<id>' has an empty or whitespace-only action` |
| 11 | Every candidate action differs; identical actions are not a decision divergence. | `candidate actions are identical, so there is no decision divergence` |
| 12 | Each `hidden_outcome` has `verified: true`. | `candidate '<id>' does not have a verified outcome` |
| 13 | At least one outcome is `success` and at least one is `failure`. | `candidate outcomes do not contrast; expected at least one success and one failure` |

Rules that look at one candidate at a time (4, 10 and 12) visit the candidates in canonical order, so swapping the candidates in a broken file never changes the reported error.

Every `shared_prefix` step must be an `observation` or an `action`; any other `kind` is rejected during parsing as malformed decision-fork JSON, before semantic validation runs. The divergence itself is between the candidate actions, which live in `candidates`, not in `shared_prefix`.

**Duplicate candidates.** Two candidates with the same `trajectory_id` fail rule 5; this includes a candidate record copied verbatim. Two candidates with different IDs but the same `action` fail rule 11. Since the action is the candidate's content in version 1, these two rules together reject every duplicate candidate.

**fork_id.** The ID is split at its *last* `@`, so a `task_id` may itself contain `@` (`org@repo#12@3` is valid for task `org@repo#12` at index 3). Because rules 6 and 7 run first, the index in `fork_id` is compared to a `divergence_index` already known to equal the shared-prefix length. The index part must be written in canonical decimal: ASCII digits with no sign and no leading zeros. A suffix such as `03` or `003` is digits but not the canonical form of `3`, so it fails rule 8d (`task@03` is rejected; only `task@3` is accepted). Each fork therefore has exactly one valid `fork_id`.

**Divergence bounds.** A fork file does not carry its source trajectories, so at load time the only checkable bound is rule 6: `divergence_index` equals the shared-prefix length, which leaves the candidate actions at exactly that index. During mining every trajectory must also have a step at `divergence_index` (alignment rule 5 below), or mining fails with `trajectory branches never diverge`.

**Blank versus empty.** Rules 4, 9 and 10 reject *blank* values: empty or whitespace-only, with the same `str::trim` definition as trajectory validation. Values are not trimmed; non-blank values with surrounding whitespace are kept exactly. Rules 1 and 2 reject only the empty string. A whitespace-only `fork_id` contains no `@` and fails rule 8a. A whitespace-only `task_id` is not rejected by any rule (a `fork_id` such as ` @3` is then valid for it); this is unchanged from earlier behavior. [`whitespace-candidate-trajectory-id.json`](../fixtures/forks/whitespace-candidate-trajectory-id.json) and [`whitespace-prefix-content.json`](../fixtures/forks/whitespace-prefix-content.json) fail rules 4 and 9.

Validation does not check that candidate actions or prefix steps match any source trajectory.

### Canonical candidate order

Candidates may appear in any order in an input file. Their canonical order is ascending `trajectory_id` by byte value, with outcome status (`success` before `failure`) as a tie-breaker that only matters for forks that fail rule 5. `DecisionFork::from_json` returns candidates in canonical order and `choicegraph mine` writes them in canonical order, so any fork Choicegraph serializes is byte-identical regardless of input order. Preference export selects `chosen` and `rejected` by outcome status, so it is also byte-identical for swapped candidates. [`swapped-candidates.json`](../fixtures/forks/swapped-candidates.json) is the mined fixture fork with its candidates reversed and exports to the same bytes.

`choicegraph mine` derives `fork_id` from the same `<task_id>@<divergence_index>` rule, runs the same validation on the fork it builds, and refuses to write a fork that loading would reject, reporting `mined decision fork is invalid: <reason>`. Trajectories loaded from files have already passed trajectory validation, so blank IDs and step content are reported at load as `invalid trajectory: ...`. `mine_pair` applies the same trajectory validation to values built in memory, including steps after the divergence, and its final fork validation rejects duplicate trajectory IDs.

## Preference-pair JSONL

`choicegraph export` reads one fork and writes every success/failure preference pair. The included pairwise example writes one line:

```json
{"task_id":"fixture-empty-input","fork_id":"fixture-empty-input@3","shared_prefix":[{"kind":"observation","content":"..."}],"chosen":"successful action","rejected":"failed action"}
```

The actual export contains all three complete shared-prefix steps; the abbreviated object above only illustrates the field layout.

| Field | Type | Meaning |
| --- | --- | --- |
| `task_id` | string | Source task identity. |
| `fork_id` | string | Source fork identity. |
| `shared_prefix` | array of steps | Context preceding the choice. |
| `chosen` | string | Action from the verified successful attempt. |
| `rejected` | string | Action from the verified failed attempt. |

Before export, every candidate must be verified and the fork must contain at least one success and one failure; otherwise export fails with `preference export requires verified success and failure candidates`. For an N-way fork, export emits the Cartesian product of all successful and failed actions, with successes and then failures visited in canonical candidate order. Expansion is capped at 256 pairs; larger products fail before allocation. The library's `preference_pair` helper accepts only two-candidate forks and reports `RequiresPairwiseFork` for N-way inputs, while `preference_pairs` implements the general behavior. A fork that passes the contrast check but breaks any other semantic validation rule fails with `cannot export invalid decision fork: <reason>`. Forks loaded from files have already been validated, so the CLI reports these problems at load time with the `invalid decision fork:` messages above.

The export intentionally has no candidate outcome objects or evidence labels. It is a minimal local data interchange format, not a claim of compatibility with a particular trainer.

## Chat/DPO-style JSONL

`choicegraph export INPUT --format chat --output OUTPUT` converts the same ordered preference pairs to one compact JSON object per line. This is a documented local chat shape, not a compatibility claim for any external trainer or vendor schema.

| Field | Type | Meaning |
| --- | --- | --- |
| `task_id` | string | Source task identity. |
| `fork_id` | string | Source fork identity. |
| `prompt` | array of messages | Every shared-prefix step in order. An observation becomes `{"role":"user","content":"..."}` and an action becomes `{"role":"assistant","content":"..."}`. |
| `chosen` | message | `{"role":"assistant","content":"..."}` containing the successful action. |
| `rejected` | message | `{"role":"assistant","content":"..."}` containing the failed action. |

No other fields are emitted. In particular, candidate trajectory IDs, outcomes, verification flags, statuses, and evidence are absent. See [`empty-input-chat.jsonl`](../fixtures/exports/empty-input-chat.jsonl) for the byte-exact golden example.

## Flat preference CSV

`choicegraph export INPUT --format csv --output OUTPUT` writes the header `task_id,fork_id,chosen,rejected` and one row per preference pair in the same order as both JSONL formats. Every data field is enclosed in double quotes; embedded double quotes are doubled, and commas, CR, LF, and Unicode content remain inside the quoted field. The file ends in a newline. With no pairs, only the header is written. The CSV is a flat summary and does not contain `shared_prefix`, candidate IDs, hidden outcomes, or evidence. See [`empty-input-summary.csv`](../fixtures/exports/empty-input-summary.csv). CSV quoting preserves data but does not neutralize formulas if untrusted values are opened in spreadsheet software.

## Multi-fork export and ordering

`choicegraph export --dataset FORKS.jsonl ...` accepts decision-fork JSONL instead of one fork JSON document. Blank lines are skipped. Forks are semantically validated, candidates are canonicalized, exact duplicate forks are removed, and conflicting forks with the same required `fork_id` are rejected. Forks are processed in ascending `fork_id` byte order regardless of input line order. Within each fork, successful candidates and then failed candidates use canonical candidate order, producing the Cartesian product described above. All three `--format` values (`pairs`, `chat`, and `csv`) use this same pair order. Omitting `--dataset` and `--format` preserves the original single-fork preference-pair JSONL behavior. Single-fork and dataset inputs are each limited to 16 MiB, and total serialized export output is limited to 64 MiB. Export serializes and appends one pair at a time and borrows shared prefixes from the loaded forks instead of copying a prefix into every pair. Input and output must be distinct paths; a collision is rejected before reading or writing.

## Alignment and acceptance rules

Each trajectory must already have passed trajectory validation at load (rules T1 and T2). For two or more trajectories, Choicegraph then applies these rules in order:

1. The `task_id` values must all match.
2. Every outcome must be verified, with at least one success and one failure.
3. Steps are compared by position using exact `kind` and `content` equality; no fuzzy or semantic matching is performed.
4. At least one complete step must be shared by every attempt.
5. Every trajectory must have a step at the first mismatch shared by the group.
6. Every mismatching step must be an action. An observation mismatch is not a decision fork.
7. Candidate records are canonically ordered (ascending `trajectory_id`), making output independent of input order.
8. The resulting fork must pass semantic validation, which also requires non-blank trajectory IDs, shared-step content and actions, distinct trajectory IDs and actions, and a compliant `fork_id`.

Identical branches, a branch that ends before an action divergence, a missing common prefix, or unverified/non-contrasting outcomes produce an error instead of a fork.

## Batch manifests, datasets, and validation reports

`choicegraph mine --manifest MANIFEST --output FORKS.jsonl` reads a JSON array of trajectory path strings. Relative paths resolve from the manifest's directory. `choicegraph mine --directory DIRECTORY --output FORKS.jsonl` instead reads direct child files whose names end in `.json`; it does not recurse and ignores other files. The output and report paths are excluded from directory inputs, so rerunning with the default report inside the input directory is safe. `--report` must differ from `--output` and must not name any selected input. Inputs are sorted by source path before parsing, trajectories are grouped by exact `task_id`, and each group must contain at least two attempts.

Batch dataset output is UTF-8 decision-fork JSONL: one compact `choicegraph.decision-fork` object per line (version 1 for pairs and version 2 for N-way forks), including its hidden outcomes. Lines are sorted by `fork_id`. Exact duplicate forks are emitted once even if their candidates arrived in different orders; conflicting definitions with the same required `fork_id` are rejected rather than silently overwriting one another. Dataset output is not preference JSONL and must not be exposed to evaluated agents.

The report defaults to the output path with its extension replaced by `.report.json`; `--report PATH` selects it explicitly. It is pretty JSON with one trailing newline and this schema:

| Field | Type | Meaning |
| --- | --- | --- |
| `format` | string | Exactly `choicegraph.validation-report`. |
| `version` | integer | Exactly `1`. |
| `files` | array | Every selected input in source-path order, with `path`, boolean `valid`, and string `error` when parsing or reading failed. |
| `forks` | array | One entry per emitted fork, containing `fork_id` and candidate-ordered `sources`. Each source has a stable manifest or directory-relative `path` and its `trajectory_id`. |
| `errors` | array | Task-level mining errors with `task_id`, sorted source `sources`, and a human-readable `message`. |
| `skipped` | array | Attempts omitted by pairwise fallback, with the same fields as `errors` and a message explaining the group-level failure. |

If mining an entire task group fails, batch mining tries trajectory pairs in deterministic trajectory-ID/source order and uses the first minable pair. Every other attempt is listed in `skipped`; this prevents a third attempt with a duplicate divergence action or an earlier observation divergence from destroying a pair that mined successfully on its own. Direct `mine_trajectories` calls remain all-or-nothing.

Read and parse failures do not prevent other files from being mined. The report is written before dataset serialization and publication, so it remains available if the dataset step fails. Both files use the temporary-file/rename procedure above even when validation fails; the CLI then exits with code 1. Task-level failures, including non-pair groups and duplicate candidates, are reported without emitting a fork for that task. Error strings use fixed parser categories or semantic rules and do not quote record field values. Structured provenance fields such as source paths, task IDs, and trajectory IDs remain in the report for lineage; content-free refers to error text, not removal of those explicit lineage fields.

## Generic JSONL conversion

`choicegraph convert GENERIC.jsonl --output TRAJECTORIES.jsonl --report REPORT.json` converts a deliberately small generic log shape into native `choicegraph.trajectory` version 1 JSONL. This is only a field mapping for the shape below; it does not claim compatibility with any external producer, vendor, or agent-log format.

Each non-blank input line must be exactly this object shape, with no `format` or `version` field and no unknown fields:

```json
{"task_id":"task-1","trajectory_id":"attempt-1","steps":[{"kind":"observation","content":"Exact text"}],"outcome":{"status":"success","verified":true,"evidence":"Producer-supplied evidence"}}
```

`task_id` must be non-blank. `trajectory_id` and every step's content must satisfy native trajectory validation, including non-blank content after any potential divergence. `steps` may be empty. `outcome.status` is exactly `success` or `failure`; `verified` and `evidence` are preserved exactly. Conversion does not independently verify outcomes or evidence. A byte-identical duplicate `(task_id, trajectory_id)` is rejected at its later line rather than silently overwriting the first record. If records with the same identity conflict, every record with that identity is rejected and reported at its own line, so input order never selects a survivor.

The converter reads at most 16 MiB plus one byte and then applies these limits:

| Input | Limit | Exceeding the limit |
| --- | --- | --- |
| Complete UTF-8 input | 16 MiB | Fatal error; neither output is written. |
| Non-blank records | 10,000 | Fatal error; neither output is written. |
| One JSONL record | 2 MiB | That line is rejected and reported. |
| Steps per record | 4,096 | That line is rejected and reported. |
| `task_id` or `trajectory_id` | 4,096 bytes | That line is rejected and reported. |
| Step `content` or outcome `evidence` | 1 MiB | That line is rejected and reported. |

Malformed JSON, invalid UTF-8, missing or unknown fields, invalid enum values, blank required content, duplicates, and per-record limit violations are never silently discarded or repaired. Invalid UTF-8 is fatal. Other record errors produce a `choicegraph.conversion-report` version 1 issue with the one-based input `line` and a deterministic `message`. JSON syntax, data-shape, and EOF errors use fixed category messages containing only the parser column; the report never copies the rejected record's contents. Blank lines do not count as records. The report contains `format`, `version`, total non-blank `records`, successfully `converted`, and the line-ordered `issues` array.

Successfully converted records gain `format: "choicegraph.trajectory"` and `version: 1`. They are sorted by `(task_id, trajectory_id)` and serialized as one compact native JSON object per line, so record permutations produce identical output and an identical empty issue list. Valid records are still emitted when others fail; the CLI then exits with code 1 after writing both files. The report is published first and survives output publication failure, but report and output publication are separate renames rather than one multi-file transaction. Input, output, and report paths must be distinct. If `--report` is omitted, the output extension is replaced with `.conversion-report.json`. The checked-in [`minimal.jsonl`](../fixtures/logs/minimal.jsonl) is a complete two-record input. `mine --jsonl FILE.jsonl` mines every record in a native trajectory JSONL file. Each line goes through the same trajectory validation as a single JSON document, blank lines are skipped, and the validation report names each record as `FILE.jsonl:LINE`. An invalid line is reported and makes the run exit with code 1, while valid records are still mined. A JSONL file with no records is an error. Native output retains outcome labels and evidence and must not be treated as a leakage-safe training export.

## Generic chat-transcript conversion

`choicegraph convert CHAT.jsonl --input-format chat --output TRAJECTORIES.jsonl --report REPORT.json` accepts a second deliberately small JSONL shape. It is a local field mapping, not compatibility with an external chat, agent-log, or training format:

```json
{"task_id":"task-1","trajectory_id":"attempt-1","messages":[{"role":"user","content":"Question"},{"role":"assistant","content":"Plan"},{"role":"tool_call","content":"Exact serialized call"},{"role":"tool_result","content":"Exact result"}],"outcome":{"status":"success","verified":true,"evidence":"Producer-supplied evidence"}}
```

Each record has exactly `task_id`, `trajectory_id`, `messages`, and `outcome`. Every message has exactly `role` and string `content`. Roles map as follows:

| Role | Native step kind |
| --- | --- |
| `user` | `observation` |
| `assistant` | `action` |
| `tool_call` | `action` |
| `tool_result` | `observation` |

Message content is preserved exactly; the adapter does not parse tool names, arguments, or results out of that string. Empty message lists are valid native trajectories but cannot be mined without a shared prefix. Native non-blank trajectory-ID and step-content rules apply. Unknown roles or fields, malformed records, blank content, duplicates, and limit violations are explicit per-line losses, not silent repairs. The generic converter's 16 MiB input, 10,000-record, 2 MiB-line, 4,096-step, ID-byte, text-byte, duplicate, ordering, and content-free error rules all apply unchanged. [`chat-minimal.jsonl`](../fixtures/logs/chat-minimal.jsonl) converts to the same native trajectories as [`minimal.jsonl`](../fixtures/logs/minimal.jsonl).

## Standalone validation

`choicegraph validate INPUT --kind trajectories|forks|pairs [--jsonl]` checks one native document or one record per non-blank JSONL line. `trajectories` applies native trajectory format, version, schema, and semantic checks; `forks` applies decision-fork versions 1/2 and every approved fork rule; `pairs` applies the exact preference-pair JSON schema. Pair validation does not replace dataset inspection's hidden-label or evidence-leakage checks.

Input is bounded to 16 MiB and may start with one UTF-8 BOM. Every invalid JSONL line is reported as `PATH:LINE: ERROR`; processing continues so one run reports all line errors. Errors contain fixed parser categories, line/column locations, numeric bounds, or content-free semantic messages, never rejected record values. The command exits 1 after any error, rejects empty JSONL, and otherwise prints the validated record count. Single-document parser failures also exit 1, and argument-parser usage errors exit 2.

## Dataset inspection reports

`choicegraph inspect FORKS.jsonl PAIRS.jsonl --output REPORT.json` reads decision-fork JSONL and preference-pair JSONL without treating the hidden fork outcomes as exportable fields. It writes `choicegraph.inspection-report` version 2 as deterministic pretty JSON with one trailing newline. Version 2 adds per-task attempt counts and outcome balance, global outcome totals, and shared-prefix statistics; readers of version 1 reports should not expect those fields.

The report contains total, valid, and invalid `forks`; per-task `tasks` entries with `forks`, candidate `attempts`, `successes`, `failures`, and `longest_shared_prefix`; global `outcomes` success/failure balance; `shared_prefix` shortest/longest/total step counts plus sorted `longest_fork_ids`; `divergence_depths` counts sorted by index; `verified_candidates` and `unverified_candidates`; the number of `preference_pairs`; and sorted `label_leakage` issues. Candidate, outcome, and prefix statistics cover every decoded fork, including forks also counted as invalid; an empty dataset has zero prefix statistics. Format/version mismatches and semantic-validation failures count as invalid forks. Blank JSONL lines are skipped. Structural JSON or JSONL errors instead identify the file and original line number and prevent inspection. Inputs are bounded to 16 MiB and cannot collide with the output.

Every preference line must deserialize as the exact preference-pair schema. The leakage check also rejects `candidates`, `hidden_outcome`, `outcome`, `evidence`, `verified`, or `status` object keys at any nesting depth and searches decoded JSON string leaves for non-empty hidden evidence from the fork whose `fork_id` matches that preference. Evidence belonging only to other forks is not considered, and quotes or newlines do not evade detection through JSON escaping. Natural-language occurrences of words such as “success” are not treated as labels by themselves. Invalid forks or leakage issues are recorded in the atomically written report and produce exit code 1; a clean report exits successfully.

## ATIF status

There is no ATIF adapter in version 1 and no full ATIF compatibility claim. A future adapter should explicitly map ATIF records to this native format and back where lossless, with conformance fixtures documenting any discarded metadata. See [INTEGRATION.md](INTEGRATION.md).
