# Architecture

## Scope

Choicegraph is a deliberately small tracer-bullet core for turning two parallel attempts into one verified decision fork. It runs locally, performs no model calls, and has no training or external benchmark runtime.

## Components

- `src/lib.rs` owns the versioned Serde data models, exact-prefix alignment, fork mining, contrast checks, decision-fork semantic validation, and preference-pair conversion.
- `src/main.rs` is a thin Clap CLI with two commands: `mine` and `export`. It handles file I/O and reports errors without hiding library behavior.
- `fixtures/trajectories/` contains two complete attempts at the same task with a shared prefix, divergent actions, and verified opposite outcomes.
- `fixtures/forks/` contains decision forks that are structurally valid but semantically broken, used as negative CLI inputs.
- `tests/mining.rs` covers library behavior and deterministic serialization.
- `tests/fork_validation.rs` covers decision-fork semantic validation, one rejected case per rule.
- `tests/cli.rs` executes the real binary against the checked-in fixtures and checks malformed-input and broken-fork handling.
- `docs/FORMATS.md` is the normative description of the native JSON representations.

## Mining pipeline

```text
left trajectory JSON ─┐
                      ├─ parse + format/version validation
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
       one preference-pair JSONL record
```

No later steps influence alignment. This avoids skipping an earlier observation mismatch to manufacture a more attractive action fork.

## Fork validation

Decision-fork files may be hand-edited or produced outside `choicegraph mine`, so the loader does not trust them. `DecisionFork::validate` checks the version 1 semantic rules listed in [FORMATS.md](FORMATS.md#semantic-validation) in a fixed order and returns the first violation as a `ForkValidationError`. It runs in three places:

- `DecisionFork::from_json`, after the format and version checks, as `FormatError::InvalidDecisionFork`.
- `preference_pair`, after the existing verified-contrast check, as `ExportError::InvalidFork`. Forks that fail the contrast check still get `ExportError::RequiresVerifiedContrast`, and valid forks export exactly as before.
- `mine_pair`, on the fork it is about to return, as `MineError::InvalidFork`, so mining cannot write a fork that loading would reject.

## Determinism

Prefix length is determined only by exact step equality. Candidate ordering uses the trajectory ID with outcome status as a tie-breaker, and struct-based Serde serialization provides stable field order. Reversing the input arguments therefore produces identical fork bytes, including the final newline.

The scaffold `fork_id` is derived from the task ID and divergence index. It is deterministic but not a globally unique content hash; datasets that combine multiple pairs for one task need stronger identities before ingestion.

## Outcome trust boundary

Outcome verification happens upstream. Choicegraph requires `verified: true`, checks for one success and one failure, and preserves evidence, but it cannot prove that tests ran or that evidence is accurate. AgentBench is a possible future verifier, not a current dependency.

Hidden outcome labels remain in decision-fork JSON so exporters can construct preferences. They are omitted from preference JSONL. This separation is a data-flow convention, not a security control.

## Current limitations

- Exactly two trajectories and one fork per pair.
- Exact typed-text alignment only; no timestamp stripping, fuzzy matching, semantic alignment, or edit-distance recovery.
- Only the first mismatch is considered, and it must immediately be two actions.
- No multi-turn branch search, recovery-fork graph, batch manifest, or dataset deduplication.
- No independent outcome verifier, sandbox, agent runtime, model call, or training loop.
- No ATIF adapter or compatibility claim.
- No content-addressed fork IDs or collision detection across larger datasets.
- Output writes are direct file writes, not an atomic dataset publication pipeline.
