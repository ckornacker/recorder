# 0010. Extract notes from independent windows

**Accepted**

## Context

Longer meetings exceed the writer's context and must be split into windows.
Passing the previous notes along and asking the writer to update them loses
earlier content. In a synthetic 20-minute meeting with ten decisions and ten
tasks across three windows, Qwen3.5 4B kept only the three decisions and
three tasks from the last window. The output was valid, so nothing indicated
the loss.

Extracting each window independently and merging the results in code kept
all ten decisions and tasks with the correct owners and deadlines, using
the same 4B model. This introduces two new risks. A decision can be corrected
in a later window, and a single citation outside the window would reject an
otherwise correct result.

## Decision

Write all notes of a meeting in one language. Use the requested notes language,
then the spoken one. If the spoken language is not selected, let the writer
[detect it](0014-shared-languages.md) before extraction.

Keep the [single-window prompt and schema](../../summary-prompt.md) for
independent extraction. Repeat the last two turns for context. Split long
turns on Unicode boundaries and keep their original IDs. If the overlap
would leave no room for the next row, repeat only the last row of each
turn. For multi-window meetings, bound each escaped row to a third of the
window budget so new text always fits.

Derive the decoder schema from the [general schema](../../notes.schema.json)
for each window. Enumerate the visible turn IDs for claim and task
evidence, including the overlap and listing each split turn only once.
[Validate and ground](0006-evidence-linked-notes.md) each result against
its window. For multiple windows, order the merged items in each section by
their last cited turn. Collapse repeated wording with the same evidence only when
task owners and deadlines also agree. Distinct tasks can cite the same turn.

Give the merged items local IDs. Keep `owner_quote` in the merged notes
but omit it from the input because Rust has already checked the owner
against the cited turns. Rust accepts a pair only if both IDs in a
proposed correction or cancellation exist in the same section and the
earliest replacement citation follows the last citation of the old item.

With `lightweight` or an explicit notes model, ask for up to four summary
claims and any correction pairs in one pass. The `recommended` and
`high-accuracy` profiles [review corrections separately](0011-separate-correction-review.md).
The writer then sees only the remaining items and must cite their evidence.
In either mode, restrict correction IDs to the supplied items and summary
citations to their evidence. Rebuild the allowed citations after separate
review.

If no window has a decision, task or question, skip consolidation and select
up to four points from the window summaries. The writer would have nothing to
cite, and an empty summary would hide valid results.

In both modes, save both versions of each accepted pair before filtering
the main lists. Unrelated items can pass the checks, so keep each change
visible after the open questions with evidence for both versions, including
every step in a chain.

Keep the 10,000-token extraction budget. The shorter consolidation prompt
allows 13,000 bytes of escaped JSON at one token per byte. With up to
2,304 generated tokens, that leaves 1,080 of the 16,384 context tokens
for instructions and the chat template.

If the merged input exceeds 13,000 escaped bytes, skip all consolidation
calls. Warn, keep every item and select up to four supported points across
the window results. If the writer's final output fails validation twice,
use the same fallback over the remaining items after any separate review.

## Consequences

Consolidation takes extra time only on longer meetings. Similar items and
superseded decisions may remain, especially when consolidation is skipped.
Readers still need to check the evidence.

After two invalid results for one window, warn and mark its range at the
top of the notes. For both extraction and consolidation, report the last
validation error without exposing meeting text. Fail if no window succeeds.
Cancellation and writer process errors still stop processing. Reviewer
failure leaves all items available to the writer. A skipped window or
a track without recognized speech triggers
[audio retention](0003-recoverable-exports.md) even when the exports succeed.
