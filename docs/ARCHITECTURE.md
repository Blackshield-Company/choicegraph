# Architecture

## Scope

Choicegraph is a deliberately small tracer-bullet core for turning two or more parallel attempts into one verified decision fork. It runs locally, performs no model calls, and has no training or external benchmark runtime.

## Components

- `src/lib.rs` owns the versioned Serde data models, trajectory and decision-fork semantic validation, exact-prefix alignment, pairwise/N-way and grouped batch mining, contrast checks, stable source mapping, deterministic dataset serialization, inspection, and preference-pair, chat, and CSV conversion.
- `src/convert.rs` maps the bounded generic JSONL log shape to native trajectories, rejects malformed or duplicate records, sorts successful conversions, and reports every rejected line.
- `src/main.rs` is a thin Clap CLI with four commands: `mine`, `export`, `convert`, and `inspect`. It handles bounded file, directory, and manifest I/O and writes conversion, validation, and inspection reports without hiding library behavior.
- `fixtures/trajectories/` contains two complete attempts at the same task with a shared prefix, divergent actions, and verified opposite outcomes, plus `whitespace-*.json` trajectories that fail load-time validation.
- `fixtures/forks/` contains decision-fork CLI inputs: `swapped-candidates.json` is a valid fork with its candidates in non-canonical order, and the others (including the `whitespace-*.json` forks) are structurally valid but semantically broken.
- `tests/mining.rs` covers library behavior and deterministic serialization.
- `tests/exports.rs` pins all export goldens, exercises candidate permutations and dataset order independence, and checks malformed inputs and hidden-label exclusion.
- `tests/conversion.rs` exercises all small-input permutations, malformed and duplicate records, resource bounds, native round trips, CLI determinism, and report survival.
- `tests/trajectory_validation.rs` covers load-time trajectory validation: empty and whitespace-only IDs and step content, rule order, and zero-step trajectories.
- `tests/fork_validation.rs` covers decision-fork semantic validation (at least one rejected case per rule, including whitespace-only values and leading-zero `fork_id` indexes), candidate-order independence, and mining's refusal to emit invalid forks.
- `tests/cli.rs` executes the real binary against the checked-in fixtures and checks malformed-input, invalid-trajectory and broken-fork handling (exit code 1, no output file) and byte-identical export of swapped candidates.
- `docs/FORMATS.md` is the normative description of the native JSON representations.

## Mining pipeline

```text
left trajectory JSON ─┐
                      ├─ parse + format/version + trajectory validation
right trajectory JSON ┘
              │
              ▼
       same task + verified contrast
              │
              ▼
       exact index-wise prefix alignment
              │
              ▼
       first mismatch must be action/action
              │
              ▼
       canonical candidate order + fork validation + fork JSON
              │
              ▼
       fork JSON load: format/version + semantic validation
              │
              ▼
       verified success/failure selection
              │
              ▼
       preference-pair JSONL record(s)
```

No later steps influence alignment. This avoids skipping an earlier observation mismatch to manufacture a more attractive action fork.

## Trajectory validation

`Trajectory::from_json` runs `Trajectory::validate` after the format and version checks, so a trajectory with a blank `trajectory_id` or any blank step `content` fails at load as `FormatError::InvalidTrajectory` (`invalid trajectory: ...`), before mining starts. This covers every step, including steps after the divergence that never reach a fork. "Blank" means empty or whitespace-only by `str::trim`; values are never trimmed, so alignment stays exact.

A zero-step trajectory loads; it is a valid record that simply cannot be mined (`trajectories do not have a common prefix`). Nothing in the format required steps before, so this keeps existing behavior.

`mine_pair` and `mine_trajectories` also run trajectory validation for every input. Library callers can build `Trajectory` values in memory without `from_json`, so this keeps programmatic mining consistent with the CLI, including for blank steps after the divergence. Final fork validation remains a backstop for rules spanning trajectories, such as duplicate trajectory IDs.

## Fork validation

Decision-fork files may be hand-edited or produced outside `choicegraph mine`, so the loader does not trust them. `DecisionFork::validate` checks the version 1 semantic rules listed in [FORMATS.md](FORMATS.md#semantic-validation) in a fixed order and returns the first violation as a `ForkValidationError`. It runs in three places:

- `DecisionFork::from_json`, after the format and version checks, as `FormatError::InvalidDecisionFork`.
- `preference_pair` and `preference_pairs`, after the verified-contrast check, as `ExportError::InvalidFork`. Forks that fail the contrast check get `ExportError::RequiresVerifiedContrast`.
- Pairwise, N-way, and batch mining, on each fork about to be returned, as `MineError::InvalidFork`, so mining cannot write a fork that loading would reject.

Identity rules (non-empty `task_id` and `fork_id`, non-blank candidate `trajectory_id`, at least two candidates with distinct IDs) come first, then structure (`divergence_index` equals the non-empty shared-prefix length), then the `fork_id` form, then content (non-blank prefix steps and actions, distinct actions), then outcomes. The `fork_id` index must be canonical decimal (no sign, no leading zeros), so each fork has exactly one valid ID. `fork_id` is checked after the structural rules so it is compared against a `divergence_index` that already agrees with the prefix. `DecisionFork::expected_fork_id` is the single definition of the ID: mining writes it and validation compares against it.

Validation does not require candidates to be in canonical order. Per-candidate rules visit candidates in canonical order internally, so a broken file reports the same error regardless of candidate order.

## Determinism

Prefix length is determined only by exact step equality. Canonical candidate order is ascending trajectory ID with outcome status as a tie-breaker (`DecisionFork::canonicalize`), and struct-based Serde serialization provides stable field order. Mining and `DecisionFork::from_json` return canonically ordered candidates, so permuting trajectories or swapping candidates in a fork file produces identical fork bytes, including the final newline. Preference export chooses by outcome status rather than position, so swapped candidates also export to identical JSONL bytes.

`fork_id` is required to be `<task_id>@<divergence_index>`. It is deterministic but not a content hash. Dataset serialization canonicalizes and validates forks, removes exact duplicates under the same ID, and rejects conflicting content under one ID instead of choosing a winner.

## Output publication

Every CLI output is written to a newly created temporary file in the destination directory, flushed and synchronized, then renamed over the destination. On Unix the parent directory is synchronized after the rename. Existing destination permissions are preserved, symlink destinations are rejected, and temporary paths must remain in the destination directory. A failed write before rename leaves an existing output untouched; temporary files are removed on best effort after failures. A parent-directory synchronization error can occur after publication.

Each file has its own publication step. Batch mining publishes the report before the dataset so validation evidence survives dataset failures, but the pair is not a multi-file atomic transaction and concurrent readers can observe different generations.

## Outcome trust boundary

Outcome verification happens upstream. Choicegraph requires every outcome to be verified, checks for at least one success and one failure, and preserves evidence, but it cannot prove that tests ran or that evidence is accurate. AgentBench is a possible future verifier, not a current dependency.

Hidden outcome labels remain in decision-fork JSON so exporters can construct preferences. They are omitted from preference JSONL. This separation is a data-flow convention, not a security control.

## Current limitations

- One fork per task, at the first divergence shared by all attempts.
- Exact typed-text alignment only; no timestamp stripping, fuzzy matching, semantic alignment, or edit-distance recovery.
- Only the first mismatch is considered, and every diverging step must immediately be an action.
- No multi-turn branch search or recovery-fork graph.
- No independent outcome verifier, sandbox, agent runtime, model call, or training loop.
- No ATIF adapter or compatibility claim.
- No content-addressed fork IDs; conflicting definitions of the required ID are rejected.
