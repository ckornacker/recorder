//! Headless meeting recording, transcription and notes.
//!
//! [`Recorder`] runs a job on the calling thread and reports progress as
//! [`Event`]s. Use a worker thread, or run the CLI and read its JSONL output.
//!
//! ```no_run
//! use recorder::{Cancellation, CaptureOptions, Meeting, Recorder, Settings, StopRecording};
//! use std::path::PathBuf;
//!
//! # fn main() -> anyhow::Result<()> {
//! let recorder = Recorder::new(Settings::new("cache"), Cancellation::default(), |event| {
//!     println!("{event:?}");
//! });
//! let output = PathBuf::from("meeting");
//! let tracks = recorder.capture(&output, &CaptureOptions::default(), &StopRecording::default())?;
//! let meeting = Meeting {
//!     input: tracks.mic.clone(),
//!     output,
//!     ..Meeting::default()
//! };
//! let outputs = recorder.run_tracks(&meeting, &tracks.system)?;
//! if outputs.audio_retention_reason.is_none() {
//!     tracks.discard()?;
//! }
//! # Ok(())
//! # }
//! ```
mod assets;
#[cfg(any(target_os = "linux", target_os = "macos"))]
mod capture;
#[cfg(target_os = "macos")]
mod coreaudio;
mod echo;
mod language;
mod markdown;
mod models;
mod notes;
#[cfg(target_os = "linux")]
mod pipewire;
mod process;
mod speech;
mod text;
mod wav;

use anyhow::{Context, Result, ensure};
use serde::Serialize;
use std::{
    collections::BTreeMap,
    fmt, fs,
    io::Write,
    num::NonZeroUsize,
    os::unix::fs::{MetadataExt, PermissionsExt},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use tempfile::NamedTempFile;

pub use language::Language;
pub use models::{AsrModel, Capabilities, Profile, ProfileInfo, SummaryModel, capabilities};
pub use process::ToolError;

#[derive(Debug, Clone, Copy)]
pub struct Exports {
    pub transcript: bool,
    pub summary: bool,
}

impl Default for Exports {
    fn default() -> Self {
        Self {
            transcript: true,
            summary: true,
        }
    }
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct Outputs {
    pub transcript: Option<PathBuf>,
    pub summary: Option<PathBuf>,
    /// When present, keep the source audio even after a successful export.
    #[serde(skip)]
    pub audio_retention_reason: Option<&'static str>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum DeviceKind {
    Mic,
    Sink,
}

impl fmt::Display for DeviceKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Mic => "mic",
            Self::Sink => "sink",
        })
    }
}

#[derive(Debug, Serialize)]
pub struct AudioDevice {
    pub name: String,
    pub description: String,
    pub serial: u64,
    pub kind: DeviceKind,
}

/// One side of a paired recording.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Track {
    Mic,
    System,
}

impl fmt::Display for Track {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Mic => "mic",
            Self::System => "system",
        })
    }
}

#[derive(Debug, Clone)]
pub struct Settings {
    pub profile: Profile,
    /// Overrides the profile's speech model.
    pub asr_model: Option<AsrModel>,
    /// Overrides the profile's notes writer and disables its reviewer.
    pub summary_model: Option<SummaryModel>,
    pub exports: Exports,
    pub cache: PathBuf,
    pub offline: bool,
    /// Skip Vulkan on Linux, including during preparation.
    pub cpu_only: bool,
    pub threads: Option<NonZeroUsize>,
}

impl Settings {
    /// The default profile with both exports, downloading missing files.
    pub fn new(cache: impl Into<PathBuf>) -> Self {
        Self {
            profile: Profile::default(),
            asr_model: None,
            summary_model: None,
            exports: Exports::default(),
            cache: cache.into(),
            offline: false,
            cpu_only: false,
            threads: None,
        }
    }
}

#[derive(Default, Debug, Clone)]
pub struct Meeting {
    pub input: PathBuf,
    pub output: PathBuf,
    pub language: Language,
    pub summary_language: Language,
    /// Tell apart people sharing the microphone. Ignored by [`Recorder::run`].
    pub shared_mic: bool,
    /// Reduce playback leakage before transcription. Requires [`Recorder::run_tracks`].
    /// Keep both original tracks so the meeting can be processed again.
    pub echo_cancellation: bool,
    /// Display names by speaker number. A personal microphone is speaker 0.
    /// Other speakers use 1 to 8, or 1 to 16 with a shared microphone.
    pub names: BTreeMap<u8, String>,
}

