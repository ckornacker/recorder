# 0014. Support the languages shared by all models

**Accepted**

## Context

A language is only useful if speech recognition, notes and task owners all work
in it. Cohere Transcribe 2 has the shortest list, with 14 languages. Whisper
covers all of them. Qwen3.5 and Gemma 4 advertise broader support without
listing every language.

Rules for German and English do not carry over. There, a commitment needs "I" or
"ich". Italian and Polish use "i" for other words, and many languages drop the
pronoun. Chinese and Japanese put no spaces between words.

## Decision

Offer [Cohere's 14 languages](../../src/language.rs) for speech, notes and
export labels in every profile. The CLI lists them for the GNOME preferences.

If the spoken language is not selected, ask the writer to label up to 20 turns
and use the language with the most text. Take neighboring turns in pairs, so
that both sides of a conversation count. The spoken language decides how to
recognize task owners, even if the notes use another one. Notes follow it by
default. If detection fails, warn and write automatic notes in English. When the
extraction chose the language itself, Gemma labeled notes as Arabic but wrote
them in English.

In German and English, an owner needs "I" or "ich" in the quote, or their name
if the quote does not say "we" or "wir". Other languages often omit the pronoun.
There, the model's owner must speak the quote or be named in it, and the writer
labels the quote as first, second or third person, or unclear. A speaker needs
the first person. A named participant is only the recipient if it is the first
person. Leave the task unassigned if neither fits.

Each question goes out in [one request](../../summary-prompt.md) with a letter
per statement, and the answers come back under a key such as `persons`. These
small models depend on such details. Without letters, Qwen3.5 4B confused the
order of the answers. Without the key, Gemma named the wrong languages. Asking
about owners during extraction, or about a specific person, also failed.

[Match quotes](../../src/text.rs) by character in Chinese, Japanese and Korean.
Reject a deadline that leaves out part of the date, such as "一月" from "十一月".

## Evidence

Cohere Nano transcribed one [FLEURS](https://huggingface.co/datasets/google/fleurs)
clip in every language except English with 0 to 14% errors, counting characters
in Chinese, Japanese and Korean. Whisper Turbo made 0 to 21% errors in the five
languages tested: Arabic, Chinese, Japanese, Korean and Polish.

Gemma 4 E4B and Qwen3.5 4B wrote notes for a scripted six-turn meeting in each
language. One participant accepts a task and another reports a task of an absent
colleague. All notes were in the right language, and the colleague's task always
stayed unassigned. The accepted task went to the right person every time, except
that Qwen missed it in Japanese. Both also chose the main language in five more
German and English meetings, with jargon, a greeting in the other language or
only two turns.

In a second scripted meeting, one participant sends documents to Lea and says
that Lea will call a customer. Neither model credited a wrong person in any
language. In the 12 languages that need confirmation, the sender kept the task
in 10 with Gemma and 11 with Qwen. Lea got the call in 6 of all 14 languages
with Gemma and 10 with Qwen. The other tasks were missed or stayed unassigned.

Asked directly about 160 statements in 12 languages, Gemma judged 156 correctly
and Qwen 158. Neither mistook another person's task for a commitment. Some of
these statements were also used to choose the wording.

## Consequences

Detecting the spoken language adds one short model call per meeting, and
confirming owners one per notes window with such tasks. Each took about four to
eight seconds with a 4 GB GPU. Tasks can stay unassigned, especially those given
to someone by name.

These are small samples. Overlapping speech, longer meetings and late
corrections remain untested outside German and English, and Qwen4 35B-A3B in
every language. Native speakers have not reviewed the export labels.

Whisper returns whole phrases for Chinese and Japanese, so speaker changes are
less precise than with Cohere.
