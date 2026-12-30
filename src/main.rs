#[cfg(target_os = "macos")]
mod identity;

use anyhow::{Context, Result};
use clap::{ArgGroup, CommandFactory, Parser, error::ErrorKind};
use recorder::{
    AsrModel, Cancellation, CaptureOptions, Event, Exports, Language, Meeting, Outputs, Profile,
    Recorder, Settings, StopRecording, SummaryModel, ToolError, Tracks, capabilities,
};
use std::{
    io::{self, Write},
    num::{NonZeroU64, NonZeroUsize},
    path::{Path, PathBuf},
    process::ExitCode,
    thread,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

/// Turn a recording or local audio file into transcript.md and summary.md.
#[derive(Parser)]
#[command(
    version,
    group(ArgGroup::new("paired").args(["record", "system_audio"])),
    group(ArgGroup::new("capture_options").args(["mic", "sink", "duration", "keep_audio", "stop_on_eof"])
        .multiple(true).requires("record").conflicts_with_all(["audio", "prepare"])),
    after_help = "On first use the selected models and native runtimes are downloaded and verified.\nNo meeting data is uploaded. Use --prepare before going offline."
)]
struct Args {
    /// Audio file (WAV, or any format supported by installed FFmpeg)
    #[arg(required_unless_present_any = ["prepare", "record", "list_devices", "capabilities"], conflicts_with_all = ["prepare", "record"])]
    audio: Option<PathBuf>,
    /// Show supported profiles, models and live capture backend without preparing assets
    #[arg(long, conflicts_with_all = ["prepare", "audio", "record", "system_audio", "capture_options", "list_devices"])]
    capabilities: bool,
    /// Record the microphone and playback. Ctrl+C stops and processes
    #[arg(long, conflicts_with = "prepare")]
    record: bool,
    /// List microphones and outputs without starting capture
    #[arg(long, conflicts_with_all = ["prepare", "audio", "record", "system_audio", "capture_options"])]
    list_devices: bool,
    /// Microphone name or serial from --list-devices [default: system input]
    #[arg(long)]
    mic: Option<String>,
    /// Output name or serial [default: default sink on Linux, all outputs on macOS]
    #[arg(long)]
    sink: Option<String>,
    /// Automatically stop recording after this many seconds
    #[arg(long, value_name = "SECONDS")]
    duration: Option<NonZeroU64>,
    /// Stop recording when a controlling frontend closes stdin
    #[arg(long)]
    stop_on_eof: bool,
    /// Retain mic.wav and system.wav after a successful export
    #[arg(long)]
    keep_audio: bool,
    /// Process a saved pair. AUDIO is the microphone and this file is the aligned playback
    #[arg(
        long,
        requires = "audio",
        conflicts_with = "prepare",
        value_name = "FILE"
    )]
    system_audio: Option<PathBuf>,
    /// Tell apart people who share the microphone
    #[arg(long, requires = "paired", conflicts_with_all = ["prepare", "mic_name"])]
    shared_mic: bool,
    /// Reduce playback echo on the microphone before transcription. Keeps both original tracks
    #[arg(long, requires = "paired", conflicts_with = "prepare")]
    echo_cancellation: bool,
    /// Name of the microphone speaker for paired audio [default: a label in the output language]
    #[arg(long, value_parser = mic_name, requires = "paired", conflicts_with = "prepare")]
    mic_name: Option<String>,
    /// Download or verify this profile without processing audio
    #[arg(long)]
    prepare: bool,
    /// Output directory [default: <audio>.recording or meeting-<timestamp>.recording]
    #[arg(short = 'o', long, conflicts_with = "prepare")]
    output_dir: Option<PathBuf>,
    /// Lightweight ~3.34 GB / recommended ~13.06 GB / high-accuracy ~39.60 GB
    #[arg(short, long, value_enum, default_value_t)]
    profile: Profile,
    /// Override the profile's transcription model
    #[arg(long, value_enum)]
    asr_model: Option<AsrModel>,
    /// Use one model for all notes steps, disabling separate correction review
    #[arg(long, value_enum)]
    summary_model: Option<SummaryModel>,
    /// Skip transcript.md. Summary generation still uses speech recognition
    #[arg(long)]
    no_transcript: bool,
    /// Skip summary.md and the notes model. Disable both exports to record only WAVs
    #[arg(long)]
    no_summary: bool,
    /// Input language. In auto mode Whisper detects one language per file
    #[arg(long, value_enum, default_value_t)]
    language: Language,
    /// Notes language. In auto mode it follows --language, or the model chooses
    #[arg(long, value_enum, default_value_t)]
    summary_language: Language,
    /// Give a speaker a display name. Use 1 to 8, or 1 to 16 with --shared-mic (repeatable)
    #[arg(long, value_parser = speaker, value_name="NUMBER=NAME")]
    speaker: Vec<(u8, String)>,
    /// Use only cached assets. Fail if a required file is missing or invalid
    #[arg(long)]
    offline: bool,
    /// Model and runtime cache [default: OS cache directory/recorder]
    #[arg(long)]
    cache_dir: Option<PathBuf>,
    /// CPU threads for each local inference engine
    #[arg(long)]
    threads: Option<NonZeroUsize>,
    /// Skip Vulkan and use the CPU runtimes on Linux
    #[cfg(target_os = "linux")]
    #[arg(long)]
    cpu_only: bool,
    /// Emit newline-delimited JSON progress and results on stdout
    #[arg(long)]
    json: bool,
}

