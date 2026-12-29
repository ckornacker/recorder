# 0007. Tune speech detection for Cohere Nano

**Accepted**

## Context

At its default threshold of 0.50, Silero sometimes discarded whole passages
before recognition. In one English MSU clip, the first recognized word
arrived 25 seconds into the recording. Adding padding cannot recover a
region the detector has already discarded.

## Decision

Use a [Silero threshold of 0.05](../../src/speech.rs) for Cohere Nano Q8.
Keep native timestamps and whole-track diarization. [ADR 0008](0008-cohere-q8-detection.md)
extends the threshold to full Q8. [ADR 0015](0015-cohere-context.md)
covers region length and padding.

## Consequences

In the [threshold comparison](../transcription-benchmarks.md#speech-detection-thresholds),
Nano recovered more speech on MSU and finished a NOTSOFAR meeting that
previously hit the output limit. We accepted a small increase in word
errors on the other NOTSOFAR meetings to reduce the risk of losing whole
passages.
