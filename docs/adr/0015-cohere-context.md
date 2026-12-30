# 0015. Keep more context around speech for Cohere Q8

**Accepted**

## Context

Short regions can split continuous speech and leave the recognizer
too little context. In [synthetic tests](../transcription-benchmarks.md#speech-region-length-and-padding),
a longer region reduced errors on Nano. Full Q8 improved when we also
increased the padding.

## Decision

Allow up to 35 seconds per region with 600 ms of padding for
[Cohere Nano](0007-nano-speech-detection.md) and [full Q8](0008-cohere-q8-detection.md).
Keep Silero's 0.05 threshold so it can still skip silence. Leave F16
and Whisper unchanged.

## Consequences

Longer regions can use more memory or exhaust the output budget. If
that limit is reached, discard the partial transcript and retry once on
the same device with the previous 25-second cap and 300 ms of padding.

The tuning samples were small and synthetic. Some languages regressed
on the short checks.
