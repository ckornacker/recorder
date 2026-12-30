//! Timed transcription and speaker turns.
use crate::{
    AsrModel, Event, Language, Meeting, Recorder, ToolError, Track,
    assets::{SpeechAssets, WhisperRuntime},
    process::json_error,
};
use anyhow::{Context, Result, ensure};
use serde::Deserialize;
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    process::Command,
};

/// Voices the diarizer can tell apart on one track.
const MAX_SPEAKERS: usize = 8;

/// speech.cpp output for one file.
#[derive(Deserialize)]
struct Recognition {
    file: PathBuf,
    text: String,
    stop: String,
    #[serde(default)]
    tokens: Vec<Word>,
    #[serde(default)]
    segments: Vec<Word>,
    #[serde(default)]
    regions: Vec<Region>,
}

/// With --diarize speech.cpp clips whole-track speaker intervals to
/// each recognized region. Times still refer to the original recording.
#[derive(Deserialize)]
struct Region {
    speakers: Vec<Interval>,
}

enum Passage {
    Timed(Vec<Word>, Option<Vec<Interval>>),
    Untimed(String),
}

#[derive(Deserialize)]
struct Word {
    start: f64,
    end: f64,
    text: String,
}

#[derive(Deserialize)]
struct Diarization {
    segments: Vec<Interval>,
}

impl Diarization {
    fn validated(mut self) -> Result<Vec<Interval>> {
        self.segments.sort_by(|a, b| a.start.total_cmp(&b.start));
        ensure!(
            self.segments
                .iter()
                .all(|s| usize::from(s.speaker) < MAX_SPEAKERS
                    && s.start >= 0.0
                    && s.end >= s.start),
            "invalid diarization intervals"
        );
        Ok(self.segments)
    }
}

/// Activity of one voice. Speakers count from 0.
#[derive(Deserialize)]
struct Interval {
    start: f64,
    end: f64,
    speaker: u8,
}

#[derive(Debug, Clone)]
pub(crate) struct Turn {
    /// Citation ID such as `t001`, assigned by [`order_turns`].
    pub id: String,
    pub start: Option<f64>,
    /// 0 for a personal microphone. `None` if attribution is uncertain.
    pub speaker: Option<u8>,
    pub overlap: bool,
    pub text: String,
}

/// ID of a speaker in prompts and notes.
pub(crate) fn speaker_id(n: u8) -> String {
    format!("s{n}")
}

#[derive(Default)]
pub(crate) struct Transcription {
    pub turns: Vec<Turn>,
    pub speech_on_all_tracks: bool,
}

/// Lower thresholds pick up quiet voices. See ADRs 0007 to 0009.
fn vad_args(model: AsrModel) -> &'static [&'static str] {
    match model {
        AsrModel::Cohere2Nano | AsrModel::Cohere2 => &["--threshold", "0.05"],
        AsrModel::WhisperTurbo => &["--vad-threshold", "0.05"],
        AsrModel::Cohere2F16 => &[],
    }
}

fn read_recognitions(json: &[u8], files: &[&Path]) -> Result<Vec<Recognition>> {
    let results = serde_json::Deserializer::from_slice(json)
        .into_iter::<Recognition>()
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| json_error(&e))
        .context("reading speech.cpp recognition output")?;
    ensure!(
        results
            .iter()
            .map(|r| r.file.as_path())
            .eq(files.iter().copied()),
        "speech.cpp returned unexpected tracks"
    );
    ensure!(
        results.iter().all(|r| r.stop == "complete"),
        "transcription stopped early"
    );
    Ok(results)
}

/// speech.cpp exits with 3 if any region reached the output limit.
fn output_limit(error: &anyhow::Error) -> bool {
    error
        .downcast_ref::<ToolError>()
        .is_some_and(|e| e.status.code() == Some(3))
}

fn cohere_command(
    assets: &SpeechAssets,
    model: AsrModel,
    files: &[&Path],
    language: Language,
    extended: bool,
) -> Command {
    let mut command = Command::new(&assets.speech);
    command
        .arg("asr")
        .arg(&assets.asr)
        .arg("--vad")
        .arg(&assets.vad)
        .args(vad_args(model));
    if extended {
        command.args(["--max-speech-duration-s", "35", "--speech-pad-ms", "600"]);
    } else {
        command.args(["--max-speech-duration-s", "25"]);
    }
    command
        .args([
            "--timestamps",
            "--transcript-mode",
            "verbatim",
            "--format",
            "json",
            "--language",
            language.code(),
        ])
        .args(files);
    command
}

