# 0007. Tune speech detection for Cohere Nano

**Accepted**

## Context

The default Silero detector sometimes discarded whole passages before
recognition. In one English MSU clip, the first recognized word arrived
25 seconds into the recording. Adding padding cannot recover a region
the detector has already discarded.

## Decision

Pass `--threshold 0.05` to [speech.cpp recognition](../../src/speech.rs) when
the [selected model](../../src/models.rs) is Cohere Nano Q8. This includes
`--asr-model cohere2-nano`. Keep the 25-second maximum per speech region,
native timestamps and full-track diarization.
[ADR 0008](0008-cohere-q8-detection.md) extends the decision to full Q8.

## Evidence

Local tests used speech.cpp v0.20.0, Silero v6.2 and the same audio at both
thresholds. Word error rate counts substitutions, insertions and deletions
divided by the reference word count across paired, completed files.

| Audio | Reference words | Default 0.50 | Nano 0.05 |
|---|---:|---:|---:|
| MSU English, 17 clips from three sessions | 11,352 | 46.28% | 35.34% |
| NOTSOFAR English, nine paired meetings | 11,923 | 27.38% | 27.86% |
| German parliamentary speech, 57 clips | 9,147 | 7.39% | 7.27% |
| German VERBMOBIL scheduling dialogue, four exchanges | 459 | 9.15% | 9.15% |

Three MSU clips helped select the threshold. On MSU we measured 1,457
fewer deletions, 92 more insertions and 123 more substitutions.
Speaker-attributed word error fell from 59.74% to 54.11% with identical
diarization intervals.

MSU used explicit English. The independent checks used automatic language
selection and measured recognition only. The default hit the model's output
limit on a tenth NOTSOFAR meeting on both GPU and CPU. Nano at 0.05 completed
it with 50.20% word error. That meeting is excluded from the paired comparison.

## Consequences

We prioritize recovering missing passages and completing recordings over the
small regression on the paired NOTSOFAR meetings. Lowering the volume on five
of those meetings did not reproduce the MSU gain. The German samples leave
overlapping team meetings untested. Recheck these trade-offs when changing
the detector or recognizer, especially on noisy meetings and long pauses.
