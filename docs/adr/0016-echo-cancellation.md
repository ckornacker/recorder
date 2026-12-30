# 0016. Offer acoustic echo cancellation with Sonora

**Accepted**

## Context

When a microphone picks up remote voices from loudspeakers, the transcript
can attribute a second copy of their words to someone in the room.
Removing repeated text could also erase genuine replies.

## Decision

Offer `--echo-cancellation` for [paired audio](0002-separate-tracks.md).
[Sonora](https://github.com/dignifiedquire/sonora) implements WebRTC
acoustic echo cancellation in Rust. It works independently of the capture
backend and needs no separate C++ build.

Use playback as the reference to [process a temporary copy](../../src/echo.rs)
of the microphone track before transcription. Keep the tracks aligned
and transcribe them separately.

## Consequences

In [tests](../transcription-benchmarks.md#echo-cancellation), Sonora
removed duplicate speech but also suppressed a genuine reply when voices
overlapped. Leave it off by default and [keep both originals](0003-recoverable-exports.md)
so users can retry with the unprocessed microphone track.