fn whisper_words(json: &[u8]) -> Result<Vec<Word>> {
    #[derive(Deserialize)]
    struct Output {
        transcription: Vec<Segment>,
    }
    #[derive(Deserialize)]
    struct Segment {
        offsets: Offsets,
        text: String,
    }
    #[derive(Deserialize)]
    struct Offsets {
        from: u64,
        to: u64,
    }
    let output: Output = serde_json::from_slice(json)
        .map_err(|e| json_error(&e))
        .context("reading Whisper output")?;
    let mut words = Vec::new();
    for segment in output.transcription {
        let text = segment.text.trim();
        if text.is_empty() {
            continue;
        }
        let Offsets { from, to } = segment.offsets;
        ensure!(to >= from, "invalid Whisper timing");
        // Whisper strips leading spaces from its word-sized segments.
        words.push(Word {
            start: from as f64 / 1000.,
            end: to as f64 / 1000.,
            text: format!(" {text}"),
        });
    }
    Ok(words)
}

impl<F: Fn(Event)> Recorder<F> {
    fn no_speech(&self, track: Option<Track>) {
        self.warn(match track {
            Some(track) => format!("No speech detected on the {track} track"),
            None => "No speech detected".into(),
        });
    }

    /// Exclude digital silence before preparing any models. Keep the track
    /// labels so a lone remaining mic is still treated as part of a pair.
    pub(crate) fn speech_tracks<'a>(
        &self,
        wav: &'a Path,
        system: Option<&'a Path>,
    ) -> Result<Vec<(&'a Path, Option<Track>)>> {
        let mut tracks = match system {
            Some(system) => vec![(wav, Some(Track::Mic)), (system, Some(Track::System))],
            None => vec![(wav, None)],
        };
        tracks.retain(|&(file, track)| {
            let silent = crate::wav::silent(file, &self.cancel).unwrap_or(false);
            if silent {
                self.no_speech(track);
            }
            !silent
        });
        self.cancel.check()?;
        Ok(tracks)
    }

    pub(crate) fn transcribe(
        &self,
        assets: &SpeechAssets,
        tracks: &[(&Path, Option<Track>)],
        job: &Meeting,
        work: &Path,
    ) -> Result<Transcription> {
        let paired = tracks.iter().any(|(_, track)| track.is_some());
        let track_count = if paired { 2 } else { 1 };
        for &(_, track) in tracks {
            self.emit(Event::Transcribing { track });
        }
        // One process loads the model once and recognizes each file separately.
        let files: Vec<_> = tracks.iter().map(|&(file, _)| file).collect();
        let results = match &assets.whisper {
            Some(runtime) => self.whisper(assets, runtime, &files, job.language, work)?,
            None => self.cohere(assets, &files, job.language, !paired)?,
        };
        let shared_mic = paired && job.shared_mic;
        let mut turns = vec![];
        let mut recognized_tracks = 0;
        for (&(file, track), passage) in tracks.iter().zip(results) {
            let personal_mic = track == Some(Track::Mic) && !shared_mic;
            let track_turns = match passage {
                Passage::Timed(words, _) if words.is_empty() => {
                    self.no_speech(track);
                    continue;
                }
                Passage::Timed(words, _) if personal_mic => join(&words, None),
                Passage::Timed(words, intervals) => {
                    self.emit(Event::Diarizing);
                    let intervals = match intervals {
                        Some(intervals) => intervals,
                        None => self.diarize(assets, file)?,
                    };
                    join(&words, Some(&intervals))
                }
                Passage::Untimed(text) => vec![Turn {
                    id: String::new(),
                    start: None,
                    speaker: personal_mic.then_some(0),
                    overlap: false,
                    text,
                }],
            };
            if track_turns.iter().any(|t| !t.text.trim().is_empty()) {
                recognized_tracks += 1;
            }
            turns.extend(track_turns.into_iter().map(|turn| (track, turn)));
        }
        Ok(Transcription {
            turns: order_turns(turns, shared_mic),
            speech_on_all_tracks: recognized_tracks == track_count,
        })
    }

    fn cohere(
        &self,
        assets: &SpeechAssets,
        files: &[&Path],
        language: Language,
        single_track: bool,
    ) -> Result<Vec<Passage>> {
        let model = self.settings.asr();
        let q8 = matches!(model, AsrModel::Cohere2Nano | AsrModel::Cohere2);
        let mut vulkan = assets.vulkan.as_ref();
        let parse = |out: Vec<u8>| {
            read_recognitions(&out, files)?
                .into_iter()
                .map(|r| self.passage(r))
                .collect::<Result<Vec<_>>>()
        };
        let mut run = |extended: bool| {
            let command = cohere_command(assets, model, files, language, extended);
            // Share one Vulkan startup for single-track Q8. Never load a
            // diarizer for a personal mic. If both models don't fit together,
            // each can still run separately on the GPU with its own CPU retry.
            if extended
                && single_track
                && let Some(gpu) = vulkan
            {
                let mut joint = gpu.command(&command);
                joint.arg("--diarize").arg(&assets.diarizer);
                match self.run_inference(joint).and_then(parse) {
                    Ok(out) => return Ok(out),
                    Err(e) if output_limit(&e) => return Err(e),
                    Err(_) => {
                        self.cancel.check()?;
                        self.warn("Combined speech processing failed. Retrying in separate steps");
                    }
                }
            }
            // A capped Q8 result needs shorter regions, even on a working GPU.
            self.inference_with_fallback(command, &mut vulkan, |e| !q8 || !output_limit(e))
                .and_then(parse)
        };
        match run(q8) {
            Err(e) if q8 && output_limit(&e) => {
                self.cancel.check()?;
                self.warn("Speech output limit reached. Retrying with shorter regions");
                run(false)
            }
            result => result,
        }
    }

    /// Prefer word timing, then sentence timing, then untimed text.
    fn passage(&self, result: Recognition) -> Result<Passage> {
        if result.text.trim().is_empty() {
            return Ok(Passage::Timed(vec![], None));
        }
        let intervals = if result.regions.is_empty() {
            None
        } else {
            let segments = result
                .regions
                .into_iter()
                .flat_map(|r| r.speakers)
                .collect();
            Some(Diarization { segments }.validated()?)
        };
        let complete = |words: &[Word]| {
            let text: String = words.iter().map(|w| w.text.as_str()).collect();
            text.split_whitespace().eq(result.text.split_whitespace())
        };
        if complete(&result.tokens) {
            Ok(Passage::Timed(result.tokens, intervals))
        } else if complete(&result.segments) {
            self.warn("Using sentence timing because word timing is incomplete");
            Ok(Passage::Timed(result.segments, intervals))
        } else {
            self.warn("Missing timing. Keeping text without guessing timestamps");
            Ok(Passage::Untimed(result.text))
        }
    }

    fn whisper(
        &self,
        assets: &SpeechAssets,
        runtime: &WhisperRuntime,
        files: &[&Path],
        language: Language,
        work: &Path,
    ) -> Result<Vec<Passage>> {
        let mut command = Command::new(&runtime.program);
        command
            .arg("--model")
            .arg(&assets.asr)
            .args(["--vad", "--vad-model"])
            .arg(&assets.vad)
            .args(vad_args(AsrModel::WhisperTurbo))
            .args([
                "--language",
                language.code(),
                "--max-len",
                "1",
                "--split-on-word",
                "--output-json",
            ]);
        // By default the output lands beside the recording.
        let outputs: Vec<_> = (0..files.len())
            .map(|i| work.join(format!("whisper-{i}")))
            .collect();
        for output in &outputs {
            command.arg("--output-file").arg(output);
        }
        command.args(files);
        let mut gpu = runtime.vulkan.as_ref();
        self.inference(command, &mut gpu)?;
        outputs
            .iter()
            .map(|path| {
                let json =
                    fs::read(path.with_extension("json")).context("missing Whisper track")?;
                Ok(Passage::Timed(whisper_words(&json)?, None))
            })
            .collect()
    }

    /// Diarize a whole track in one pass to keep speaker numbers across pauses.
    fn diarize(&self, assets: &SpeechAssets, wav: &Path) -> Result<Vec<Interval>> {
        let mut command = Command::new(&assets.speech);
        command
            .arg("diarize")
            .arg(&assets.diarizer)
            .args(["--format", "json"])
            .arg(wav);
        let mut gpu = assets.vulkan.as_ref();
        serde_json::from_slice::<Diarization>(&self.inference(command, &mut gpu)?)
            .map_err(|e| json_error(&e))
            .context("reading speech.cpp diarization output")?
            .validated()
    }
}

