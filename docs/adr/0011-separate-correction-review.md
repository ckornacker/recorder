# 0011. Review corrections separately

**Accepted**

## Context

Writing notes and spotting later corrections favor different models. In the
[model comparison](../model-comparison.md), Gemma 4 E4B was the most reliable
writer and ran several times faster than Qwen3.5 9B. Asked only for
corrections, Qwen3.5 9B found every one in the sample, while Gemma 4 E4B found
none. Asking one model for corrections and a summary in the same pass found
at most half of them.

Wrong pairs remain a risk. On synthetic lists with similar but unrelated
items, Qwen3.5 9B found all 8 changes and also proposed 4 wrong pairs. A
stricter prompt found fewer changes with the same number of wrong pairs.

## Decision

Use Gemma 4 E4B for extraction and summaries in the default `recommended`
profile. For [multiple windows](0010-independent-note-windows.md), first
ask Qwen3.5 9B for correction pairs alone. Apply the existing Rust checks,
then give Gemma the remaining items. Validate its summary citations against
that smaller set. Each model gets its own [instruction](../../summary-prompt.md),
chat template and output schema.

A single window needs only the writer. If there are no merged items or they
exceed the consolidation budget, skip both steps and use the window results.
If the reviewer returns invalid output twice or fails to run after CPU
fallback, warn and pass every item to the writer. Cancellation still aborts
the job.

In [high-accuracy](0012-qwen4-high-accuracy.md), use Qwen4 35B-A3B for
both roles in separate calls. Keep a combined pass for `lightweight` and
every explicit notes model choice, including an override that matches the
default writer. Changing the recognizer alone leaves review settings intact.

Limit both IDs in a correction to the items supplied for that pass, and
summary citations to the evidence supplied to the writer. Keep the Rust
checks for section, timing and citations.

Wrong pairs remain possible even with valid IDs, so both modes keep every
accepted pair visible in **Changed during the meeting**, a heading translated
into the [notes language](0014-shared-languages.md). Show the earlier and later
items with their own citations, owners and deadlines. Record each pair before
filtering so a later correction cannot hide an intermediate version. Keep this
history out of the summary input.

## Consequences

With notes enabled, preparation and normal runs fetch and verify both
models for `recommended` (13.06 GB of weights including speech). The models
run sequentially. In `high-accuracy`, both roles share the same files.
An explicit `--summary-model` needs only that model.