impl Meeting {
    /// The chosen display name, or a default label in the output language.
    fn speaker_name(&self, n: u8, language: Language) -> String {
        if let Some(name) = self.names.get(&n) {
            return name.clone();
        }
        let labels = language.labels();
        match n {
            0 => labels.me.into(),
            _ => format!("{} {n}", labels.speaker),
        }
    }
}

#[derive(Debug, Default, Clone)]
pub struct CaptureOptions {
    /// Device name or serial from `Recorder::devices`. Defaults to the system input.
    pub mic: Option<String>,
    /// Output to monitor. Defaults to the PipeWire default sink or all outputs on macOS.
    pub sink: Option<String>,
    pub duration: Option<Duration>,
}

/// One-shot stop request for a capture. Unlike cancellation it allows inference.
#[derive(Clone, Default)]
pub struct StopRecording(Arc<AtomicBool>);

impl StopRecording {
    /// Returns true for the first stop request.
    pub fn stop(&self) -> bool {
        !self.0.swap(true, Ordering::Relaxed)
    }

    #[cfg(any(target_os = "linux", target_os = "macos"))]
    fn is_stopped(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }
}

#[derive(Debug)]
pub struct Tracks {
    pub mic: PathBuf,
    pub system: PathBuf,
    originals: [fs::Metadata; 2],
}

impl Tracks {
    /// Delete both recordings unless they were replaced since capture.
    pub fn discard(self) -> Result<()> {
        let remove = |path: &Path, original: &fs::Metadata| -> Result<()> {
            let current = path.symlink_metadata()?;
            ensure!(
                current.dev() == original.dev()
                    && current.ino() == original.ino()
                    && current.modified()? == original.modified()?,
                "file changed after capture"
            );
            fs::remove_file(path)?;
            Ok(())
        };
        let mic = remove(&self.mic, &self.originals[0])
            .with_context(|| format!("removing {}", self.mic.display()));
        let system = remove(&self.system, &self.originals[1])
            .with_context(|| format!("removing {}", self.system.display()));
        mic.and(system)
    }
}

/// Job progress. The CLI writes each event as one line of JSON.
#[derive(Serialize, Debug)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum Event {
    Capabilities(Capabilities),
    Preparing {
        profile: Profile,
    },
    Verifying {
        file: String,
    },
    Vulkan {
        device: String,
    },
    Download {
        file: String,
        bytes: u64,
        total: u64,
    },
    Devices {
        devices: Vec<AudioDevice>,
    },
    Recording {
        mic: String,
        sink: String,
    },
    Recorded {
        mic: PathBuf,
        system: PathBuf,
        duration_ms: u64,
    },
    Decoding,
    CancellingEcho,
    Transcribing {
        #[serde(skip_serializing_if = "Option::is_none")]
        track: Option<Track>,
    },
    Diarizing,
    Transcript {
        path: PathBuf,
        turns: usize,
    },
    Summarizing {
        part: usize,
        total: usize,
    },
    Warning {
        message: String,
    },
    Ready,
    Complete(Outputs),
    Cancelled,
    Error {
        message: String,
    },
}

/// Aborts a job from another thread. Clones share the same state.
#[derive(Default, Clone)]
pub struct Cancellation(Arc<AtomicBool>);

impl Cancellation {
    pub fn cancel(&self) {
        self.0.store(true, Ordering::Relaxed);
    }

    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }

    fn check(&self) -> Result<()> {
        ensure!(!self.is_cancelled(), "cancelled");
        Ok(())
    }
}

/// Runs capture, transcription and notes on the calling thread.
pub struct Recorder<F> {
    settings: Settings,
    cancel: Cancellation,
    on_event: F,
}

impl<F: Fn(Event)> Recorder<F> {
    /// `on_event` runs synchronously and should return quickly.
    pub fn new(settings: Settings, cancel: Cancellation, on_event: F) -> Self {
        Self {
            settings,
            cancel,
            on_event,
        }
    }

    fn emit(&self, event: Event) {
        (self.on_event)(event);
    }

    fn warn(&self, message: impl Into<String>) {
        self.emit(Event::Warning {
            message: message.into(),
        });
    }

