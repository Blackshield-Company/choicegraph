# Getting started

Choicegraph runs locally and does not call models or external services. Build it from the repository root:

```sh
cargo build --locked
```

## Convert, mine, inspect, and export

Convert the bounded generic JSONL fixture into native trajectory JSONL:

```sh
target/debug/choicegraph convert \
  fixtures/logs/minimal.jsonl \
  --output target/getting-started-trajectories.jsonl \
  --report target/getting-started-conversion.json
target/debug/choicegraph validate \
  target/getting-started-trajectories.jsonl \
  --kind trajectories --jsonl
```

The conversion report records one-based input lines for rejected records. Valid records are still written, but any loss makes `convert` exit 1 after publishing the report and output. This checked-in fixture has no losses.

Mine the converted attempts directly:

```sh
target/debug/choicegraph mine \
  --jsonl target/getting-started-trajectories.jsonl \
  --output target/getting-started-forks.jsonl \
  --report target/getting-started-mining.json
```

Inspect the fork dataset with the checked-in matching preference export:

```sh
target/debug/choicegraph inspect \
  target/getting-started-forks.jsonl \
  fixtures/exports/empty-input-preference.jsonl \
  --output target/getting-started-inspection.json
```

Export the mined fork and validate the resulting preference-pair JSONL:

```sh
target/debug/choicegraph export \
  --dataset target/getting-started-forks.jsonl \
  --output target/getting-started-pairs.jsonl
target/debug/choicegraph validate \
  target/getting-started-pairs.jsonl \
  --kind pairs --jsonl
target/debug/choicegraph inspect \
  target/getting-started-forks.jsonl \
  target/getting-started-pairs.jsonl \
  --output target/getting-started-final-inspection.json
```

The inspection report includes per-task fork and candidate-attempt counts, success/failure balance, and shortest/longest/total shared-prefix steps. Candidate counts cover all decoded forks, including forks counted as invalid; structural JSON errors prevent inspection instead.

## Convert the generic chat transcript shape

The second adapter accepts the documented local chat-transcript shape with `user`, `assistant`, `tool_call`, and `tool_result` messages:

```sh
target/debug/choicegraph convert \
  fixtures/logs/chat-minimal.jsonl \
  --input-format chat \
  --output target/getting-started-chat-trajectories.jsonl \
  --report target/getting-started-chat-conversion.json
```

It has the same bounds, canonical native output, duplicate handling, and content-free per-line loss report as generic conversion. It does not claim compatibility with an external chat or agent-log format. Role mapping and exact schemas are in [FORMATS.md](FORMATS.md).

## Validate single documents

Omit `--jsonl` for one JSON document:

```sh
target/debug/choicegraph validate \
  fixtures/trajectories/empty-input-success.json \
  --kind trajectories
target/debug/choicegraph validate \
  fixtures/forks/swapped-candidates.json \
  --kind forks
```

`validate` reads at most 16 MiB, accepts one leading UTF-8 BOM and CRLF line endings, reports each invalid JSONL line as `PATH:LINE: ERROR`, and exits 1 if any record fails. Parser and semantic errors do not quote record contents. Empty JSONL input is an error. Usage errors exit 2.

All native JSON and JSONL readers tolerate one document-leading UTF-8 BOM and CRLF. Converted output is canonical LF-only JSONL without a BOM. On Unix, input/output/report collision checks compare device and inode numbers as well as canonical paths, so distinct hard-link names cannot bypass collision refusal.
