# Round 1 audit

## Baseline

- The crate builds locally and all 65 integration tests pass.
- `mine` and `export` are the only CLI commands. Both read local JSON and write one output file.
- Checked-in source, documentation, fixtures, workflow files, and file names contain no legacy Faultline, Crossroads, or Twin names.
- Output paths in the README quickstart are under `target/`, which `.gitignore` already excludes.

## Approved invariants

- `DecisionFork::validate` derives the expected ID as `<task_id>@<divergence_index>` and rejects missing separators, task mismatches, non-canonical indexes, and index mismatches. Tests cover `@` in task IDs, leading zeros, signed indexes, Unicode digits, and malformed suffixes.
- Candidate loading and mining canonicalize by trajectory ID. Duplicate trajectory IDs and identical candidate actions are rejected. Swapped-input tests cover fork and preference-export determinism.
- Trajectory loading rejects blank trajectory IDs and every blank step, including steps after divergence. Fork loading separately rejects blank candidate IDs, prefix steps, and actions.

## Bugs and gaps

1. `mine_pair` does not call `Trajectory::validate`. Programmatic callers can mine a fork from an in-memory trajectory containing a blank step after the divergence, although the equivalent JSON is rejected by the CLI.
2. `src/main.rs` publishes outputs with direct `fs::write`; an existing dataset can be truncated before a failed write completes.
3. The CI workflow runs the required formatting, Clippy, and test checks but omits `--locked` from Clippy and tests.
4. Batch mining, manifests, per-file validation reports, dataset inspection, cross-fork deduplication, stable source references, N-way attempts, and multi-record preference export are not implemented.
5. Preference-export tests check selected absent fields but do not pin the complete JSON schema or scan for all hidden-label values.

## Roadmap constraints

N-way mining must retain the existing fork ID rule rather than introduce content-addressed IDs. A single fork at a task/divergence must therefore hold all candidates for that divergence. Pairwise preference export needs explicit N-way semantics, and batch processing must not silently overwrite conflicting forks with the same ID.

## Review fixes

- Added decision-fork version 2 for N-way forks, retained exactly two candidates in version 1, and tested version compatibility and canonical serialization.
- Added deterministic pairwise batch fallback with skipped-attempt reporting; third attempts with duplicate actions or earlier observation divergences no longer remove a minable fork.
- Scoped decoded-string evidence checks to each preference's own fork, excluded generated paths from directory inputs, and rejected report collisions.
- Limited forks to 64 candidates and exports to 256 pairs; added non-adjacent duplicate and empty-directory regressions.
- Preserved permissions across replacement writes, documented rename guarantees, and ensured batch reports survive dataset publication failures.
- Added a dedicated N-way `preference_pair` error, blank-line JSONL handling, a non-exhaustive `MineError`, and an Unreleased changelog.
- Deferred: none.