    /// Download or verify all selected assets.
    pub fn prepare(&self) -> Result<()> {
        if self.settings.exports.transcript || self.settings.exports.summary {
            let gpu_name = self.speech_assets()?.into_gpu_name();
            if self.settings.exports.summary {
                self.summary_assets(gpu_name)?;
            }
        } else {
            self.cancel.check()?;
        }
        self.emit(Event::Ready);
        Ok(())
    }

    /// List devices without opening audio streams or loading models.
    pub fn devices(&self) -> Result<Vec<AudioDevice>> {
        self.cancel.check()?;
        #[cfg(target_os = "linux")]
        {
            Ok(self
                .pipewire_graph()?
                .iter()
                .filter_map(pipewire::audio_device)
                .collect())
        }
        #[cfg(target_os = "macos")]
        {
            coreaudio::devices()
        }
        #[cfg(not(any(target_os = "linux", target_os = "macos")))]
        anyhow::bail!("device selection requires Linux or macOS")
    }

    /// Record two synchronized WAV files without loading models. The caller
    /// owns the files and decides whether to retain them after processing.
    pub fn capture(
        &self,
        output: &Path,
        options: &CaptureOptions,
        stop: &StopRecording,
    ) -> Result<Tracks> {
        self.cancel.check()?;
        check_output(output, self.settings.exports)?;
        #[cfg(target_os = "linux")]
        {
            self.capture_pipewire(output, options, stop)
        }
        #[cfg(target_os = "macos")]
        {
            self.capture_coreaudio(output, options, stop)
        }
        #[cfg(not(any(target_os = "linux", target_os = "macos")))]
        {
            let _ = (options, stop);
            anyhow::bail!("live recording requires Linux or macOS")
        }
    }

    /// Process a single mixed recording and return the paths of its exports.
    /// The transcript is saved before notes generation starts.
    pub fn run(&self, job: &Meeting) -> Result<Outputs> {
        self.process(job, None)
    }

    /// Process aligned tracks with the microphone as [`Meeting::input`].
    pub fn run_tracks(&self, job: &Meeting, system: &Path) -> Result<Outputs> {
        self.process(job, Some(system))
    }

    fn process(&self, job: &Meeting, system: Option<&Path>) -> Result<Outputs> {
        self.cancel.check()?;
        ensure!(
            !job.echo_cancellation || system.is_some(),
            "echo cancellation requires separate microphone and system audio"
        );
        for path in std::iter::once(job.input.as_path()).chain(system) {
            ensure!(path.is_file(), "expected an audio file: {}", path.display());
        }
        let mut outputs = check_output(&job.output, self.settings.exports)?;
        ensure!(
            outputs.transcript.is_some() || outputs.summary.is_some(),
            "select at least one Markdown export for file processing"
        );
        if let Some(system) = system {
            let mic = job.input.metadata()?;
            let playback = system.metadata()?;
            ensure!(
                (mic.dev(), mic.ino()) != (playback.dev(), playback.ino()),
                "microphone and system audio must be separate files"
            );
        }
        let work = tempfile::Builder::new()
            .prefix("recorder-")
            .permissions(fs::Permissions::from_mode(0o700))
            .tempdir()?;
        let decode = |input: &Path, name: &str| {
            self.decode(input, work.path().join(name), job.echo_cancellation)
        };
        let audio = decode(&job.input, "audio.wav")?;
        let playback = system.map(|p| decode(p, "system.wav")).transpose()?;
        let mut tracks = self.speech_tracks(&audio, playback.as_deref())?;
        let cleaned;
        if job.echo_cancellation
            && let [(mic, _), (system, _)] = tracks.as_slice()
        {
            self.emit(Event::CancellingEcho);
            cleaned = work.path().join("mic-clean.wav");
            echo::cancel_echo(mic, system, &cleaned, &self.cancel)
                .context("cancelling microphone echo")?;
            tracks = self.speech_tracks(&cleaned, Some(system))?;
        }
        let (transcription, gpu_name) = if tracks.is_empty() {
            (speech::Transcription::default(), None)
        } else {
            let speech = self.speech_assets()?;
            let result = self.transcribe(&speech, &tracks, job, work.path())?;
            (result, speech.into_gpu_name())
        };
        let turns = transcription.turns;
        let title = markdown::title(job, playback.is_some());
        self.cancel.check()?;
        fs::create_dir_all(&job.output)?;
        if let Some(path) = &outputs.transcript {
            write_new(path, &markdown::transcript(&title, job, &turns))?;
            self.emit(Event::Transcript {
                path: path.clone(),
                turns: turns.len(),
            });
        }
        let mut notes_incomplete = false;
        if let Some(path) = &outputs.summary {
            let notes = self
                .summarize(gpu_name, work.path(), job, &turns)
                .with_context(|| match &outputs.transcript {
                    Some(p) => format!(
                        "could not generate notes. Transcript saved to {}",
                        p.display()
                    ),
                    None => "could not generate notes".to_string(),
                })?;
            notes_incomplete = !notes.missing.is_empty();
            self.cancel.check()?;
            let transcript = outputs
                .transcript
                .as_deref()
                .map(markdown::transcript_reference);
            write_new(
                path,
                &markdown::summary(&title, job, &turns, &notes, transcript.as_deref()),
            )?;
        }
        outputs.audio_retention_reason =
            retention_reason(job, transcription.speech_on_all_tracks, notes_incomplete);
        self.emit(Event::Complete(outputs.clone()));
        Ok(outputs)
    }
}

