# 0005. Use Vulkan with CPU fallback on Linux

**Accepted**

## Context

Linux machines can have several GPUs, limited video memory or no usable GPU.
The [inference engines](0004-inference-runtimes.md) can assign different
device numbers to the same adapter.

## Decision

Use Vulkan across GPU vendors. [Prefer a discrete GPU](../../src/process.rs)
and match it by description in llama.cpp. Fall back to the CPU independently
for each speech stage and notes role. A GPU that cannot fit the recognizer
may still run the smaller diarizer.

For a single track with Cohere Q8, run recognition and whole-track
diarization in one Vulkan process. If that fails, try the stages separately.
Keep them separate for [paired audio](0002-separate-tracks.md) so a personal
microphone needs no diarizer.

## Consequences

The [combined pass](../transcription-benchmarks.md#short-files-on-vulkan)
saves a process startup but needs room for both models on the GPU.
A failed GPU attempt costs time. CPU-only mode skips GPU detection and
Vulkan downloads, so existing CPU caches still work offline.
