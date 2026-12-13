<p align="center"><img src=".github/assets/banner.png" alt="Choicegraph banner" width="100%"></p>

# Choicegraph

Choicegraph is an experimental, local-only Rust CLI and library for mining **verified decision forks** from parallel agent trajectories. It finds the first point where attempts at the same task choose different actions and turns that point into evaluation data or preference pairs.

> **Experimental status:** this is a small scaffold, not a complete training platform. It supports pairwise and N-way exact-step alignment only. It does not call models, run benchmarks, train models, or provide ATIF compatibility.

## What works

- Reads the versioned `choicegraph.trajectory` JSON format and converts bounded, generic or generic-chat JSONL log shapes into native trajectory JSONL with explicit per-line loss reports. `mine --jsonl` reads that JSONL directly. Native readers accept one leading UTF-8 BOM and CRLF input.
- Requires at least two attempts at the same task with an exact shared prefix.
- Requires all outcomes to be verified, with at least one success and one failure.
- Extracts the first action-to-action divergence into versioned `choicegraph.decision-fork` JSON.
- Preserves both candidate actions and their hidden outcome labels in the fork file.
- Exports preference-pair JSONL, chat/DPO-style JSONL, or flat CSV with successful `chosen` and failed `rejected` actions; N-way forks emit every success/failure combination (up to 256 pairs per fork from at most 64 candidates) and omit outcome labels. Dataset exports are sorted by `fork_id` and deduplicated.
- Produces deterministic output regardless of trajectory argument order.
- Batch-mines directory or JSON-manifest inputs grouped by `task_id`, with stable source references and per-file validation reports.
- Deduplicates identical forks and rejects conflicting definitions that reuse a `fork_id`; dataset replacement uses an atomic rename after flushing a temporary file.
- Inspects per-task fork/attempt counts, outcome balance, shared-prefix statistics, divergence depths, outcome verification, preference schemas, and hidden-label leakage.
- Validates trajectory, fork, and preference-pair documents or JSONL with content-free per-line errors; `mine` error text is also content-free.
- Rejects canonical-path and Unix hard-link/same-file collisions between inputs, outputs, and reports.
- Rejects malformed input, missing common prefixes, non-action divergences, unverified outcomes, matching outcomes, and branches that never diverge.

“Verified” is an input guarantee: Choicegraph checks the label and preserves its evidence, but does not independently execute the claimed verification. See [the format documentation](docs/FORMATS.md).

## Mine the included fixtures

From the repository root:

```sh
cargo run -- mine \
  fixtures/trajectories/empty-input-success.json \
  fixtures/trajectories/empty-input-failure.json \
  --output target/example-fork.json
```

Export the resulting fork as preference-pair JSONL:

```sh
cargo run --locked -- export target/example-fork.json --output target/example-pair.jsonl
```

Export the same fork as chat/DPO-style JSONL and a flat CSV summary:

```sh
cargo run --locked -- export target/example-fork.json --format chat --output target/example-chat.jsonl
cargo run --locked -- export target/example-fork.json --format csv --output target/example-summary.csv
```

The two fixtures describe attempts at the same parser task. They share three steps, diverge at zero-based step index `3`, and include verified contrasting outcomes. The fork JSON contains hidden labels for data generation; do not expose that file to an agent being evaluated. The preference JSONL contains only the shared prefix and chosen/rejected actions.

Batch-mine the same attempts through a manifest. Paths in a manifest are relative to the manifest file:

```sh
cargo run -- mine \
  --manifest fixtures/manifests/empty-input.json \
  --output target/example-forks.jsonl \
  --report target/example-report.json
```

For a directory, use `mine --directory DIRECTORY --output FORKS.jsonl`. Direct child `.json` files are loaded in sorted file-name order; other files are ignored. Each task must have at least two attempts. Batch output is decision-fork JSONL, and the report lists every file, mining errors, attempts omitted by deterministic pairwise fallback, and source paths for each fork. Valid forks are still written when other files fail, and the command exits with code 1 after writing the report.

Export every fork in the batch dataset in canonical `fork_id` order:

```sh
cargo run --locked -- export --dataset target/example-forks.jsonl --format chat --output target/example-batch-chat.jsonl
```

Inspect the batch dataset and the preference export together:

```sh
cargo run -- inspect \
  target/example-forks.jsonl \
  target/example-pair.jsonl \
  --output target/example-inspection.json
```

Inspection exits with code 1 after writing its report if it finds semantically invalid forks, hidden outcome fields, or hidden evidence in the preference export.

Convert the included generic JSONL log into canonical native trajectory JSONL and a loss report:

```sh
cargo run --locked -- convert \
  fixtures/logs/minimal.jsonl \
  --output target/example-trajectories.jsonl \
  --report target/example-conversion.json
```

The converter accepts only the generic shapes in [FORMATS.md](docs/FORMATS.md); it does not claim compatibility with external log formats. Invalid records are listed by input line, valid records are still written, and any rejected record makes the command exit with code 1. Mine the converted output directly with `choicegraph mine --jsonl OUTPUT.jsonl --output FORKS.jsonl`. Each JSONL line is validated like a single trajectory document and is reported as `FILE.jsonl:LINE`. Output includes outcomes and evidence and is not a training export.

Select the second, documented chat-transcript adapter with `convert --input-format chat`. Its `user` and `tool_result` messages become observations; `assistant` and `tool_call` messages become actions. It uses the same bounds, canonical output, duplicate rejection, and content-free loss reporting.

Use `validate INPUT --kind trajectories|forks|pairs [--jsonl]` to check formats without mining or exporting. JSONL failures are reported independently as `PATH:LINE: ERROR` and produce exit 1 without quoting record contents. See [docs/GETTING-STARTED.md](docs/GETTING-STARTED.md) for an executed convert → mine → inspect → export workflow.

## Library

The crate exposes trajectory and fork models, `common_prefix`, `mine_pair`, `mine_trajectories`, `mine_batch`, bounded generic-log conversion, preference conversion, inspection, deduplication, and deterministic JSONL serialization. The CLI in `src/main.rs` is a thin wrapper around this library.

## Development checks

```sh
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked --all
```

Fixtures and integration tests are local and hermetic. No network service, model provider, or training backend is used.

## Documentation

- [Getting started: convert → mine → inspect → export](docs/GETTING-STARTED.md)
- [Trajectory, decision-fork, and preference formats](docs/FORMATS.md)
- [Architecture and current limitations](docs/ARCHITECTURE.md)
- [Roadmap](docs/ROADMAP.md)
- [Future OpenShield, AgentBench, Stressforge, and ATIF integrations](docs/INTEGRATION.md)

ATIF ingestion/export is a future adapter only; Choicegraph does not claim full ATIF compatibility.

## Support Blackshield

If this experiment is useful, you can [support Blackshield](https://buymeacoffee.com/synthalorian).

## License

Apache-2.0. See [LICENSE](LICENSE).
