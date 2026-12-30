# 0006. Link structured notes to transcript turns

**Accepted**

## Context

A fluent summary can invent a deadline or assign a task to the person who
asked a question. Readers need to check claims against the conversation.

## Decision

Give each turn a stable ID within the [merged transcript](0002-separate-tracks.md).
The [prompt](../../summary-prompt.md) and [schema](../../notes.schema.json)
require each claim to cite its supporting turns. Keep named fields for turns.
A compact array format lost a question and added an unsupported task in tests
with a small writer.

[Validate](../../src/notes.rs) citations against the turns visible in each
[window](0010-independent-note-windows.md). Check owners against all meeting
participants because a task can be assigned to someone silent in that window.

A [first-person commitment](0014-shared-languages.md) needs a quote matching
one cited turn with a known speaker and no flagged overlap. Leave uncertain
owners unassigned. Keep a deadline only if the cited turns contain the full
phrase. For example, “Friday” loses part of “the Friday after next”.

[Link each citation](../../src/markdown.rs) to its transcript turn. Use
plain timestamps when transcript export is disabled.

## Consequences

A valid citation identifies a turn. Readers still need to decide whether
it supports the claim. The prompt, schema and Rust types must evolve together.
