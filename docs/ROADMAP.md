# Roadmap

Choicegraph is an experimental scaffold. The roadmap prioritizes trustworthy data lineage before scale or training features.

## Current tracer bullet

- [x] Versioned native trajectory and decision-fork JSON.
- [x] Deterministic pairwise and N-way exact-prefix alignment.
- [x] First action/action divergence extraction.
- [x] Verified contrasting-outcome requirements and hidden-label preservation.
- [x] Preference-pair JSONL, chat/DPO-style JSONL, and flat CSV exports with golden fixtures.
- [x] Local fixtures, unit/integration tests, and CLI verification.

## Next: ingestion and verification

- [x] Add a bounded generic JSONL-to-native trajectory converter with deterministic output and explicit per-line loss reporting.
- [x] Add a separately documented generic chat-transcript adapter with tool-call/result roles and the same bounds and loss reporting; no external-format compatibility is claimed.
- [x] Add standalone content-free validation for trajectory, fork, and preference-pair documents/JSONL, BOM/CRLF tolerance, and Unix hard-link collision checks.
- Define an OpenShield ingestion adapter outside the core miner, with explicit field mappings and loss reporting.
- Add AgentBench-backed outcome verification so `verified` and `evidence` come from reproducible benchmark results.
- [x] Add batch directory/manifest mining, stable source references, and validation reports.
- [x] Add fork deduplication without replacing the required task/divergence fork IDs.
- [x] Publish each dataset output by synchronized temporary-file-then-rename writes, reject symlink destinations, and document that report/dataset pairs are not multi-file atomic.
- [x] Add dataset inspection, quality summaries, and label-leakage checks.

## Then: richer forks

- [x] Support N-way attempts and more than two contrasting candidates.
- Add configurable normalization before alignment without weakening provenance.
- Mine multiple decision points and recovery forks from long trajectories.
- Use Stressforge scenarios to test recovery choices, not just initial success/failure choices.
- Evaluate whether observation mismatches can be aligned safely instead of always rejecting them.

## Later: interoperability and evaluation

- Build a versioned ATIF adapter with conformance fixtures and an explicit compatibility statement limited to what passes.
- Evaluate exported preferences with external tooling; keep model calls and training outside the deterministic mining core.
- Version format migrations and preserve backward-compatible readers where practical.

## Explicit non-goals for the scaffold

- Claiming full ATIF compatibility without an implemented, tested adapter.
- Treating a producer's `verified` flag as independent proof.
- Training models or contacting model providers in the local core.
- Implementing sibling-repository integrations inside Choicegraph.
