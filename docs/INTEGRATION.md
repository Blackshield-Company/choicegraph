# Future integrations

This document defines boundaries for future work. None of the integrations below is implemented in this scaffold, and no sibling repository is modified by Choicegraph.

## OpenShield trajectory ingestion

A future OpenShield adapter should translate completed parallel attempts into `choicegraph.trajectory` version 1 documents:

1. Preserve a stable OpenShield attempt identifier as `trajectory_id` and map the shared benchmark task to `task_id`.
2. Convert ordered events into observation/action steps without reordering them.
3. Define exactly how tool calls, tool results, reasoning text, timestamps, and metadata map to `content`.
4. Apply any normalization before mining and record it in the adapter; the native core intentionally compares exact step content.
5. Reject incomplete attempts or represent their outcome as unverified so they cannot enter preference exports.

The first adapter should ship conversion fixtures, including events that cannot be represented losslessly. A format-version bump or explicit sidecar may be needed to retain complete OpenShield provenance.

## AgentBench outcome verification

AgentBench is a prospective source of independent outcome labels:

1. Execute each attempt in the appropriate AgentBench task environment outside the mining library.
2. Convert the benchmark result into `success` or `failure` only under a documented rubric.
3. Set `verified: true` only when the benchmark run completed and the result is trustworthy.
4. Store a concise result summary in `evidence`; retain detailed logs and run identifiers in the surrounding dataset manifest.
5. Keep failed, cancelled, or indeterminate verification runs out of contrastive mining.

Choicegraph currently checks only the resulting label. It does not invoke AgentBench or validate benchmark evidence itself.

## Stressforge recovery-fork scenarios

Stressforge can supply future scenarios where an agent must recover after a fault rather than merely choose an initial implementation:

- Start attempts from the same fault context and exact shared prefix.
- Capture divergent recovery actions as candidates.
- Verify that one branch restores expected behavior while the contrasting branch remains broken or regresses.
- Preserve the fault and recovery evidence in hidden outcomes for preference construction.

The current pairwise miner can accept such data only when it already fits version 1's first-action-divergence rules. Rich recovery graphs, multiple forks per trajectory, and recovery-specific metadata require future format and mining work.

## ATIF adapter

ATIF support is a planned adapter, not a current feature. Choicegraph does **not** claim full ATIF compatibility.

A future adapter should:

1. State the exact ATIF version and profile it supports.
2. Provide an explicit, tested mapping between ATIF trajectory events/outcomes and native Choicegraph steps/outcomes.
3. Preserve unmapped metadata or report it as a loss instead of silently dropping it.
4. Include bidirectional conformance fixtures where the mapping is intended to be lossless.
5. Validate native output with the same format/version and decision-fork semantic checks used by the CLI.
6. Describe compatibility narrowly, based only on passing tests.

The native `choicegraph.trajectory` and `choicegraph.decision-fork` formats remain the stable boundary for the deterministic core while interoperability is developed.
