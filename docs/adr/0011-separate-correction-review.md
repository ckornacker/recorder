# 0011. Review corrections separately

**Accepted**

## Context

Writing notes and spotting later corrections favor different models.
Gemma 4 E4B wrote notes faster than Qwen3.5 9B. In a
[test of late corrections](../model-comparison.md#late-corrections),
Qwen found every change when asked to focus on corrections alone.
Gemma missed them all. When asked for a summary in the same pass,
neither model found more than half.

## Decision

For [multi-window meetings](0010-independent-note-windows.md), the
`recommended` profile uses Gemma 4 E4B to extract notes. Qwen3.5 9B
reviews the merged items for corrections before Gemma summarizes the
remaining items. If review fails, warn and give Gemma the full list.

[High Accuracy](0012-qwen4-high-accuracy.md) uses Qwen4 35B-A3B for
both roles in separate calls. The `lightweight` profile and any explicit
`--summary-model` use a combined pass. Changing the recognizer alone
leaves review settings intact.

In both modes, [accept a correction](../../src/notes/merge.rs) only
when both items belong to the same section and all evidence for the
replacement follows the original evidence.

## Consequences

Separate review adds a model call. The default profile downloads two
notes models and runs them sequentially. A single window needs no review.

Even a valid pair can link unrelated items. Keep both versions and their
citations in **Changed during the meeting**, including intermediate
versions when an item changes more than once.
