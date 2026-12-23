# 0002. Capture the microphone and playback separately

**Accepted**

## Context

Mixing both sources before transcription discards the identity of the headset
user. A local interruption can also mask the other side of a call.

## Decision

[PipeWire capture](../../src/pipewire.rs) writes two aligned mono tracks.
[Transcribe](../../src/speech.rs) them separately. Reserve speaker 0 for a
personal microphone. For a [shared microphone](0013-shared-microphone.md),
identify speakers on both tracks. Diarize playback as one continuous
track so speaker numbers can survive pauses. For an existing mixed
recording, diarize the whole file and reserve no voice for the local user.

Merge turns by start time, keep simultaneous utterances and assign final
[evidence IDs](0006-evidence-linked-notes.md) after the merge.

## Consequences

Both sides of an interruption can survive. Capture uses about 230 MB per hour.
One process recognizes both tracks with a single model load. Timing remains
approximate. Playback leaking into the microphone can duplicate speech.
