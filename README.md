# Recorder

Records meetings or processes existing audio, and writes a speaker transcript and meeting notes that link back to it. Speech recognition and notes run locally. Use the command line, the GNOME top bar, the macOS menu bar or the Rust library.

See the example [notes](examples/summary.md) and [transcript](examples/transcript.md).

## Quick start

Recorder runs on **Linux x86-64** (Vulkan or CPU) and **Apple Silicon with macOS 15 or later** (Metal). Live recording uses PipeWire on Linux and Core Audio on macOS. Transcription has been [benchmarked on one M4 Pro](docs/transcription-benchmarks.md#apple-silicon) with synthetic recordings only. Reports are welcome. Building needs Rust 1.91 or later, a C compiler and CMake. WAV files work directly. Install FFmpeg for other formats.

```sh
cargo build --release --locked
./target/release/recorder --profile lightweight meeting.wav
```

This writes `transcript.md` and `summary.md` to `meeting.wav.recording/`. Existing exports are never overwritten. The first run downloads the selected models: 3.34 GB for `lightweight`, or 13.06 GB for `recommended`, the default [profile](#model-profiles).

```sh
# Name the speakers and choose the languages and output directory
./target/release/recorder --language de --summary-language en \
  --speaker '1=Lea' --speaker '2=Daniel' -o notes/kickoff kickoff.m4a

# Prepare the lightweight profile, then work offline
./target/release/recorder --prepare -p lightweight
./target/release/recorder --offline -p lightweight -o notes/offline meeting.wav
```

Run `recorder --help` for all options.

## Languages

Meetings and notes can be in Arabic, Chinese, Dutch, English, French, German, Greek, Italian, Japanese, Korean, Polish, Portuguese, Spanish or Vietnamese. Recorder detects the spoken language, or you can set it with `--language`. Notes use one language per meeting and follow the spoken one. Set `--summary-language` to choose another.

German and English are tested most. The [other languages](docs/adr/0014-shared-languages.md) had short checks only.

## Choose exports

| Exports | CLI flags | Result |
|---|---|---|
| Both | Default | Transcript, and notes that link to its timestamps |
| Transcript | `--no-summary` | Skips the notes models |
| Summary | `--no-transcript` | Notes with plain timestamps. Speech recognition still runs. |
| Neither | `--record --no-transcript --no-summary` | Audio only. Keeps both WAV files and runs no models. |

## Live recording

Obtain permission from everyone before you record. Recorder captures the microphone and playback, including other apps and notifications. Muting yourself in the call app may leave the microphone recording.

```sh
./target/release/recorder --record -p lightweight -o notes/standup
```

**Press Ctrl+C once** to stop recording and start processing. Press it again to cancel. `--duration SECONDS` stops automatically.

Run `recorder --list-devices` to see the kind (`mic` or `sink`), serial, name and description of each device. Pass the name or serial to `--mic` or `--sink`. Recorder uses the default microphone unless you choose one. The microphone stays fixed for the meeting.

### Linux

Install PipeWire with a session manager such as WirePlumber, plus `pw-dump` and `pw-record`. On Ubuntu both tools are in `pipewire-bin`.

```sh
./target/release/recorder --record --mic 'alsa_input.example' --sink 'alsa_output.example'
```

Recorder monitors all sound on the default output or the one you select with `--sink`. Moving the call to another output can leave its sound out of the recording. Recording stops with an error if a device disappears.

### macOS

On first use, allow microphone and system audio access. macOS asks again after you rebuild the CLI. To change either choice, open **System Settings → Privacy & Security** and look under **Microphone** and **Screen & System Audio Recording**. The recording timer starts after the permission checks.

Recorder captures playback across all outputs by default. It restarts the playback tap when the default output changes. A switch can leave a short silent gap. Use `--sink` to stay on one device instead. On devices with several output streams, this records the first stream. Device names in the list are Core Audio UIDs. Serials can change.

```sh
./target/release/recorder --list-devices
./target/release/recorder --record --mic 'BuiltInMicrophoneDevice' --sink 'BuiltInSpeakerDevice'
```

A silent app can look like missing playback. Recorder retries and may warn while the microphone keeps recording. If the microphone disconnects or delivers no data for five seconds, Recorder stops and keeps the available audio. See [how macOS capture works](docs/adr/0017-macos-capture.md).

Live recording on macOS is new. USB devices and recordings longer than a minute are untested.

### Recorded audio

The two tracks, `mic.wav` and `system.wav`, use about 230 MB per hour. Recorder skips digitally silent tracks in its native WAV format.

Recorder normally deletes both tracks after a successful export. It keeps them if you use `--keep-audio` or `--echo-cancellation`, if either track has no recognized speech, or if part of the notes is missing.

If processing fails or you cancel it, Recorder keeps the audio. To retry, choose a new output directory.

```sh
./target/release/recorder notes/standup/mic.wav --system-audio notes/standup/system.wav \
  -o notes/retry
```

### Name speakers and avoid echo

The microphone counts as one person. Set their name with `--mic-name`. If several people share the microphone, use `--shared-mic` to tell them apart. Use `--speaker NUMBER=NAME` with the numbers from the transcript to name everyone else. Numbers apply to one meeting only.

If the microphone picks up remote voices from loudspeakers, try `--echo-cancellation` or enable **Recording → Echo cancellation** in GNOME Preferences or macOS Settings. Leave it off with headphones or a microphone that already cancels echo.

```sh
./target/release/recorder --record --echo-cancellation -o notes/call
./target/release/recorder mic.wav --system-audio system.wav --echo-cancellation -o notes/cleaned
```

[Echo cancellation](docs/adr/0016-echo-cancellation.md) needs two aligned tracks. For saved files, install FFmpeg unless both are 16 kHz mono 16-bit PCM WAVs. Audio-only recording skips this step.

**Echo cancellation is off by default.** It can remove quiet replies during overlapping speech. Recorder keeps both originals so you can [retry without it](#recorded-audio).

## GNOME Shell top bar

The [Meeting Recorder extension](gnome-extension/) supports GNOME Shell 50. The installer builds the CLI and needs `gnome-extensions` and `glib-compile-schemas`.

```sh
./scripts/gnome-extension.sh install
```

Log out and back in, then enable the extension.

```sh
gnome-extensions enable meeting-recorder@ckornacker.github.io
```

Start and stop recordings from the microphone menu. The red dot appears once both devices deliver audio. Choose devices, models and exports in **Preferences…**. Changes apply to the next recording. Meetings are saved to `Recorder/` in your Documents folder by default.

Locking the screen disables the extension and stops the recording. The CLI finishes processing in the background.

Rerun the installer after updates. To uninstall, run `gnome-extensions uninstall meeting-recorder@ckornacker.github.io` and delete `~/.local/lib/meeting-recorder`. Models and meetings remain on disk.

## macOS menu bar

The [Recorder app](macos-app/) is new and only lightly tested. It needs Apple Silicon, macOS 15 or later and the [build tools](#quick-start) plus Swift 6. The Command Line Tools for Xcode are enough.

```sh
./scripts/macos-app.sh install
open "$HOME/Applications/Recorder.app"
```

Choose **Start Recording** from the microphone menu. On first use, allow **Recorder** to use the microphone and system audio. See [macOS permissions](#macos) to change access. The timer appears when capture starts. **Stop Recording** starts processing. **Cancel Processing** keeps the recorded audio.

Meetings go in dated folders under `~/Recorder`. In **Settings… → General**, choose a local folder, select exports or enable **Open at login**. Avoid folders that sync to the cloud. Choose devices in **Recording** and models in **Models**. Changes apply to the next meeting, including **Profile** and **Offline Only** in the menu.

The app asks about notifications after the first recording ends. Click a notification to open the summary, the transcript if there is no summary, or the meeting folder in Finder if neither export exists. Notifications are optional. The menu shows progress, errors and the last meeting’s files.

The app prevents idle sleep during a job. Locking the screen leaves recording on. Quitting stops capture and lets the CLI finish in the background. Reopen the app and check the menu for the last meeting's exports.

To update, quit the app and rerun the installer. The app is signed ad hoc, so macOS may ask for permissions again after a rebuild.

To uninstall, turn off **Open at login**, quit and move `~/Applications/Recorder.app` to the Trash. Run `defaults delete io.github.ckornacker.recorder-app` to remove its settings. Meetings and cached models remain on disk.

## Model profiles

| `--profile` | Transcription | Notes | Correction review | Model download |
|---|---|---|---|---:|
| `lightweight` | Cohere Transcribe 2 Nano Q8 | Qwen3.5 4B | None | 3.34 GB |
| `recommended` (default) | Cohere Transcribe 2 Q8 | Gemma 4 E4B IT | Qwen3.5 9B | 13.06 GB |
| `high-accuracy` | Cohere Transcribe 2 F16 | Qwen4 35B-A3B | Same model | 39.60 GB |

All profiles use Silero VAD and Nemotron 3 Diarization. The GNOME extension and macOS app start with `lightweight`. Recorder releases the speech models before loading the notes models.

See the [transcription benchmarks](docs/transcription-benchmarks.md) for speed, memory and accuracy.

**The notes model in `high-accuracy` is experimental.** Its quality and speed have not been evaluated with Recorder. It needs [about 24 GB of memory](docs/adr/0012-qwen4-high-accuracy.md).

Override either model with `--asr-model` or `--summary-model`. An explicit notes model also handles corrections, so no separate reviewer runs. The [model comparison](docs/model-comparison.md) shows measured differences.

| Option | Choices |
|---|---|
| `--asr-model` | `cohere2-nano`, `cohere2`, `cohere2-f16`, `whisper-turbo` |
| `--summary-model` | `qwen3.5-4b`, `qwen3.5-9b`, `gemma4-e4b`, `qwen4-35b-a3b` |

### Downloads and acceleration

Models come from Hugging Face. The [speech.cpp](https://github.com/nyosegawa/speech.cpp), [llama.cpp](https://github.com/ggml-org/llama.cpp) and, for Whisper, [CrispASR](https://github.com/CrispStrobe/CrispASR) runtimes come from GitHub. Recorder resumes interrupted downloads and verifies downloaded and cached files against [assets.json](assets.json). Meeting content is never uploaded.

Files are cached in `~/.cache/recorder` on Linux and `~/Library/Caches/recorder` on macOS. Change this with `--cache-dir`.

On Linux, Recorder prefers a discrete Vulkan GPU and falls back to the CPU if a step fails. Use `--cpu-only` to skip Vulkan.

## Accuracy and limits

- **Review tasks, deadlines and names against the linked turns.** Recorder checks that citations exist and takes task owners from the quoted speaker or a name in the quote, but a valid link does not guarantee a correct summary.
- Turns without a clear speaker are labeled unknown. Two people talking at once on the same track can obscure each other. Each track supports up to eight speakers.
- With `--language auto`, Cohere handles meetings that mix languages. Whisper detects one language per file.
- [Longer meetings](docs/adr/0010-independent-note-windows.md) are split into windows and merged. Similar items can appear twice. If a window fails, the notes mark the missing time range.
- **Changed during the meeting** lists decisions, tasks and questions that a later statement replaced, with evidence for both versions.

## Architecture

![The GNOME extension and macOS menu bar app start the Recorder CLI and read JSON events. The CLI and Rust programs use the Recorder library, which captures and decodes audio, optionally cancels echo with Sonora, transcribes, writes notes and exports Markdown. Capture uses PipeWire on Linux or Core Audio on macOS. FFmpeg, speech.cpp, CrispASR and llama.cpp run locally. Models and runtimes are downloaded from Hugging Face and GitHub.](docs/architecture.svg)

## Headless integration

`--json` writes progress as JSON lines for desktop frontends. The same pipeline is available as a blocking Rust API. See the [integration guide](docs/integration.md).

## Development

```sh
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked

# GNOME
gjs -m tests/gnome/test.js

# macOS
./scripts/macos-app.sh test
```

These checks need no models, network or audio devices. The frontend tests share a mock CLI.

`./scripts/gnome-extension.sh pack` validates the settings schema and builds the extension archive. On macOS, `./scripts/macos-app.sh build` builds and signs `target/macos-app/Recorder.app`. Neither command installs anything.

Two more tests are opt-in. The first downloads a small model and a runtime. The second needs a prepared `lightweight` cache and a recording with speech.

```sh
cargo test --lib verify_download_and_resume -- --ignored
RECORDER_TEST_CACHE="$HOME/.cache/recorder" RECORDER_TEST_AUDIO=meeting.wav \
  cargo test --release --test cli offline_meeting -- --ignored
```

The [decision records](docs/adr/README.md) explain the design. [RESEARCH.md](RESEARCH.md) covers alternatives and ideas for future work.

## License

Recorder, the GNOME extension and the macOS app are available under the [MIT License](LICENSE). Sonora uses the [BSD 3-Clause License](docs/licenses/sonora.txt). Downloaded runtimes and models have their own terms. speech.cpp, llama.cpp, CrispASR, Silero VAD and Whisper use the MIT License. Cohere Transcribe 2, Qwen and Gemma 4 use Apache 2.0. Nemotron 3 Diarization uses OpenMDW 1.1.
