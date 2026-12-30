# Architecture decision records

The decisions behind Recorder's current behavior.
[RESEARCH.md](../../RESEARCH.md) covers alternatives and future work.

| ADR | Decision |
|---|---|
| 0001 | [Share a local Rust pipeline across frontends](0001-local-processing.md) |
| 0002 | [Capture the microphone and playback separately](0002-separate-tracks.md) |
| 0003 | [Preserve audio and completed exports on failure](0003-recoverable-exports.md) |
| 0004 | [Run speech.cpp and llama.cpp sequentially](0004-inference-runtimes.md) |
| 0005 | [Use Vulkan with CPU fallback on Linux](0005-vulkan-fallback.md) |
| 0006 | [Link structured notes to transcript turns](0006-evidence-linked-notes.md) |
| 0007 | [Tune speech detection for Cohere Nano](0007-nano-speech-detection.md) |
| 0008 | [Use sensitive speech detection for full Cohere Q8](0008-cohere-q8-detection.md) |
| 0009 | [Offer Whisper Turbo as an optional recognizer](0009-whisper-turbo.md) |
| 0010 | [Extract notes from independent windows](0010-independent-note-windows.md) |
| 0011 | [Review corrections separately](0011-separate-correction-review.md) |
| 0012 | [Use Qwen4 35B-A3B in High Accuracy](0012-qwen4-high-accuracy.md) |
| 0013 | [Identify speakers on a shared microphone](0013-shared-microphone.md) |
| 0014 | [Support the languages shared by all models](0014-shared-languages.md) |
| 0015 | [Keep more context around speech for Cohere Q8](0015-cohere-context.md) |
| 0016 | [Offer acoustic echo cancellation with Sonora](0016-echo-cancellation.md) |
| 0017 | [Record microphone and playback with Core Audio on macOS](0017-macos-capture.md) |
| 0018 | [Run the bundled CLI from a macOS menu bar app](0018-macos-menu-bar-app.md) |
