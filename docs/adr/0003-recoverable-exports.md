# 0003. Preserve audio and completed exports on failure

**Accepted**

## Context

Live audio is irreplaceable. A missing model, a cancelled job or a failed
summary can otherwise waste a successful recording or transcription.

## Decision

Stopping capture starts the requested processing. Cancelling aborts the job.
The [CLI](../../src/main.rs) retains recoverable audio after failure or
cancellation. Audio-only mode and [echo cancellation](0016-echo-cancellation.md)
always keep both tracks. For other recordings
the CLI discards captured audio only when all requested exports succeed,
both tracks have recognized speech, no [notes window](0010-independent-note-windows.md)
was skipped and the user has not requested retention. Automatic retention
after a successful export produces a warning with both paths and the reason.

The [library](../../src/lib.rs) publishes each export separately without
overwriting an existing file. When both exports are enabled, it saves the
transcript before preparing the notes runtime. Library callers own the captured
tracks and can check `Outputs.audio_retention_reason` before discarding them.
The JSON completion event carries only the export paths.

## Consequences

A partial job can leave a usable transcript and audio. Users can
[retry from the saved tracks](../../README.md#recorded-audio) in a
fresh destination. Retained audio consumes disk space and needs the same
privacy protections as the original meeting.
