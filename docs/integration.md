# Integrate Recorder into a frontend or Rust program

## Command line

Start one process per job with `--json` and read stdout line by line. Each line
is a JSON object whose `event` field names the event, such as
`{"event":"diarizing"}`. Events carry paths, status and progress, but no
meeting text. The output of a failed tool can quote the meeting, so it appears
only without `--json`.

```sh
recorder --json --offline -p lightweight -o notes/import meeting.wav
recorder --json --record --stop-on-eof -o notes/live
```

With `--stop-on-eof`, keep stdin open while recording. Closing it stops the
recording and starts processing, even if the frontend crashes. SIGINT, SIGTERM
and SIGHUP do the same. A second signal, or any signal outside a recording,
cancels the job. Stopping before the `recording` event can end in `error`,
including while waiting for permission on macOS.

| Event | Fields | Meaning |
|---|---|---|
| `recording` | `mic`, `sink` | Capture has started. See the platform details below. |
| `recorded` | `mic`, `system`, `duration_ms` | Capture finished and both files are saved |
| `decoding` | | Reading an input file |
| `cancelling_echo` | | Processing a temporary microphone copy against playback before transcription |
| `preparing` | `profile` | Checking models and runtimes |
| `verifying` | `file` | Checking a cached file |
| `download` | `file`, `bytes`, `total` | Download progress |
| `vulkan` | `device` | GPU selected for the next step |
| `transcribing` | `track` for paired audio | `mic` or `system`. Both tracks run as one step. Recorder skips digitally silent tracks and emits a warning for each. |
| `diarizing` | | Assigning speakers, once per track that needs it. In a combined Vulkan pass, speaker detection already ran during `transcribing`. |
| `transcript` | `path`, `turns` | Transcript saved |
| `summarizing` | `part`, `total` | Progress across notes steps |
| `warning` | `message` | The job continues |
| `complete` | `transcript`, `summary` | Paths of the exports, or `null` if disabled |
| `ready` | | `--prepare` finished |
| `cancelled` | | The job was cancelled |
| `error` | `message` | The job failed |

Exit codes are 0 for success, 1 for a processing error, 2 for invalid arguments
and 130 for cancellation. Argument errors and help are plain text.

Two queries print a single event, `capabilities` or `devices`, without starting
a job.

- `--capabilities --json` lists profiles, their models and model download sizes,
  and all model and language choices with display names. Offer `auto` in addition
  to the listed languages. For speech it detects the language, and for notes it
  follows the spoken one. `capture_backend` is `pipewire` on Linux, `coreaudio`
  on macOS and `null` on builds without a capture backend.
- `--list-devices --json` lists devices with their `kind` (`mic` or `sink`),
  `serial`, `name` and `description`. Pass `name` or `serial` to `--mic` or
  `--sink`. A device with both inputs and outputs appears twice.

On Linux, `recording` reports the two PipeWire node names once both streams
deliver audio. The default sink is fixed at startup.

On macOS, the device list uses the UID as `name`, the device name as
`description` and the current AudioObjectID as `serial`. Save UIDs for reuse.
Allow time for both permission prompts. The `recording` event fires once the
microphone delivers audio and the playback tap is running. It reports the
microphone's display name and either the selected output's display name or `all
outputs`. The latter follows changes to the default output. Idle playback can
produce no callbacks. A `warning` about silent playback does not stop capture.

By default the [macOS CLI](../src/identity.rs) re-executes so it can request
access under its own name. To have your app own both prompts, declare
`NSMicrophoneUsageDescription` and `NSAudioCaptureUsageDescription` in its
`Info.plist`. Set `RECORDER_DISCLAIMED=1` in the recording child's environment.
This skips the re-exec and keeps the app responsible for access.

Frontends that capture audio themselves can pass two aligned files with
`recorder mic.wav --system-audio system.wav`.

Offer `--echo-cancellation` only with `--record` or `--system-audio`. It defaults
to off. It can remove quiet replies, so tell users that both original tracks
will be kept. Audio-only jobs and pairs with a digitally silent native track
skip the processing step. The CLI never deletes input files supplied by the caller.

See the [GNOME extension](../gnome-extension/recorder.js) and the
[macOS menu bar app](../macos-app/Sources/RecorderJob.swift) for complete examples.

## Rust library

The [crate documentation](../src/lib.rs) has a complete example. `Recorder` runs
each job on the calling thread, so use a worker thread. Clones of `Cancellation`
and `StopRecording` control it from elsewhere.

A macOS app that calls `Recorder::capture` directly needs both
`NSMicrophoneUsageDescription` and `NSAudioCaptureUsageDescription` in its
own `Info.plist`. The library leaves permission ownership to the embedding app.

Set `Meeting::echo_cancellation` for `Recorder::run_tracks` to request echo
cancellation. A single mixed recording lacks the playback reference and
`Recorder::run` rejects that option.

The caller owns the recorded files. Keep them if `Outputs::audio_retention_reason`
is set. This happens when echo cancellation was requested, a track had no
recognized speech or part of the notes is missing.
