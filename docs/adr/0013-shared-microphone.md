# 0013. Identify speakers on a shared microphone

**Accepted**

## Context

A personal microphone gives one person a reliable label. When several
people share it, the same label puts all their first-person commitments
under one owner.

## Decision

Keep the [two tracks](0002-separate-tracks.md) separate. With
`--shared-mic`, [identify speakers](../../src/speech.rs) in one continuous
pass per track. Each pass can distinguish up to eight voices. Treat voices
on different tracks as different people.

Merge turns by start time. Number speakers from 1 in order of first
appearance, up to 16. Leave gaps, close ties and untimed speech
unattributed. These turns use no number. Use the same numbers for
`--speaker`, the transcript and [action owners](0006-evidence-linked-notes.md).
Only a personal microphone uses speaker 0 and `--mic-name`.

Check for recognized text on each track before merging. Unattributed
speech counts. [Keep both recordings](0003-recoverable-exports.md) if
either track has no recognized speech or a notes window was skipped.

## Consequences

The extra pass takes time. With the same inputs and settings, a second
run can use the numbers from the transcript to name speakers.

If the room uses loudspeakers, the microphone can pick up the call.
Remote speech can then appear twice under different speaker numbers.
Use a speakerphone with echo cancellation, select an echo-cancelled
PipeWire source with `--mic` or enable [echo cancellation](0016-echo-cancellation.md)
in Recorder.
