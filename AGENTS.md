# Recorder

Local Rust meeting transcription and Markdown notes in 14 languages. See [README.md](README.md) for supported platforms, profiles and CLI behavior. [Decision records](docs/adr/README.md) cover design rationale and [RESEARCH.md](RESEARCH.md) future work.

## Code map

- Keep `src/main.rs` focused on CLI arguments, signals and output. Put reusable orchestration in `src/lib.rs`. Frontends rely on the headless API and the [JSONL event stream](docs/integration.md).
- `gnome-extension/` contains the GNOME Shell panel, preferences and asynchronous CLI controller. Keep settings shared through GSettings and snapshot them at recording start. See [setup](README.md#gnome-shell-top-bar) and [frontend checks](README.md#development).
- `macos-app/` contains the [macOS menu bar app](README.md#macos-menu-bar). Use SwiftUI’s `MenuBarExtra` and `Settings` scenes. They share settings through `@AppStorage`. `RecorderModel` snapshots UserDefaults at Start. Keep `RecorderJob` independent of UI frameworks. `scripts/macos-app.sh` bundles the CLI.
- `src/capture.rs` writes paired WAV files for PipeWire on Linux (`src/pipewire.rs`) and Core Audio on macOS (`src/coreaudio.rs` and `src/coreaudio/`). The macOS CLI uses `src/identity.rs` and the `macos/Info.plist` embedded by `build.rs` for permissions.
- `src/process.rs` runs decoders and inference tools. `src/models.rs` defines model choices for inference and frontend discovery. `src/assets.rs` verifies downloads against `assets.json`.
- `src/language.rs` lists the languages and export labels. Keep it in sync with the notes and GSettings schemas. `src/text.rs` matches words across scripts.
- `src/speech.rs` builds speaker turns. `src/notes.rs` generates and validates notes, with prompts, windowing and merging in `src/notes/`. `src/markdown.rs` renders both exports. Keep [the prompt](summary-prompt.md), [schema](notes.schema.json) and Rust types in sync.
- [The architecture diagram](docs/architecture.svg) shows these parts and the tools they run. Update it when either changes.

## Invariants

- Keep meeting data local. Honor `--offline`. Use synthetic test inputs and leave personal recordings and exports untouched.
- Transcribe mic and playback separately. Reserve speaker 0 for a dedicated mic. Assign final turn IDs after merging so summary citations resolve.
- Stopping capture starts processing. Cancellation aborts the job. Preserve recoverable audio on failure or cancellation.
- Never overwrite exports. Save the transcript first when enabled. Audio-only recordings always keep both tracks.

## Checks

```sh
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
```

On macOS run `./scripts/macos-app.sh test`. Both frontends use `tests/gnome/mock-recorder`. Default tests need no models, network or audio devices. See [Development](README.md#development) for the GNOME checks, app build and opt-in integration tests.
