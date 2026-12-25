# 0006. Link structured notes to transcript turns

**Accepted**

## Context

A fluent summary can invent a deadline or assign a task to the person who
asked a question. Readers need to check claims against the actual conversation.

## Decision

Give each turn a stable ID within the [merged transcript](0002-separate-tracks.md).
The [prompt](../../summary-prompt.md) and [schema](../../notes.schema.json)
require structured claims with evidence IDs. [Rust validation](../../src/notes.rs)
checks the output language, citations and speaker references.

A first-person commitment needs a quote matching a single cited turn with a
known speaker and no flagged overlap. [How to recognize one](0014-shared-languages.md)
depends on the language. Leave uncertain owners unassigned. Remove due phrases
that are absent from the cited turns or cut short, such as "Friday" from "the
Friday after next". The [Markdown renderer](../../src/markdown.rs)
builds the evidence links. The front matter of the notes gives the relative
path to the transcript, including the meeting folder, so that a summary read
elsewhere still identifies its meeting. Use plain timestamps and omit the
front matter when the transcript export is disabled.

In generated text, replace a standalone lowercase speaker ID with the
participant's display name in the notes language. Leave it alone if the
speaker was absent or any cited turn contains the ID as a word, ignoring
case. This protects spoken names such as `s3`. Escape the result once
and leave the transcript unchanged.

Validate each window against its own turns, including
the overlap. Check task owners against the speakers of the whole meeting,
because others can assign a task to someone who is silent in that window.
[Merge the validated items in Rust](0010-independent-note-windows.md).

Keep named fields for each turn. A more compact array format lost a question
and added an unsupported task in tests with a small writer.

## Consequences

Conservative checks can leave some owners blank. A valid link proves a turn
exists. Readers still need to decide whether it supports the claim. Prompt,
schema and Rust types must evolve together.
