# 0004. Run speech.cpp and llama.cpp sequentially

**Accepted**

## Context

Recorder needs multilingual word timing, speaker diarization and structured
notes. Keeping both sets of models resident can exceed a laptop's memory
budget. Transcript-only jobs need no language model for notes.

## Decision

Use [speech.cpp](../../src/speech.rs) for detection, recognition and diarization
in all profiles. [Whisper Turbo](0009-whisper-turbo.md) optionally replaces
detection and recognition. Release the speech runtimes before preparing
[llama.cpp](../../src/notes.rs) to run Qwen or Gemma.
Skip the notes engine entirely when summaries are disabled. Keep the two
[model choices](../../src/models.rs) independently overridable.

## Alternatives considered

A single engine for both stages would simplify packaging. The candidates we
tried needed local patches or took about 1.5 times as long as llama.cpp on the
same prompts.

## Consequences

The two model sets need not fit in memory together. We pay process startup
costs and maintain [pinned runtimes](../../assets.json). Revisit a single
engine when it can complete both stages with comparable accuracy, resource
use and cancellation support without local patches.
