# 0012. Use Qwen4 35B-A3B in High Accuracy

**Accepted**, experimental

## Context

The `high-accuracy` profile offers a larger notes model for machines with
enough memory. Qwen4 35B-A3B has not been evaluated with Recorder, so its
quality relative to the other profiles is unknown.

The [pinned model](https://huggingface.co/unsloth/Qwen4-35B-A3B-GGUF/tree/3260a77d6f04ad2a5b227b1915b6a1d148140fad/UD-Q4_K_M)
has 35 billion parameters with about 3 billion active and an Apache 2.0
license. The pinned llama.cpp b13368 supports its `qwen4exp` architecture
and tokenizer. By default it reads the lookup tensor in the second
file from disk on demand.

A [third-party test](https://insiderllm.com/guides/qwen-4-35b-4gb-gpu-cpu-only/)
at this quantization reported about 23 GB of memory use apart from the lookup
table.

Larger models found more late corrections when asked for nothing else in
the [model comparison](../model-comparison.md). This motivates the same
[separate review](0011-separate-correction-review.md) with Qwen4.

## Decision

Keep Cohere Transcribe 2 F16 for speech in `high-accuracy`. Use Qwen4
35B-A3B for extraction and, on longer meetings, separate correction and
summary calls. Use the model's own template with reasoning off. The
prompt ends at `<think></think>`. Add one newline to the file because
`llama-completion` strips one on input. Keep the existing inference flags.

Pin both GGUF parts in [assets.json](../../assets.json). Download, resume
and verify each independently in the same directory. Pass only the first
path to llama.cpp. Count and fetch the files once for both roles.

Selecting `--summary-model qwen4-35b-a3b` explicitly uses a combined pass,
like every other notes override.

## Consequences

The full profile downloads about 40 GB, including 35.18 GB for notes.
On Linux, warn once below 28 GiB of total RAM that the model needs about 24 GB,
and continue.

Before removing the experimental label, verify that llama.cpp opens both
parts offline and returns schema-valid JSON without reasoning text. Then
check German and English meetings spanning multiple windows
for supported citations, task owners, deadlines and late corrections.
Compare missed and incorrect pairs with the combined pass. Measure peak
memory, disk reads and elapsed time on CPU and Vulkan.
