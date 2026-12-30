# Research notes

Alternatives considered for Recorder and ideas for future work, as of December
2026. The [README](README.md) and [decision records](docs/adr/README.md)
describe what Recorder does today. The [model comparison](docs/model-comparison.md)
has our own measurements.

## Speech recognition

Published word error rates in percent. Lower is better.

| Model | German FLEURS | English FLEURS | English AMI | German conversations |
|---|---:|---:|---:|---:|
| Cohere Transcribe 2 | **2.45** | 2.98 | **6.52** | 8.6 |
| Voxtral Small 24B | 2.63 | **2.85** | 13.25 | — |
| Whisper large-v3-turbo | 3.64 | 4.05 | 7.01 | **8.3** |
| Cohere Transcribe 2 Nano | 3.68 | 3.95 | 7.70 | 9.6 |
| Whisper large-v3 | 3.77 | 3.95 | 13.63 | 11.6 |
| Qwen3-ASR-1.7B | 3.93 | 3.06 | 8.31 | — |
| Parakeet TDT 0.6B v3 | 5.01 | 4.84 | 9.01 | 14.2 |

The first three columns come from [Cohere](https://huggingface.co/CohereLabs/cohere-transcribe-2.0#results).
They list the turbo model as `thewhisper-large-v3-turbo`. FLEURS is read speech
and AMI is recorded meetings. The last column is an
[independent test](https://memozero.io/en/blog/cohere-transcribe-2-german-speech-recognition/)
on two conversations totaling 42 minutes, too few to separate the top models.

Cohere also aligns words in the same model. Speaker attribution depends on this
word timing. The published timing tests cover English, French and Dutch, but not
German.

Other candidates:

- [Nemotron 3.5 ASR Streaming](https://huggingface.co/nvidia/nemotron-3.5-asr-streaming-0.6b)
  for live captions.
- [Salesforce SOV-Transcribe-1](https://huggingface.co/salesforce-sovereign-intelligence/SOV-Transcribe-1)
  for names and technical terms. It accepts context hints but needs separate
  alignment and much more storage.
- [Nemotron 3.5 Transcribe 30B-A4B](https://huggingface.co/nvidia/NVIDIA-Nemotron-3.5-Transcribe-30B-A4B)
  for workstations. It returns speakers and word timing in one pass.

## Speaker identification

In an [independent comparison](https://memozero.io/en/blog/speaker-diarization-models-comparison/)
[Nemotron 3 Diarization](https://huggingface.co/nvidia/Nemotron-3-Diarization)
assigned 3.8% of words to the wrong speaker, against 15.4% for pyannote
Community-1. Much of the test audio was constructed. On two AMI meetings
Nemotron missed 30.3% of the speaking time, against 14.8% for pyannote 3.1.

[pyannote Community-1](https://huggingface.co/pyannote/speaker-diarization-community-1)
remains an option for more than eight speakers. Its download requires a Hugging
Face account.

## Future work

- **Capture on macOS** with [Core Audio process taps](https://developer.apple.com/documentation/CoreAudio/capturing-system-audio-with-core-audio-taps).
- **Capture a single app** instead of the whole output. A browser stream can
  still include other tabs.
- **Clock drift correction** for long recordings where the microphone and
  playback drift apart. Test how drift affects [echo cancellation](docs/adr/0016-echo-cancellation.md).
- **Live captions** as a draft that the final transcript replaces.
- **Suggest names for returning voices** with speaker embeddings such as
  [ReDimNet2+](https://huggingface.co/lab260/redimnet2-plus). Require consent
  for each voice, show matches as suggestions and store profiles encrypted and
  apart from the exports. Under the GDPR, voice templates used to identify
  people can be [special-category data](https://eur-lex.europa.eu/eli/reg/2016/679/oj/eng).
