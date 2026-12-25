# 0008. Use sensitive speech detection for full Cohere Q8

**Accepted**

## Context

At its default threshold, Silero sometimes discarded whole passages before
[Cohere Nano](0007-nano-speech-detection.md) could recognize them. Full Cohere
Q8 uses the same detector.

## Decision

Use Silero's 0.05 threshold for full Cohere Transcribe 2 Q8, including
`--asr-model cohere2`. Keep the 25-second speech limit and continuous
diarization. Leave F16 (`cohere2-f16`) at 0.50 until tested separately.

## Evidence

We repeated [the Nano experiment](0007-nano-speech-detection.md) with full
Q8 in speech.cpp v0.20.0. All files completed at both thresholds. The
table gives pooled word errors divided by reference words.

| Sample | Words | 0.50 | 0.05 |
|---|---:|---:|---:|
| 17 English MSU clips | 11,352 | 45.28% | 34.72% |
| 5 English NOTSOFAR meetings | 6,890 | 29.54% | 30.00% |
| 19 German parliamentary speeches | 3,035 | 5.07% | 4.98% |
| 4 German VERBMOBIL scheduling excerpts | 459 | 8.50% | 8.06% |

MSU used explicit English and includes three clips that informed the original
threshold selection. All 17 clips improved. Using the same Nemotron intervals,
speaker-attributed word error dropped from 59.13% to 53.73%. The other sets
used automatic language detection and measured recognition only.

## Consequences

MSU had 1,199 fewer word errors, largely from fewer deletions.
NOTSOFAR had 32 more errors. The German sets had
five fewer errors together. Overlapping German meetings remain untested.
