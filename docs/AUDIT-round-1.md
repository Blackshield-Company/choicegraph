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

## Review fixes

Round 2 review disposition:

- Fixed #1: JSON parser failures now use fixed syntax, data-shape, EOF, and I/O categories with only the parser column; a sentinel regression proves rejected values do not reach the report.
- Fixed #2: every record in a conflicting duplicate identity group is rejected, while byte-identical duplicates retain explicit later-line rejection. A permutation regression proves no order-dependent survivor.
- Fixed #3: export input is bounded to 16 MiB, pairs are serialized and appended individually with borrowed shared prefixes, and total output is capped at 64 MiB before publication. Tests cover prefix borrowing, bounded oversize input without output, and exact cap accounting without partial append.
- Fixed #4: README and FORMATS identify converted native JSONL as a staging format that `mine` cannot read yet.
- Fixed #5: single-fork and dataset exports reject input/output path collisions before reading or writing, with input-preservation regressions.
- Fixed #7: output-safety documentation limits symlink rejection to the final path component and explicitly permits symlinked parents.
- Fixed #9: oversize conversion errors now say the input exceeds the maximum rather than presenting the bounded-read length as its actual size.
- Fixed #6 in round 3: existing-file identity comparison now includes Unix device/inode hard-link detection for input/output/report collisions, alongside canonical paths and symlinks.
- Deferred #8: chat messages retain the documented direct step-to-role mapping and may not alternate roles; no trainer compatibility is claimed.
- Partially fixed #10 in round 3: exact-limit, CRLF/BOM, oversized-conversion CLI, and invalid-later-dataset-fork coverage is retained or added; any broader decoder matrix remains future hardening. Existing tests cover malformed datasets without output and export self-overwrite refusal.

- Superseded: converted native JSONL is no longer staging-only; `mine --jsonl` reads it.