impl Args {
    fn settings(&self) -> Result<Settings> {
        let cache = self
            .cache_dir
            .clone()
            .or_else(|| dirs::cache_dir().map(|p| p.join("recorder")))
            .context("set --cache-dir to a writable directory")?;
        Ok(Settings {
            profile: self.profile,
            asr_model: self.asr_model,
            summary_model: self.summary_model,
            exports: Exports {
                transcript: !self.no_transcript,
                summary: !self.no_summary,
            },
            offline: self.offline,
            #[cfg(target_os = "linux")]
            cpu_only: self.cpu_only,
            threads: self.threads,
            ..Settings::new(cache)
        })
    }

    fn output_dir(&self) -> Result<PathBuf> {
        if let Some(path) = &self.output_dir {
            return Ok(path.clone());
        }
        if let Some(audio) = &self.audio {
            let mut path = audio.as_os_str().to_owned();
            path.push(".recording");
            return Ok(path.into());
        }
        let timestamp = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs();
        Ok(format!("meeting-{timestamp}.recording").into())
    }
}

fn mic_name(s: &str) -> Result<String, String> {
    let name = s.trim();
    if name.is_empty() || name.contains(char::is_control) {
        return Err("expected a nonempty display name".into());
    }
    Ok(name.into())
}

fn speaker(s: &str) -> Result<(u8, String), String> {
    s.split_once('=')
        .and_then(|(n, name)| Some((n.parse().ok()?, name.trim().to_owned())))
        .filter(|(n, name)| {
            (1..=16).contains(n) && !name.is_empty() && !name.contains(char::is_control)
        })
        .ok_or_else(|| {
            "expected NUMBER=NAME with a number from 1 to 8, or 1 to 16 with --shared-mic".into()
        })
}

fn display(event: Event, json: bool) {
    if json {
        // Keep working if the reader has gone, as when GNOME Shell locks.
        let mut out = io::stdout().lock();
        let _ = serde_json::to_writer(&mut out, &event);
        let _ = writeln!(out);
        let _ = out.flush();
        return;
    }
    match event {
        Event::Capabilities(capabilities) => {
            println!(
                "{}",
                serde_json::to_string_pretty(&capabilities).expect("serializable capabilities")
            );
        }
        Event::Preparing { profile } => eprintln!("Preparing {} profile", profile.title()),
        Event::Verifying { file } => eprintln!("Checking {file}"),
        Event::Vulkan { device } => eprintln!("Selected {device} for Vulkan"),
        Event::Download { file, bytes, total } => {
            eprintln!("Downloading {file}  {:>3}%", bytes * 100 / total)
        }
        Event::Ready => eprintln!("Ready for offline use"),
        Event::Decoding => eprintln!("Reading audio"),
        Event::CancellingEcho => eprintln!("Cancelling microphone echo"),
        Event::Devices { devices } => {
            for device in devices {
                println!(
                    "{}\t{}\t{}\t{}",
                    device.kind, device.serial, device.name, device.description
                );
            }
        }
        Event::Recording { mic, sink } => {
            let playback = if cfg!(target_os = "macos") {
                "playback from"
            } else {
                "all playback on"
            };
            eprintln!(
                "Recording microphone {mic} and {playback} {sink}. Press Ctrl+C to stop and process."
            );
        }
        Event::Recorded {
            mic,
            system,
            duration_ms,
        } => eprintln!(
            "Stopped after {:.1}s. Recorded {} and {}.",
            duration_ms as f64 / 1000.,
            mic.display(),
            system.display()
        ),
        Event::Transcribing { track: Some(track) } => eprintln!("Transcribing {track}"),
        Event::Transcribing { track: None } => eprintln!("Transcribing speech"),
        Event::Diarizing => eprintln!("Identifying speaker turns"),
        Event::Transcript { path, turns } => eprintln!("Saved {turns} turns to {}", path.display()),
        Event::Summarizing { part, total } => eprintln!("Writing notes ({part}/{total})"),
        Event::Complete(outputs) => {
            for path in outputs.transcript.iter().chain(&outputs.summary) {
                println!("{}", path.display());
            }
        }
        Event::Warning { message } => eprintln!("Warning: {message}"),
        Event::Error { message } => eprintln!("Error: {message}"),
        Event::Cancelled => eprintln!("Cancelled"),
    }
}

