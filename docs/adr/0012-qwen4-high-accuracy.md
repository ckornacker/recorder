# 0012. Use Qwen4 35B-A3B in High Accuracy

**Accepted**, experimental

## Context

The `high-accuracy` profile targets machines with enough memory for a
larger notes model. [Qwen4 35B-A3B](https://huggingface.co/unsloth/Qwen4-35B-A3B-GGUF)
has 35 billion parameters with about 3 billion active. The pinned
llama.cpp runtime supports this model and reads its lookup table from
disk on demand.

In the [model comparison](../model-comparison.md#late-corrections),
other large models found more late corrections when asked to focus on
that task. We have yet to test whether Qwen4 shares that advantage.

## Decision

Keep Cohere Transcribe 2 F16 for speech. Use Qwen4 35B-A3B with reasoning
disabled for notes and [review corrections separately](0011-separate-correction-review.md)
on longer meetings. Both roles share the same two
[pinned files](../../assets.json) in the `UD-Q4_K_M` quantization.

## Consequences

The profile downloads about 40 GB, including 35.18 GB for notes.
A [third-party test](https://insiderllm.com/guides/qwen-4-35b-4gb-gpu-cpu-only/)
reported about 23 GB of memory use excluding the lookup table. Recorder
estimates a 24 GB requirement and warns on Linux systems with less than
28 GiB of RAM.

The profile remains experimental until we evaluate its accuracy, speed
and memory use in Recorder.