/// Merge both tracks by start time and assign IDs by position. Untimed turns
/// come last. A shared microphone needs new speaker numbers, because both
/// tracks count from 1.
fn order_turns(mut turns: Vec<(Option<Track>, Turn)>, shared_mic: bool) -> Vec<Turn> {
    turns.sort_by(|(_, a), (_, b)| {
        a.start
            .unwrap_or(f64::INFINITY)
            .total_cmp(&b.start.unwrap_or(f64::INFINITY))
    });
    let mut numbers = BTreeMap::new();
    turns
        .into_iter()
        .enumerate()
        .map(|(index, (track, mut turn))| {
            turn.id = format!("t{:03}", index + 1);
            if shared_mic && let Some(local) = turn.speaker {
                let next = numbers.len() as u8 + 1;
                turn.speaker = Some(*numbers.entry((track, local)).or_insert(next));
            }
            turn
        })
        .collect()
}

/// Find who spoke a word and whether voices overlapped during it. Silence and
/// close ties are too unreliable to name a speaker.
fn assign(word: &Word, segments: &[Interval]) -> (Option<u8>, bool) {
    let end = word.end.max(word.start + 0.001);
    let mut scores = [0f64; MAX_SPEAKERS];
    let mut overlap = false;
    let mut last_end = word.start;
    for segment in segments.iter().take_while(|s| s.start < end) {
        let start = segment.start.max(word.start);
        let stop = segment.end.min(end);
        if stop <= start {
            continue;
        }
        if start < last_end {
            overlap = true;
        }
        last_end = last_end.max(stop);
        scores[usize::from(segment.speaker)] += stop - start;
    }
    let mut ranked: Vec<(u8, f64)> = (1..).zip(scores).collect();
    ranked.sort_by(|(_, a), (_, b)| b.total_cmp(a));
    let (speaker, best) = ranked[0];
    let certain = best > 0.0 && ranked[1].1 < 0.8 * best;
    (certain.then_some(speaker), overlap)
}