fn capture<F: Fn(Event)>(
    recorder: &Recorder<F>,
    args: &Args,
    output: &Path,
    stop: &StopRecording,
) -> Result<Tracks> {
    if args.stop_on_eof {
        // The pipe also closes if the frontend crashes.
        let stop = stop.clone();
        thread::spawn(move || {
            let _ = io::copy(&mut io::stdin().lock(), &mut io::sink());
            stop.stop();
        });
    }
    let options = CaptureOptions {
        mic: args.mic.clone(),
        sink: args.sink.clone(),
        duration: args.duration.map(|s| Duration::from_secs(s.get())),
    };
    recorder
        .capture(output, &options, stop)
        .with_context(|| format!("recording in {}", output.display()))
}

/// Delete captured audio after a complete export, or explain why it is kept.
fn clean_up(tracks: Tracks, outputs: &Outputs) -> Option<String> {
    if let Some(reason) = outputs.audio_retention_reason {
        return Some(format!(
            "Kept audio in {} and {} because {reason}",
            tracks.mic.display(),
            tracks.system.display()
        ));
    }
    let error = tracks.discard().err()?;
    Some(format!("Audio cleanup failed: {error:#}"))
}

fn run(args: Args, cancel: Cancellation) -> Result<()> {
    #[cfg(target_os = "macos")]
    if args.record {
        identity::reexec()?;
    }
    if args.capabilities {
        display(Event::Capabilities(capabilities()), args.json);
        return Ok(());
    }
    let settings = args.settings()?;
    let stop = StopRecording::default();
    ctrlc::set_handler({
        let (cancel, stop) = (cancel.clone(), stop.clone());
        move || {
            // The first signal ends a recording. Any other cancels the job.
            if !args.record || !stop.stop() {
                cancel.cancel();
            }
        }
    })?;
    let recorder = Recorder::new(settings, cancel, |event| {
        // Completion is reported below, after any audio cleanup.
        if !matches!(event, Event::Complete(_)) {
            display(event, args.json);
        }
    });
    if args.list_devices {
        let devices = recorder.devices()?;
        display(Event::Devices { devices }, args.json);
        return Ok(());
    }
    if args.prepare {
        return recorder.prepare();
    }

    let output = args.output_dir()?;
    let captured = if args.record {
        Some(capture(&recorder, &args, &output, &stop)?)
    } else {
        None
    };
    if args.no_transcript && args.no_summary {
        let tracks = captured.context("audio-only mode requires --record")?;
        if !args.json {
            println!("{}\n{}", tracks.mic.display(), tracks.system.display());
        }
        display(Event::Complete(Outputs::default()), args.json);
        return Ok(());
    }

    let (input, system) = match &captured {
        Some(tracks) => (tracks.mic.clone(), Some(&tracks.system)),
        None => (
            args.audio.context("expected an audio file")?,
            args.system_audio.as_ref(),
        ),
    };
    let mic_name = args.mic_name.map(|name| (0, name));
    let job = Meeting {
        input,
        output,
        language: args.language,
        summary_language: args.summary_language,
        shared_mic: args.shared_mic,
        echo_cancellation: args.echo_cancellation,
        names: args.speaker.into_iter().chain(mic_name).collect(),
    };
    let outputs = match system {
        Some(system) => recorder.run_tracks(&job, system).with_context(|| {
            format!(
                "processing tracks saved in {} and {}",
                job.input.display(),
                system.display()
            )
        })?,
        None => recorder.run(&job)?,
    };
    if let Some(tracks) = captured
        && !args.keep_audio
        && let Some(message) = clean_up(tracks, &outputs)
    {
        display(Event::Warning { message }, args.json);
    }
    display(Event::Complete(outputs), args.json);
    Ok(())
}

fn main() -> ExitCode {
    let args = Args::parse();
    if !args.shared_mic && args.speaker.iter().any(|(n, _)| *n > 8) {
        Args::command()
            .error(
                ErrorKind::ArgumentConflict,
                "speaker numbers 9 to 16 require --shared-mic",
            )
            .exit();
    }
    if args.no_transcript && args.no_summary && !args.record {
        Args::command()
            .error(
                ErrorKind::ArgumentConflict,
                "disabling both exports requires --record (audio only)",
            )
            .exit();
    }
    let json = args.json;
    let cancel = Cancellation::default();
    match run(args, cancel.clone()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(_) if cancel.is_cancelled() => {
            display(Event::Cancelled, json);
            ExitCode::from(130)
        }
        Err(e) => {
            display(
                Event::Error {
                    message: format!("{e:#}"),
                },
                json,
            );
            // Only the terminal gets the output of a failed tool.
            if !json && let Some(error) = e.downcast_ref::<ToolError>() {
                eprintln!("{}", error.stderr);
            }
            ExitCode::FAILURE
        }
    }
}