fn retention_reason(
    job: &Meeting,
    speech_on_all_tracks: bool,
    notes_incomplete: bool,
) -> Option<&'static str> {
    match (speech_on_all_tracks, notes_incomplete) {
        (false, true) => {
            Some("no speech was recognized on at least one track and notes are incomplete")
        }
        (false, false) => Some("no speech was recognized on at least one track"),
        (true, true) => Some("notes are incomplete because a window was skipped"),
        (true, false) => job
            .echo_cancellation
            .then_some("echo cancellation was requested"),
    }
}

fn check_output(output: &Path, exports: Exports) -> Result<Outputs> {
    let paths = Outputs {
        transcript: exports.transcript.then(|| output.join("transcript.md")),
        summary: exports.summary.then(|| output.join("summary.md")),
        audio_retention_reason: None,
    };
    for file in paths.transcript.iter().chain(&paths.summary) {
        ensure!(
            !file.try_exists()?,
            "{} already exists. Choose a new output directory with -o",
            file.display()
        );
    }
    Ok(paths)
}

fn write_new(path: &Path, text: &str) -> Result<()> {
    let dir = path.parent().context("export path has no directory")?;
    let mut tmp = NamedTempFile::new_in(dir)?;
    tmp.write_all(text.as_bytes())?;
    tmp.as_file().sync_all()?;
    tmp.persist_noclobber(path)
        .with_context(|| format!("writing {}", path.display()))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn silent_recordings_export_offline_without_models_and_keep_audio() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let cache = dir.path().join("cache");
        let recorder = Recorder::new(
            Settings {
                offline: true,
                ..Settings::new(&cache)
            },
            Cancellation::default(),
            |_| {},
        );
        let mut data = wav::wav_header(32000).to_vec();
        data.resize(data.len() + 32000, 0);
        let mut job = Meeting {
            input: dir.path().join("mic.wav"),
            output: dir.path().join("single"),
            language: Language::En,
            summary_language: Language::De,
            ..Meeting::default()
        };
        let system = dir.path().join("system.wav");
        fs::write(&job.input, &data)?;
        fs::write(&system, &data)?;
        let single = recorder.run(&job)?;
        job.output = dir.path().join("pair");
        let pair = recorder.run_tracks(&job, &system)?;
        job.output = dir.path().join("echo");
        job.echo_cancellation = true;
        let echo = recorder.run_tracks(&job, &system)?;
        for output in [single, pair, echo] {
            assert!(output.audio_retention_reason.is_some());
            assert!(
                fs::read_to_string(output.transcript.unwrap())?.contains("No speech detected.")
            );
            assert!(
                fs::read_to_string(output.summary.unwrap())?.contains("Keine Sprache erkannt.")
            );
        }
        assert!(!cache.exists());
        assert_eq!(fs::read(job.input)?, data);
        assert_eq!(fs::read(system)?, data);
        Ok(())
    }

    #[test]
    fn echo_cancellation_requires_a_pair_and_can_stop_before_inference() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let job = Meeting {
            input: dir.path().join("mic.wav"),
            output: dir.path().join("exports"),
            echo_cancellation: true,
            ..Meeting::default()
        };
        let system = dir.path().join("system.wav");
        let mut data = wav::wav_header(3200).to_vec();
        data.resize(data.len() + 3200, 1);
        fs::write(&job.input, &data)?;
        fs::write(&system, &data)?;
        let cancel = Cancellation::default();
        let cache = dir.path().join("cache");
        let mut settings = Settings::new(&cache);
        settings.offline = true;
        let recorder = Recorder::new(settings, cancel.clone(), |event| match event {
            Event::Decoding => (),
            Event::CancellingEcho => cancel.cancel(),
            _ => panic!("unexpected event {event:?}"),
        });
        assert!(
            recorder
                .run(&job)
                .unwrap_err()
                .to_string()
                .contains("separate")
        );
        let error = recorder.run_tracks(&job, &system).unwrap_err();
        assert_eq!(error.root_cause().to_string(), "cancelled");
        assert!(!cache.exists() && !job.output.exists());
        assert_eq!(fs::read(job.input)?, data);
        assert_eq!(fs::read(system)?, data);
        Ok(())
    }

    #[test]
    fn only_requested_exports_reserve_filenames() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("transcript.md"), "existing").unwrap();
        let standalone = Exports {
            transcript: false,
            summary: true,
        };
        let paths = check_output(dir.path(), standalone).unwrap();
        assert_eq!(paths.transcript, None);
        assert_eq!(paths.summary, Some(dir.path().join("summary.md")));
        assert!(check_output(dir.path(), Exports::default()).is_err());
    }

    #[test]
    fn cleanup_preserves_replaced_files() {
        let dir = tempfile::tempdir().unwrap();
        let mic = dir.path().join("mic.wav");
        let system = dir.path().join("system.wav");
        fs::write(&mic, "microphone").unwrap();
        fs::write(&system, "system").unwrap();
        let originals = [mic.metadata().unwrap(), system.metadata().unwrap()];
        let tracks = Tracks {
            mic: mic.clone(),
            system: system.clone(),
            originals,
        };
        fs::rename(&mic, dir.path().join("saved.wav")).unwrap();
        fs::write(&mic, "replacement").unwrap();
        assert!(tracks.discard().is_err());
        assert_eq!(fs::read_to_string(mic).unwrap(), "replacement");
        assert!(!system.exists());
    }

    #[test]
    fn pre_cancelled_jobs_never_touch_the_disk() {
        let temp = tempfile::tempdir().unwrap();
        let cache = temp.path().join("cache");
        let cancel = Cancellation::default();
        let recorder = Recorder::new(Settings::new(&cache), cancel.clone(), |_| {
            panic!("unexpected progress")
        });
        cancel.cancel();
        assert!(recorder.prepare().is_err());
        let output = temp.path().join("meeting");
        assert!(
            recorder
                .capture(
                    &output,
                    &CaptureOptions::default(),
                    &StopRecording::default()
                )
                .is_err()
        );
        assert!(!output.exists());
        assert!(!cache.exists());
    }

    #[test]
    fn concurrent_export_cannot_replace_the_first_file() {
        let temp = tempfile::tempdir().unwrap();
        let p = temp.path().join("transcript.md");
        write_new(&p, "first").unwrap();
        assert!(write_new(&p, "second").is_err());
        assert_eq!(fs::read_to_string(&p).unwrap(), "first");
    }

    #[test]
    fn retention_requires_speech_on_each_track_and_complete_notes_to_discard() {
        let mut job = Meeting::default();
        assert!(retention_reason(&job, false, false).is_some());
        assert!(retention_reason(&job, false, true).is_some());
        assert!(retention_reason(&job, true, false).is_none());
        job.echo_cancellation = true;
        assert!(
            retention_reason(&job, true, false)
                .unwrap()
                .contains("echo cancellation")
        );
        let reason = retention_reason(&job, true, true);
        assert!(reason.unwrap().contains("incomplete"));
        let outputs = Outputs {
            transcript: Some("transcript.md".into()),
            summary: None,
            audio_retention_reason: reason,
        };
        assert_eq!(
            serde_json::to_value(Event::Complete(outputs)).unwrap(),
            serde_json::json!({"event":"complete","transcript":"transcript.md","summary":null})
        );
    }
}
