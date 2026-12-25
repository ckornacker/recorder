# 0005. Use Vulkan with CPU fallback on Linux

**Accepted**

## Context

Linux machines may have multiple GPUs, limited device memory or no usable GPU.
The [inference engines](0004-inference-runtimes.md) can assign different
device numbers to the same adapter. Hard-coding a device index can silently
put notes on a different GPU.

## Decision

Use Vulkan across GPU vendors. [Device selection](../../src/process.rs)
prefers a discrete GPU and matches its description in llama.cpp. Keep the
CPU runtimes available. If Vulkan is unavailable, use CPU. If a Vulkan command
fails, check for cancellation and retry that command once on CPU. A notes writer
or reviewer then stays on CPU for its remaining calls. The other role and each
speech command still try the original device first. A speech model that exceeds
GPU memory says little about whether the much smaller diarizer or a partially
offloaded writer can run.

The CLI and [GNOME preferences](../../README.md#gnome-shell-top-bar) both
offer a CPU-only mode that skips Vulkan discovery and downloads.

## Consequences

Existing CPU-only caches work offline. Accelerated setups need additional
archives, and a failed GPU attempt can delay completion. This keeps a single
Linux acceleration path without requiring a vendor-specific runtime such as CUDA.
