## Unreleased

- Add `mine --jsonl FILE.jsonl` and let `mine --directory` load `.jsonl` files, so the native trajectory JSONL written by `convert` can be mined directly. Records are validated per line and reported as `FILE.jsonl:LINE`; an empty JSONL file is an error. Existing JSON inputs, formats, and fork rules are unchanged.

# Changelog

## Unreleased

- Add bounded generic JSONL trajectory conversion with canonical native staging output, content-free per-line loss reports, order-independent conflicting-duplicate rejection, and partial-valid-output reporting; no external log compatibility or direct JSONL mining input is claimed.

- Add opt-in chat/DPO-style JSONL and flat CSV exports, golden fixtures, and sorted, deduplicated multi-fork dataset export with `--dataset`; the default preference-pair CLI remains compatible. Bound export input to 16 MiB and output to 64 MiB, write one rendered pair at a time, and reject a fork before building its pairs if the cloned task id, fork id and action bytes would exceed 64 MiB, and reject input/output collisions. Breaking library change: `PreferencePair` now has a lifetime and its `shared_prefix` is a `Cow<'a, [Step]>`, borrowed by `preference_pairs` and owned after deserialization.

- Synchronize temporary files and parent directories during publication, reject symlink destinations, and constrain temporary files to the destination directory; report and dataset publication remain separate operations.

- Add decision-fork version 2 for N-way forks while retaining version 1 for pairwise forks.
- Preserve minable batch forks through deterministic pairwise fallback and report skipped attempts.
- Scope evidence-leakage checks to decoded strings and the preference's own fork.
- Exclude generated files from directory inputs and reject report path collisions.
- Limit forks to 64 candidates and preference exports to 256 pairs.
- Preserve permissions during replacement writes and write batch reports before dataset publication.
- Add a dedicated pairwise-export error, skip blank JSONL lines, and mark `MineError` non-exhaustive.
