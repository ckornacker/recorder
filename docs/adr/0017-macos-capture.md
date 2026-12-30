# 0017. Record microphone and playback with Core Audio on macOS

**Accepted**

## Context

Recorder needs [two aligned tracks](0002-separate-tracks.md) for speaker
attribution and [echo cancellation](0016-echo-cancellation.md). The CLI
also needs permission to record both sources when launched from a terminal.

## Decision

Use [Core Audio process taps](https://developer.apple.com/documentation/CoreAudio/capturing-system-audio-with-core-audio-taps).
Taps let us select an audio output directly. ScreenCaptureKit would
require a screen content filter even though we only need audio.

Read the microphone directly. Adding a real sub-device to the tap's
aggregate can silence some USB interfaces. Keep the aggregate private
and enable tap auto-start and drift compensation. A global tap captures
all outputs. With `--sink`, mix the selected output's first stream to mono
and use that device as the clock.

Even a global tap can [stay bound to the old default
output](https://github.com/anomalyco/hex/pull/2642) and deliver zeros after
a switch. Poll the default UID four times a second. Removing property
listeners during a switch can deadlock Core Audio. Start a replacement tap
before releasing the old one. Also retry if another process is playing but
the tap stays silent. Back off and warn once because an app can play
silence.

Start the microphone before the tap. While a tap waits for its first
sound, Core Audio blocks every later device start in the same process.
In the opposite order, recording began only once an app played audio.

Place packets on a [shared timeline](../../src/coreaudio/timeline.rs)
using host timestamps. Fill gaps with silence, trim overlap and correct
drift before resampling. Save both WAV files before waiting for device
teardown so a stalled driver cannot prevent recovery.

The [CLI](../../src/identity.rs) embeds both usage descriptions. It
re-executes once with the private `responsibility_spawnattrs_setdisclaim`
symbol so macOS attributes access to Recorder. Otherwise a terminal without
a system audio usage description can receive silence without a prompt. A
denied tap can also return zeros without an error. Check access with the
private `TCCAccessPreflight` and request it with `TCCAccessRequest` after
asking for microphone access through AVFoundation.

## Consequences

The [capture backend](../../src/coreaudio.rs) needs no screen images or
virtual audio driver. Restarts can lose playback during the switch. Idle
playback needs no callbacks. The private symbols may disappear. If
unavailable, the CLI keeps its inherited identity or leaves the system
audio prompt to tap creation. Without a stable signing certificate, macOS
asks for both permissions again after each rebuild. Check both permissions
if playback is missing.
