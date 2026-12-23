# 0009. Offer Whisper Turbo as an optional recognizer

**Accepted**

## Context

The pinned speech.cpp v0.20.0 cannot load Whisper large-v3-turbo. Replacing
the recognizer in every profile would lower speaker attribution accuracy in
the [measured samples](../model-comparison.md). Relying on a system installation would leave
the binary version, JSON output and acceleration support up to each machine.

## Decision

Keep the three profiles. Expose `whisper-turbo` through the same independent
override in the CLI and GNOME. Only that choice downloads
[CrispASR v0.8.61](https://github.com/CrispStrobe/CrispASR/releases/tag/v0.8.61),
[Whisper Turbo Q8](https://huggingface.co/ggerganov/whisper.cpp) and
[Silero v6.2 in Whisper format](https://huggingface.co/ggml-org/whisper-vad).
Pin lengths and digests for all three. Use the native Whisper CLI path with
a local model file, word-sized segments and separate private JSON output
for each input. A single model load handles both files. Use speech.cpp for
continuous Nemotron diarization and keep the existing overlap and mic rules.

Use a 0.05 VAD threshold. On two quiet public English MSU excerpts (524
reference words), the default made 245 word errors and 0.05 made 131. Two
tuning examples tell us little about performance on other sessions.

## Consequences

The extra runtime has its own Linux CPU and Vulkan archives and a macOS
Metal build. Notes work with any writer. Profiles that use Cohere need no
additional files.

Whisper's timing estimates can put a first-person pronoun in a gap between
speakers even when the words are correct. Leave uncertain owners unassigned.
Full Cohere Q8 with [sensitive detection](0008-cohere-q8-detection.md) made
103 word errors on the same excerpts, and 141 speaker-attributed errors against
214 for Whisper. The [model comparison](../model-comparison.md) includes a longer recording
and an experiment with joint transcription and diarization.
