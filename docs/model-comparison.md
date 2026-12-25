# Model comparison

These measurements informed the [profile defaults](../README.md#model-profiles).
They use synthetic and public inputs, and most samples are small. Times come
from one Linux system with a 4 GB Vulkan GPU. Use them to compare models with
each other.

## Notes models

Four scripted meetings, two short calls and two longer excerpts, cover German
and English. The excerpts contain corrected deadlines, a reversed decision,
cancelled tasks, declined requests and suggestions nobody accepted. Every
writer received the same turns, prompt and schema. Each ran three times per
input, Qwen3.5 9B twice.

| Writer, Q4_K_M | Tasks found | Open questions found | Outdated or cancelled items | Time per longer excerpt |
|---|---:|---:|---:|---:|
| Gemma 4 E4B IT | 30/30 | 15/15 | 0 | 35 s |
| Qwen3.5 4B | 30/30 | 13/15 | 3 | 29 s |
| Nemotron 3.5 Bolt E4B | 29/30 | 15/15 | 1 | 34 s |
| Gemma 4 26B-A4B IT (QAT) | 29/30 | 15/15 | 2 | 58 s |
| Qwen3.5 9B | 20/20 | 6/10 | 1 | 141 s |

Owners were correct for every task found. The count of outdated items covers
all runs. The table does not count additional vague questions, which every
writer sometimes adds.

### Late corrections

Longer meetings need a [final step](adr/0010-independent-note-windows.md) that
recognizes when a later item replaces an earlier one. The sample holds 22
items extracted from a synthetic 20-minute meeting, with two real changes.
Each model ran three times in each of two modes: writing a summary in the same
pass, and returning corrections only.

| Model | With summary | Corrections only |
|---|---:|---:|
| Qwen3.5 9B | 3/6 | 6/6 |
| Gemma 4 26B-A4B IT (QAT) | 3/6 | 6/6 |
| Gemma 4 E4B IT | 3/6 | 0/6 |
| Nemotron 3.5 Bolt E4B | 3/6 | 0/6 |
| Qwen3.5 4B | 1/6 | 2/6 |

No configuration removed a valid item in this sample. The
[review design](adr/0011-separate-correction-review.md) covers lists with
similar but unrelated items, where wrong pairs do occur.

## Transcription and speaker attribution

We compared two short English [MSU](https://github.com/ASLP-lab/MSU-Bench)
clips, 64.29 s and 78.55 s, with 524 reference words and overlapping voices.
The third session provided a separate 295.81 s clip with 727 words.
The files are S03 segment 14, S06 segment 3 and S05 segment 12 of
[MSU-Benchmark](https://huggingface.co/datasets/ASLP-lab/MSU-Benchmark/tree/2f3a07acd713a60cb105d8bb09d3c47867466802/audio/meetingen),
converted to 16 kHz mono PCM. We used explicit English and the supplied
speaker references. These are local transcription measurements. The official
MSU task evaluates meeting understanding.

We case-folded and tokenized reference and output text, ignoring punctuation.
Word error rate (WER) counts substitutions, deletions and insertions divided by
reference word count. Speaker-attributed WER (cpWER) additionally matches
speaker streams one to one per recording, treating words with no assigned
speaker as one anonymous stream. It ignores the order of utterances across
speakers, so it can be lower than WER when voices overlap. Lower is better for
both.

| Pipeline | Two short clips WER | Two short clips cpWER |
|---|---:|---:|
| Cohere Transcribe 2 Q8 + Nemotron | 19.66% | 26.91% |
| Whisper large-v3-turbo Q8 + Nemotron | 25.00% | 40.84% |
| MOSS 0.9B Q8, one pass per clip | 21.76% | 20.80% |
| MOSS 0.9B Q8, default chunking | 20.61% | 29.20% |

Cohere and Whisper use Silero at 0.05 and share the same continuous Nemotron
intervals, as does the [Whisper detector comparison](adr/0009-whisper-turbo.md).
The two short clips informed Whisper tuning. Timing estimates
matter for notes. In clean English, Whisper recognized all 87 words but left
“I will” without a speaker for the invitation task.

## Joint transcription and diarization

[MOSS-Transcribe-Diarize](https://huggingface.co/OpenMOSS-Team/MOSS-Transcribe-Diarize)
could replace both speech models for mixed recordings. We ran its
[Q8 GGUF](https://huggingface.co/cstr/MOSS-Transcribe-Diarize-GGUF) with
[CrispASR v0.8.61](https://github.com/CrispStrobe/CrispASR/releases/tag/v0.8.61)
on the longer clip. Times include model loading and speaker identification.

| Five-minute clip, 727 words | Time | WER | cpWER |
|---|---:|---:|---:|
| Cohere Transcribe 2 Q8 + Nemotron | 20.63 s | 47.59% | 53.23% |
| Whisper large-v3-turbo Q8 + Nemotron | 25.50 s | 50.62% | 63.55% |
| MOSS Q8, whole clip | 450.11 s | 45.67% | 51.72% |
| MOSS Q8, 60 s chunks | 138.21 s | 45.12% | 63.96% |

**We kept separate models.** On the whole clip MOSS was slightly more accurate
but took nearly 22 times as long as Cohere. In chunks it was faster but confused
speakers, which can assign a commitment to the wrong person. Its output also
lacks the word timing that Recorder uses to detect overlapping speech.

With its default limit of 1,024 generated tokens, MOSS exited successfully after
transcribing only the first 89 seconds. The runs above allow 4,096.