/// Group words into turns, splitting at speaker changes, pauses and a maximum
/// length. Without diarization every word belongs to speaker 0.
fn join(words: &[Word], diarization: Option<&[Interval]>) -> Vec<Turn> {
    let mut turns: Vec<Turn> = vec![];
    let segments = diarization.unwrap_or_default();
    let mut first = 0;
    let mut last_end = 0.0;
    for word in words {
        while first < segments.len() && segments[first].end <= word.start {
            first += 1;
        }
        let (speaker, overlap) = match diarization {
            Some(_) => assign(word, &segments[first..]),
            None => (Some(0), false),
        };
        if let Some(t) = turns.last_mut().filter(|t| {
            t.speaker == speaker
                && t.overlap == overlap
                && word.start - last_end < 1.6
                && t.start.is_some_and(|start| word.start - start < 30.0)
                && t.text.len() < 600
        }) {
            t.text.push_str(&word.text);
        } else {
            turns.push(Turn {
                id: String::new(),
                start: Some(word.start),
                speaker,
                overlap,
                text: word.text.trim_start().to_owned(),
            });
        }
        last_end = word.end;
    }
    turns
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Cancellation, Settings, retention_reason};
    use std::cell::Cell;

    fn transcribe(input: &str, system: Option<&str>, shared_mic: bool) -> (Transcription, String) {
        let assets = SpeechAssets::stub();
        let work = assets.speech.parent().unwrap();
        let events = Cell::new(0);
        let recorder = Recorder::new(Settings::new(work), Cancellation::default(), |event| {
            if matches!(event, Event::Diarizing) {
                events.set(events.get() + 1);
            }
        });
        let job = Meeting {
            shared_mic,
            ..Meeting::default()
        };
        let tracks = recorder
            .speech_tracks(Path::new(input), system.map(Path::new))
            .unwrap();
        let result = recorder.transcribe(&assets, &tracks, &job, work).unwrap();
        let calls = fs::read_to_string(assets.speech.with_extension("calls")).unwrap_or_default();
        assert_eq!(events.get(), calls.lines().count());
        (result, calls)
    }

    #[test]
    fn combined_gpu_pass_uses_word_times_and_falls_back_to_separate_steps() -> Result<()> {
        let mut assets = SpeechAssets::stub();
        let work = assets.speech.parent().unwrap();
        let warnings = Cell::new(0);
        let events = Cell::new(0);
        let recorder =
            Recorder::new(
                Settings::new(work),
                Cancellation::default(),
                |event| match event {
                    Event::Diarizing => events.set(events.get() + 1),
                    Event::Warning { .. } => warnings.set(warnings.get() + 1),
                    _ => {}
                },
            );
        assets.vulkan = recorder.speech_gpu(assets.speech.clone())?;
        let run = |wav: &str, system| {
            let tracks = recorder.speech_tracks(Path::new(wav), system)?;
            recorder.transcribe(&assets, &tracks, &Meeting::default(), work)
        };
        let calls = assets.speech.with_extension("calls");
        let combined = run("combined.wav", None)?;
        assert_eq!(combined.turns.len(), 2);
        assert_eq!(combined.turns[0].speaker, Some(4));
        assert_eq!(combined.turns[1].speaker, Some(1));
        assert_eq!(combined.turns[1].start, Some(3.0));
        assert!(!calls.exists());
        assert_eq!(events.get(), 1);
        run("mic.wav", Some(Path::new("system.wav")))?;
        assert_eq!(warnings.get(), 0);
        let retried = run("mic.wav", None)?;
        assert_eq!(retried.turns[2].speaker, Some(8));
        assert_eq!(warnings.get(), 1);
        assert_eq!(events.get(), 3);
        assert_eq!(fs::read_to_string(calls)?, "system.wav\nmic.wav\n");
        let recovered = run("malformed.wav", None)?;
        assert_eq!(recovered.turns[0].speaker, Some(1));
        assert_eq!(warnings.get(), 2);
        Ok(())
    }

    #[test]
    fn both_diarization_paths_reject_invalid_intervals() {
        for segment in [
            interval(0., 1., 8),
            interval(-1., 0., 1),
            interval(2., 1., 0),
        ] {
            assert!(
                Diarization {
                    segments: vec![segment]
                }
                .validated()
                .is_err()
            );
        }
    }

    #[test]
    fn shared_mic_numbers_distinct_voices_in_merged_order() {
        let speakers = |t: &Transcription| t.turns.iter().map(|t| t.speaker).collect::<Vec<_>>();
        let (personal, calls) = transcribe("mic.wav", Some("system.wav"), false);
        assert_eq!(calls, "system.wav\n");
        assert_eq!(speakers(&personal), [Some(1), Some(0), Some(1)]);
        let (shared, calls) = transcribe("mic.wav", Some("system.wav"), true);
        assert_eq!(calls, "mic.wav\nsystem.wav\n");
        assert_eq!(
            speakers(&shared),
            [Some(1), Some(2), None, Some(3), Some(2), Some(1)]
        );
        let (mixed, calls) = transcribe("mic.wav", None, true);
        assert_eq!(calls, "mic.wav\n");
        assert_eq!(speakers(&mixed), [Some(1), None, Some(8), Some(1)]);
    }

    #[test]
    fn digital_silence_skips_inference_and_keeps_track_identity_and_audio() -> Result<()> {
        let assets = SpeechAssets::stub();
        let work = assets.speech.parent().unwrap();
        let empty = work.join("zeros.wav");
        let mut data = crate::wav::wav_header(32000).to_vec();
        data.resize(data.len() + 32000, 0);
        fs::write(&empty, &data)?;
        let warnings = Cell::new(0);
        let recorder = Recorder::new(Settings::new(work), Cancellation::default(), |event| {
            if matches!(event, Event::Warning { .. }) {
                warnings.set(warnings.get() + 1);
            }
        });
        let run = |mic: &Path, system: &Path| {
            let tracks = recorder.speech_tracks(mic, Some(system))?;
            recorder.transcribe(&assets, &tracks, &Meeting::default(), work)
        };
        let mic = run(Path::new("mic.wav"), &empty)?;
        assert!(mic.turns.iter().all(|turn| turn.speaker == Some(0)));
        assert!(!mic.turns.is_empty() && !mic.speech_on_all_tracks);
        let playback = run(&empty, Path::new("system.wav"))?;
        assert!(!playback.turns.is_empty() && !playback.speech_on_all_tracks);
        assert_eq!(
            fs::read_to_string(assets.speech.with_extension("calls"))?,
            "system.wav\n"
        );
        assert_eq!(warnings.get(), 2);
        assert_eq!(fs::read(empty)?, data);
        Ok(())
    }

    #[test]
    fn retention_counts_speech_on_each_track_even_without_attribution() {
        for shared in [false, true] {
            let job = Meeting {
                shared_mic: shared,
                ..Meeting::default()
            };
            let mic_call = if shared { "mic.wav\n" } else { "" };
            let both = format!("{mic_call}system.wav\n");
            for (mic, system, keep, expected_calls) in [
                ("silent.wav", "system.wav", true, "system.wav\n"),
                ("mic.wav", "silent.wav", true, mic_call),
                ("mic.wav", "system.wav", false, &both),
                ("untimed.wav", "untimed.wav", false, ""),
            ] {
                let (result, calls) = transcribe(mic, Some(system), shared);
                assert_eq!(calls, expected_calls);
                assert_eq!(
                    retention_reason(&job, result.speech_on_all_tracks, false).is_some(),
                    keep,
                    "{mic}, {system}, shared={shared}"
                );
                assert!(retention_reason(&job, result.speech_on_all_tracks, true).is_some());
                if mic == "untimed.wav" {
                    assert_eq!(result.turns[0].speaker, (!shared).then_some(0));
                    assert_eq!(result.turns[1].speaker, None);
                }
            }
        }
    }

    #[test]
    fn output_limit_discards_partial_text_and_retries_with_shorter_regions() {
        let assets = SpeechAssets::stub();
        for model in [
            AsrModel::Cohere2,
            AsrModel::Cohere2Nano,
            AsrModel::Cohere2F16,
        ] {
            let retried = Cell::new(false);
            let mut settings = Settings::new("cache");
            settings.asr_model = Some(model);
            let recorder = Recorder::new(settings, Cancellation::default(), |event| {
                if let Event::Warning { message } = event
                    && message.contains("output limit")
                {
                    assert!(!retried.replace(true));
                }
            });
            let tracks = recorder
                .cohere(&assets, &[Path::new("limit.wav")], Language::Auto, true)
                .unwrap();
            assert!(matches!(&tracks[..], [Passage::Untimed(text)] if text == "Recovered"));
            assert_eq!(retried.get(), model != AsrModel::Cohere2F16);
        }
    }

    #[test]
    fn vulkan_output_limit_shortens_regions_before_any_cpu_retry() -> Result<()> {
        for paired in [true, false] {
            let mut assets = SpeechAssets::stub();
            let recorder = Recorder::new(Settings::new("cache"), Cancellation::default(), |_| {});
            assets.vulkan = recorder.speech_gpu(assets.speech.clone())?;
            let mut files = vec![Path::new("limit.wav")];
            if paired {
                files.push(Path::new("system.wav"));
            }
            let results = recorder.cohere(&assets, &files, Language::Auto, !paired)?;
            assert!(matches!(&results[0], Passage::Untimed(text) if text == "Recovered"));
            let calls = fs::read_to_string(assets.speech.with_extension("asr"))?;
            let calls: Vec<_> = calls.lines().collect();
            assert_eq!(calls.len(), 2, "{calls:?}");
            assert!(calls.iter().all(|args| args.contains("--device Vulkan0")));
            assert_eq!(calls[0].contains("--diarize"), !paired);
            assert!(!calls[1].contains("--diarize"));
            assert!(calls[1].contains("--max-speech-duration-s 25"));
        }
        Ok(())
    }

    #[test]
    fn only_quantized_cohere_and_whisper_use_sensitive_detection() {
        for (model, args) in [
            (AsrModel::Cohere2Nano, &["--threshold", "0.05"][..]),
            (AsrModel::Cohere2, &["--threshold", "0.05"]),
            (AsrModel::Cohere2F16, &[]),
            (AsrModel::WhisperTurbo, &["--vad-threshold", "0.05"]),
        ] {
            assert_eq!(vad_args(model), args);
        }
    }

    #[test]
    fn paired_results_must_match_the_input_tracks_in_order() {
        let mic = Path::new("mic.wav");
        let system = Path::new("system.wav");
        let json = br#"{"file":"mic.wav","text":"","stop":"complete"}
            {"file":"system.wav","text":"Hello","stop":"complete"}"#;
        let paired = read_recognitions(json, &[mic, system]).unwrap();
        assert_eq!(paired[1].text, "Hello");
        assert!(read_recognitions(json, &[system, mic]).is_err());
        assert!(read_recognitions(json, &[mic]).is_err());
        assert!(read_recognitions(&[], &[mic, system]).is_err());
    }

    #[test]
    fn malformed_output_is_reported_without_quoting_speech() {
        let track = Path::new("mic.wav");
        let recognition = br#"{"file":"mic.wav","stop":"complete","text":["secret plan"]}"#;
        let stopped = br#"{"file":"mic.wav","stop":"secret plan","text":"partial"}"#;
        let error = read_recognitions(stopped, &[track]).err().unwrap();
        assert!(!format!("{error:#}").contains("secret"));
        let whisper = br#"{"transcription":[{"offsets":"secret plan","text":""}]}"#;
        for error in [
            read_recognitions(recognition, &[track]).err().unwrap(),
            whisper_words(whisper).err().unwrap(),
        ] {
            let message = format!("{error:#}");
            assert!(message.contains("unexpected JSON fields or types"));
            assert!(!message.contains("secret"), "{message}");
        }
    }

    #[test]
    fn whisper_converts_milliseconds_and_keeps_word_boundaries() {
        let words = whisper_words(
            br#"{"transcription":[
            {"offsets":{"from":0,"to":100},"text":""},
            {"offsets":{"from":1250,"to":1420},"text":"Guten"},
            {"offsets":{"from":1420,"to":1750},"text":" Tag!"} ]}"#,
        )
        .unwrap();
        assert_eq!(words[0].start, 1.25);
        assert_eq!(words[1].end, 1.75);
        assert_eq!(join(&words, None)[0].text, "Guten Tag!");
        assert!(
            whisper_words(br#"{"transcription":[]}"#)
                .unwrap()
                .is_empty()
        );
        assert!(whisper_words(br#"{"transcription":[{"text":"oops"}]}"#).is_err());
    }

    fn interval(start: f64, end: f64, speaker: u8) -> Interval {
        Interval {
            start,
            end,
            speaker,
        }
    }

    fn word(start: f64, text: &str) -> Word {
        Word {
            start,
            end: start + 0.4,
            text: text.into(),
        }
    }

    #[test]
    fn splits_inside_sentence_preserving_reappearing_voice() {
        let words = [
            word(0.1, "Guten"),
            word(0.5, " Tag."),
            word(1.0, " Hello!"),
            word(3.0, " Danke."),
        ];
        let turns = join(
            &words,
            Some(&[
                interval(0., 1.05, 0),
                interval(1.05, 2., 1),
                interval(3., 4., 0),
            ]),
        );
        assert_eq!(
            turns.iter().map(|t| t.speaker).collect::<Vec<_>>(),
            [Some(1), Some(2), Some(1)]
        );
        assert_eq!(turns[0].text, "Guten Tag.");
    }

    #[test]
    fn interleaves_both_tracks_and_renumbers_evidence_without_losing_overlaps() {
        let mut mic = join(
            &[word(1., "One"), word(1.3, " two"), word(4., "Three")],
            None,
        );
        let system = join(
            &[word(0., "Before"), word(1.2, "During"), word(6., "After")],
            Some(&[
                interval(0., 1., 0),
                interval(1., 3., 1),
                interval(6., 7., 0),
            ]),
        );
        mic.push(Turn {
            start: None,
            text: "Untimed".into(),
            ..mic[0].clone()
        });
        let mut turns: Vec<_> = mic.into_iter().map(|t| (Some(Track::Mic), t)).collect();
        turns.extend(system.into_iter().map(|t| (Some(Track::System), t)));
        let turns = order_turns(turns, false);
        assert_eq!(
            turns
                .iter()
                .map(|t| (t.id.as_str(), t.speaker, t.text.as_str()))
                .collect::<Vec<_>>(),
            [
                ("t001", Some(1), "Before"),
                ("t002", Some(0), "One two"),
                ("t003", Some(2), "During"),
                ("t004", Some(0), "Three"),
                ("t005", Some(1), "After"),
                ("t006", Some(0), "Untimed"),
            ]
        );
    }

    #[test]
    fn no_invented_attribution_for_gaps_or_ties() {
        assert_eq!(assign(&word(0., "test"), &[]), (None, false));
        assert_eq!(
            assign(
                &word(0., "test"),
                &[interval(0., 1., 0), interval(0., 1., 1)]
            ),
            (None, true)
        );
        assert_eq!(
            assign(
                &word(0., "test"),
                &[interval(0., 0.2, 0), interval(0.2, 1., 1)]
            ),
            (None, false)
        );
    }
}
