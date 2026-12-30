# Transcription benchmarks

On four short synthetic meetings, Recorder reduced median transcription time
by **32% on Nano and 21% on full Q8**. Word error rate (WER) fell from
3.94% to 3.03% on Nano and from 2.12% to 1.21% on full Q8. We used the
same recordings to tune [speech regions](#speech-region-length-and-padding).
Gains were smaller on the five-minute recording.

## Short files on Vulkan

| Command | Median | Audio / wall | RSS MiB | Extra GPU MiB | WER | Speaker-attributed WER |
|---|---:|---:|---:|---:|---:|---:|
| Recorder Nano, original | 2.09 s | 15.09× | 221 | 585 | 3.94% | 10.30% |
| Recorder Nano, optimized | 1.42 s | 22.03× | 228 | 716 | 3.03% | 9.09% |
| Hex Nano | 1.09 s | 28.28× | 202 | 718 | 3.03% | — |
| Recorder full Q8, original | 3.90 s | 7.53× | 236 | 2,305 | 2.12% | 9.70% |
| Recorder full Q8, optimized | 3.10 s | 9.69× | 269 | 2,436 | 1.21% | 9.09% |
| Hex full Q8 | 3.17 s | 9.77× | 203 | 2,481 | 1.21% | — |

Optimized Recorder matched Hex's WER on both models. Each app finished
first in six of twelve paired full Q8 runs.

Recorder saved time at startup. Offline speech preparation alone fell from
497 ms to 80 ms with cached, verified tools (seven warm runs per build).
[Combining recognition and speaker detection](adr/0005-vulkan-fallback.md)
used about 131 MiB more GPU memory in the optimized pipeline. The unpacked
runtime cache costs about 61 MiB of disk space for both Linux builds.

We used Piper to generate two-voice conversations in English and German,
then made a copy of each with overlapping speech and noise. The four files
last 28 to 34.5 seconds each and total 330 reference words.
[Speaker-attributed WER](model-comparison.md#transcription-and-speaker-attribution)
also counts words assigned to the wrong speaker.

## Additional checks

After choosing the settings, we tested two new scripts with the same
synthetic voices, unequal levels and varying pauses. We ran each model
once over both recordings, totaling 379 reference words.

| Workload and metric | Recorder original | Recorder optimized | Hex |
|---|---:|---:|---:|
| Nano, new scripts, word errors | 4 | 3 | 2 |
| Full Q8, new scripts, word errors | 2 | 1 | 1 |
| Nano, new scripts, elapsed time | — | 5.15 s | 4.00 s |
| Full Q8, new scripts, elapsed time | — | 10.10 s | 9.58 s |
| Nano, 34.5 s English on CPU | 7.45 s | 6.54 s | 3.78 s |
| Full Q8, 34.5 s English on CPU | 19.54 s | 19.53 s | 14.85 s |
| Nano, 310 s English on Vulkan | 11.48 s | 10.80 s | 5.49 s |
| Full Q8, 310 s English on Vulkan | 19.89 s | 19.65 s | 14.66 s |

The CPU rows are medians of three runs. All transcripts were exact. The
310-second recording repeats the English script nine times. We ran it once
per build and model. The original full Q8 made one error in 783 words.
All four runs in the last two columns transcribed all 783 words correctly.

## Apple Silicon

On an M4 Pro, both Q8 models transcribed much faster than real time with
Metal. Nano is the `lightweight` recognizer and full Q8 the `recommended`
one.

| Command | Median | Audio / wall | RSS MiB | Extra GPU MiB | WER | Speaker-attributed WER |
|---|---:|---:|---:|---:|---:|---:|
| Recorder Nano, short files | 1.05 s | 28.41× | 684 | 710 | 3.76% | 12.90% |
| Recorder full Q8, short files | 1.76 s | 17.09× | 2,431 | 2,439 | 2.15% | 13.17% |
| Recorder Nano, 276 s English | 4.20 s | 65.65× | 948 | 722 | 1.02% | 1.02% |
| Recorder full Q8, 276 s English | 8.43 s | 32.74× | 2,667 | 2,455 | 1.02% | 1.02% |

**Compare these rows with each other, not with the Vulkan tables.** The
original recordings are not in the repository, so we made new ones. The
GPU also shares system memory here. Both memory columns include the model
weights, so do not add them up.

The recordings follow the same recipe, with two Piper voices per language.
The four short files last 26 to 34 seconds and total 372 reference words.
In the two harder copies, every second reply starts 0.8 seconds early, over
white noise 20 dB below the speech. For each model they account for all
but one of the errors in both WER columns. The long recording repeats the
English script nine times (882 words). Both models misheard the same word
in each repetition.

The host was a MacBook Pro with 14 CPU cores, 20 GPU cores and 48 GB of
memory, running macOS 15. We used commit 9dff055 and the [timing
method](#timing-method) below, with three passes over every file. Memory
comes from separate passes, three over the short files and one over the
long recording. Extra GPU memory is the rise in the system's
`IOAccelerator` counter, which other apps can affect.

Recognition and speaker detection ran in separate processes, because the
combined pass requires Vulkan. We did not run Hex, and Recorder has no
CPU-only option on macOS. Notes models were not timed.

## Timing method

The host ran Ubuntu on an Intel Core i7-10750H with 30.5 GiB RAM and an
NVIDIA GTX 1650 Ti Max-Q with 4 GiB VRAM. We compared two Recorder builds
with [Hex 3.9.1](https://github.com/anomalyco/hex/releases/tag/v3.9.1).

The original build capped speech regions at 25 seconds, used 300 ms of
padding and ran speaker detection separately. The optimized build raised
the cap to 35 seconds, doubled the padding to 600 ms and reused verified
speech tools. For single-track recordings on Vulkan, it ran recognition
and speaker detection in one process with either Q8 model.

The new scripts and long recording used a later local build with the same
optimized single-track pipeline. A repeat run reproduced every short-file
word sequence and speaker error count.

Recorder ran offline with six threads, an explicit language and
`--no-summary`, including timestamps, speaker assignment and Markdown.
Hex ran `transcribe --json` with its own worker selection and returned
text. Both apps inherited `OMP_NUM_THREADS=6` and used different model
conversions.

Each short-file GPU row covers three passes over four inputs after a warm-up.
We rotated command order and timed fresh processes including model loading.
Audio / wall divides total audio duration by total elapsed time. The memory
columns show the median per-run peak of summed process-tree RSS and of
device-wide GPU usage above the starting level, sampled every 25 ms.
We normalized case, discarded punctuation and counted word edits against
script order. Repetitions measure timing variation and reuse the same words.

## Speech detection thresholds

We compared Silero v6.2's default threshold of 0.50 with 0.05 in speech.cpp
v0.20.0 for [Cohere Nano](adr/0007-nano-speech-detection.md) and
[full Q8](adr/0008-cohere-q8-detection.md). Each row pools word errors
across recordings that finished at both thresholds. The two models used
different sample sizes on NOTSOFAR and German parliamentary speech.

| Model | Sample | Reference words | WER at 0.50 | WER at 0.05 |
|---|---|---:|---:|---:|
| Nano | 17 English MSU clips | 11,352 | 46.28% | 35.34% |
| Full Q8 | 17 English MSU clips | 11,352 | 45.28% | 34.72% |
| Nano | 9 English NOTSOFAR meetings | 11,923 | 27.38% | 27.86% |
| Full Q8 | 5 English NOTSOFAR meetings | 6,890 | 29.54% | 30.00% |
| Nano | 57 German parliamentary clips | 9,147 | 7.39% | 7.27% |
| Full Q8 | 19 German parliamentary clips | 3,035 | 5.07% | 4.98% |
| Nano | 4 German VERBMOBIL scheduling exchanges | 459 | 9.15% | 9.15% |
| Full Q8 | 4 German VERBMOBIL scheduling exchanges | 459 | 8.50% | 8.06% |

The MSU clips came from three sessions. We set the language to English
and used three clips to choose the threshold. At 0.05, Nano made 1,457
fewer deletions, 92 more insertions and 123 more substitutions. Full Q8
improved on all 17 clips, with 1,199 fewer errors overall. With identical
Nemotron intervals, speaker-attributed WER fell from 59.74% to 54.11%
on Nano and from 59.13% to 53.73% on full Q8.

The other sets used automatic language detection and measured recognition
only. Lowering the volume on five NOTSOFAR meetings did not reproduce
Nano's MSU gain. On a tenth meeting, Nano hit its output limit at 0.50
on both GPU and CPU. It finished at 0.05 with 50.20% WER. We excluded
that meeting from the table. Full Q8 completed all its tests at both
thresholds, with 32 more errors on NOTSOFAR and five fewer across the
German sets at 0.05. Neither German set tested overlapping team meetings.

## Speech region length and padding

We varied the [region settings](adr/0015-cohere-context.md) in speech.cpp
v0.20.0 on the [four short files](#short-files-on-vulkan). The table
counts word errors across the same 330 reference words at each setting.

| Region cap and padding | Nano | Full Q8 |
|---|---:|---:|
| 25 s and 300 ms | 13 | 7 |
| 35 s and 300 ms | 10 | 7 |
| 35 s and 600 ms | 10 | 4 |

On a separate 1,288-word synthetic English meeting with corrections,
full Q8 went from seven errors to zero. On 14 short eSpeak language
samples totaling 905 characters, character errors fell from 159 to 144
for Nano and from 133 to 125 for full Q8. Some languages regressed,
including Dutch for both models.

## Echo cancellation

With synthetic echo and no local speech, Cohere Nano and full Q8 each
transcribed 75 extra microphone words across the English and German
tests. With [Sonora 0.3.0](adr/0016-echo-cancellation.md), neither model
transcribed any extra words. In a control with overlapping voices and
no echo, both models lost a genuine one-word reply after processing.

We also tested five minutes of [AMI](https://groups.inf.ed.ac.uk/ami/corpus/)
meeting EN2004a (05:00–10:00). Each headset served in turn as the mic,
with the other three summed as playback. We added 35% of the playback
signal to the mic with a 180 ms delay. Nano's microphone WER fell from
251% to 44% with Sonora. Insertions can push WER above 100%. This test
simulates echo on one excerpt. Results may differ with real loudspeakers
and microphones.
