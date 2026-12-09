# Data formats

Choicegraph currently has two versioned JSON document formats and one simple JSONL export. Format identifiers and integer versions are mandatory. Version `1` readers reject unknown fields, malformed enum values, other format identifiers, and other versions.

All JSON is UTF-8. Decision-fork output is deterministic pretty JSON followed by one newline. Preference output is one compact JSON object followed by one newline.

## `choicegraph.trajectory` version 1

A trajectory records one attempt at one task.

| Field | Type | Meaning |
| --- | --- | --- |
| `format` | string | Exactly `choicegraph.trajectory`. |
| `version` | integer | Exactly `1`. |
| `task_id` | string | Stable task identity. Both attempts must match exactly. |
| `trajectory_id` | string | Attempt identity used for provenance and canonical ordering. |
| `steps` | array of steps | Ordered observations and actions. |
| `outcome` | object | Final status, verification label, and evidence. |

Each step has:

| Field | Type | Meaning |
| --- | --- | --- |
| `kind` | string | `observation` or `action`. |
| `content` | string | Exact text used for alignment and candidate preservation. |

Each outcome has:

| Field | Type | Meaning |
| --- | --- | --- |
| `status` | string | `success` or `failure`. |
| `verified` | boolean | Both inputs must set this to `true`. |
| `evidence` | string | Producer-supplied verification summary, preserved in hidden fork labels. |

Choicegraph does not execute or validate the evidence. An ingestion adapter must set `verified` only after its own verification process succeeds.

The checked-in [`empty-input-success.json`](../fixtures/trajectories/empty-input-success.json) and [`empty-input-failure.json`](../fixtures/trajectories/empty-input-failure.json) files are complete examples.

## `choicegraph.decision-fork` version 1

A decision fork captures the first meaningful choice where two attempts separate.

| Field | Type | Meaning |
| --- | --- | --- |
| `format` | string | Exactly `choicegraph.decision-fork`. |
| `version` | integer | Exactly `1`. |
| `task_id` | string | Shared task identity. |
| `fork_id` | string | Deterministic scaffold ID in the form `<task_id>@<divergence_index>`. |
| `divergence_index` | integer | Zero-based index of the candidate actions in the original aligned trajectories. |
| `shared_prefix` | array of steps | Exact steps before divergence; its length equals `divergence_index`. |
| `candidates` | array | Exactly two candidate records in canonical order. |

Each candidate contains `trajectory_id`, `action`, and `hidden_outcome`. `action` is the exact content of that trajectory's action at `divergence_index`. `hidden_outcome` retains the complete outcome object (`status`, `verified`, and `evidence`) used to construct preferences.

**Hidden means excluded from the preference JSONL, not encrypted or access-controlled.** Keep decision-fork files out of evaluation prompts and any other context visible to an agent whose judgment is being measured.

## Preference-pair JSONL

`choicegraph export` writes one object per input fork. The current CLI reads one fork and therefore writes one line:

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

The export intentionally has no candidate outcome objects or evidence labels. It is a minimal local data interchange format, not a claim of compatibility with a particular trainer.

## Alignment and acceptance rules

For two trajectories, Choicegraph applies these rules in order:

1. The `task_id` values must match.
2. Both outcomes must be verified and have contrasting statuses.
3. Steps are compared by position using exact `kind` and `content` equality; no fuzzy or semantic matching is performed.
4. At least one complete step must be shared.
5. Both trajectories must have a step at the first mismatch.
6. Both mismatching steps must be actions. An observation mismatch is not a decision fork.
7. Candidate records are canonically ordered, making output independent of CLI argument order.

Identical branches, a branch that ends before an action divergence, a missing common prefix, or an unverified/non-contrasting pair produces an error instead of a fork.

## ATIF status

There is no ATIF adapter in version 1 and no full ATIF compatibility claim. A future adapter should explicitly map ATIF records to this native format and back where lossless, with conformance fixtures documenting any discarded metadata. See [INTEGRATION.md](INTEGRATION.md).
