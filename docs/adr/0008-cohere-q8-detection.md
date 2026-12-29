# 0008. Use sensitive speech detection for full Cohere Q8

**Accepted**

## Context

Full Cohere Q8 uses the same Silero detector as [Cohere Nano](0007-nano-speech-detection.md).
We tested whether a lower threshold would also recover missing speech
with the larger recognizer.

## Decision

Use Silero's 0.05 threshold for full Cohere Transcribe 2 Q8. Keep
continuous diarization and the [same region settings as Nano](0015-cohere-context.md).
Leave F16 at the default 0.50 until tested separately.

## Consequences

The lower threshold [reduced word errors](../transcription-benchmarks.md#speech-detection-thresholds)
on all 17 MSU clips, mostly by recovering omitted words. Errors rose
slightly on NOTSOFAR and changed little on the German samples.
Overlapping German meetings remain untested.
