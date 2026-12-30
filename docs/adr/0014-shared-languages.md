# 0014. Support the languages shared by all models

**Accepted**

## Context

Recorder needs to support each language across speech recognition,
notes and task attribution. Cohere Transcribe 2 has the shortest list
of supported speech languages. Whisper covers all 14.

An English or German first-person commitment usually includes “I” or
“ich”. Other languages can omit the pronoun, and “i” has unrelated
meanings in Italian and Polish. Word boundaries also vary across scripts.

## Decision

Offer [the same 14 languages](../../src/language.rs) for speech, notes
and export labels in every profile. With `--language auto`, ask the writer
to label a sample of turns before extraction. Choose the language with
the most text. Notes follow it unless the user selects another language.
If detection fails, warn and use English for automatic notes.

Use the spoken language to [check task owners](../../src/notes.rs),
even when the notes use another language. In English and German, check
the quote for a first-person commitment or an assignment by name.
In the other languages, ask the writer to identify the grammatical
person of the commitment. A first-person statement supports the speaker
as owner. In “I’ll send the documents to Lea”, the speaker owns the
task and Lea receives the documents.

[Match quotes by character](../../src/text.rs) in Chinese, Japanese
and Korean. Check the full deadline so that “十一月” (November) cannot
be shortened to “一月” (January).

## Consequences

Automatic detection adds a model call per meeting. Confirming owners
adds a call per window with tasks that need it. In
[short tests](../model-comparison.md#language-and-task-ownership),
Gemma and Qwen3.5 sometimes missed tasks assigned by name or left them unassigned.
Whisper also returns whole phrases for Chinese and Japanese, making
speaker changes harder to locate.

Outside German and English, overlapping speech, long meetings and late
corrections remain untested. Qwen4 has yet to be evaluated in any
language. Native speakers have not reviewed the export labels.
