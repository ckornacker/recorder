# 0010. Extract notes from independent windows

**Accepted**

## Context

Long meetings can exceed the writer's context. Updating the same notes
after each window can silently discard earlier items. In a synthetic
20-minute meeting, Qwen3.5 4B kept only the three decisions and three
tasks from the last of three windows. Independent extraction preserved
all ten decisions and all ten tasks with the correct owners and deadlines.

## Decision

Choose [one notes language](0014-shared-languages.md) for the meeting.
Use the [same extraction prompt](../../summary-prompt.md) for each
[window](../../src/notes/windows.rs). Carry over the last two turns for
context and preserve turn IDs even when a long turn spans windows.
[Validate each result](0006-evidence-linked-notes.md) against the turns
the writer could see.

[Merge the results in Rust](../../src/notes/merge.rs) and order each
section by the last cited turn. Collapse repeats only when wording and
evidence match. Tasks must also agree on owner and deadline because a
single turn can assign several tasks.

For multiple windows, [check for later corrections](0011-separate-correction-review.md)
and write a summary using only evidence from the supplied items.
If the merged list is empty or too large, or the final output fails
validation, keep the available items and draw on the window summaries.

## Consequences

Independent extraction preserves earlier items even if consolidation
fails. Similar items and superseded decisions may remain, especially
when the writer cannot review the whole list.

If a window produces no valid notes, warn, mark its time range in the
export and [keep the audio](0003-recoverable-exports.md). Fail if no
window succeeds. Cancellation and writer process errors still stop the job.
