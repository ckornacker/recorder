//! Linux capture through the PipeWire command-line tools.
use crate::capture::{Wav, byte_limit, pcm_bytes};
use crate::{AudioDevice, CaptureOptions, DeviceKind, Event, Recorder, StopRecording, Tracks};
use anyhow::{Context, Result, ensure};
use nix::{
    fcntl::{FcntlArg, OFlag, fcntl},
    sys::signal::{Signal, kill},
    unistd::Pid,
};
use serde_json::Value;
use std::{
    io::{ErrorKind, Read},
    os::unix::process::{CommandExt, ExitStatusExt},
    path::Path,
    process::{Child, Command, Stdio},
    thread,
    time::{Duration, Instant},
};

const TICK: Duration = Duration::from_millis(10);
const TIMEOUT: Duration = Duration::from_secs(5);
const MAX_SKEW: Duration = Duration::from_millis(500);

pub(crate) fn audio_device(node: &Value) -> Option<AudioDevice> {
    if node["type"] != "PipeWire:Interface:Node" {
        return None;
    }
    let props = &node["info"]["props"];
    let name = props["node.name"].as_str()?;
    let serial = props["object.serial"].as_u64()?;
    if serial == 0 {
        return None;
    }
    let mut class = props["media.class"].as_str()?.split('/');
    let kind = match (class.next()?, class.next()?) {
        ("Audio", "Source") => DeviceKind::Mic,
        ("Audio", "Sink") => DeviceKind::Sink,
        _ => return None,
    };
    Some(AudioDevice {
        name: name.into(),
        description: props["node.description"]
            .as_str()
            .or_else(|| props["node.nick"].as_str())
            .unwrap_or(name)
            .into(),
        serial,
        kind,
    })
}

/// Resolve a node name, serial or the session default to exactly one device.
/// Matching on kind rejects a sink monitor configured as the default source,
/// which would record playback twice.
fn device(graph: &[Value], target: Option<&str>, kind: DeviceKind) -> Result<AudioDevice> {
    let (key, class, option) = match kind {
        DeviceKind::Mic => ("default.audio.source", "Audio/Source", "--mic"),
        DeviceKind::Sink => ("default.audio.sink", "Audio/Sink", "--sink"),
    };
    let default = || {
        graph
            .iter()
            .filter(|o| o["props"]["metadata.name"] == "default")
            .filter_map(|o| o["metadata"].as_array())
            .flatten()
            .find(|m| m["subject"] == 0 && m["key"] == key)
            .and_then(|m| m["value"]["name"].as_str())
    };
    let wanted = target.or_else(default).with_context(|| {
        format!("no {key} in PipeWire. Specify {option} by node name or serial")
    })?;
    let serial = target.and_then(|t| t.parse::<u64>().ok());
    let mut matches = graph
        .iter()
        .filter_map(audio_device)
        .filter(|d| d.kind == kind)
        .filter(|d| d.name == wanted || serial == Some(d.serial));
    let selected = matches.next().with_context(|| {
        format!("no PipeWire {class} named {wanted:?}. Check {option} with wpctl status -n")
    })?;
    ensure!(
        matches.next().is_none(),
        "ambiguous {option} {wanted:?}. Specify an object serial"
    );
    Ok(selected)
}

/// A running `pw-record` and the WAV file it fills.
struct Stream {
    label: &'static str,
    child: Child,
    wav: Wav,
    last_data: Instant,
}

impl Drop for Stream {
    fn drop(&mut self) {
        // Also runs if opening the second stream fails.
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Stream {
    fn start(wav: Wav, device: &AudioDevice) -> Result<Self> {
        let (label, monitor) = match device.kind {
            DeviceKind::Mic => ("microphone", false),
            DeviceKind::Sink => ("system", true),
        };
        let props = format!(
            "{{ stream.capture.sink = {monitor} node.dont-fallback = true node.dont-reconnect = true node.dont-move = true }}"
        );
        let child = Command::new("pw-record")
            .args([
                "--target",
                &device.serial.to_string(),
                "--properties",
                &props,
                "--rate",
                "16000",
                "--channels",
                "1",
                "--format",
                "s16",
                "--latency",
                "50ms",
                "--raw",
                "-",
            ])
            // Keep Ctrl+C away from the children. We stop both together.
            .process_group(0)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .spawn()
            .context("starting pw-record. Install the PipeWire command-line tools")?;
        // Construct the stream first so that its Drop stops the child on error.
        let stream = Self {
            label,
            child,
            wav,
            last_data: Instant::now(),
        };
        let stdout = stream.child.stdout.as_ref().context("missing stdout")?;
        fcntl(stdout, FcntlArg::F_SETFL(OFlag::O_NONBLOCK))?;
        Ok(stream)
    }

    /// Save any available audio without blocking. Returns `false` at the end
    /// of the stream.
    fn read(&mut self, epoch: Instant) -> Result<bool> {
        let mut buf = [0; 16384];
        let stdout = self.child.stdout.as_mut().context("missing stdout")?;
        let n = match stdout.read(&mut buf) {
            Ok(0) => return Ok(false),
            Ok(n) => n,
            Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::Interrupted) => {
                return Ok(true);
            }
            Err(e) => return Err(e.into()),
        };
        self.last_data = Instant::now();
        if self.wav.bytes == 0 {
            // Pad the start so that both tracks begin at the shared epoch.
            // The first buffer started recording before it arrived.
            let delay = pcm_bytes(epoch.elapsed()).saturating_sub(n as u64) & !1;
            self.wav.pad_to(delay)?;
        }
        self.wav.append(&buf[..n])?;
        Ok(true)
    }

    fn interrupt(&mut self) -> Result<()> {
        ensure!(
            self.child.try_wait()?.is_none(),
            "PipeWire {} exited before stop",
            self.label
        );
        kill(Pid::from_raw(self.child.id() as i32), Signal::SIGINT)?;
        Ok(())
    }

    fn drain(&mut self, epoch: Instant) -> Result<()> {
        let deadline = Instant::now() + Duration::from_secs(2);
        loop {
            let open = self.read(epoch)?;
            if !open && let Some(status) = self.child.try_wait()? {
                // pw-record 1.6 exits with 1 even after a clean SIGINT.
                ensure!(
                    status.success()
                        || status.code() == Some(1)
                        || status.signal() == Some(Signal::SIGINT as i32),
                    "pw-record exited with {status}"
                );
                return Ok(());
            }
            ensure!(Instant::now() < deadline, "pw-record did not stop");
            thread::sleep(TICK);
        }
    }
}

impl<F: Fn(Event)> Recorder<F> {
    pub(crate) fn pipewire_graph(&self) -> Result<Vec<Value>> {
        let dump = self
            .execute(Command::new("pw-dump").process_group(0))
            .context("reading PipeWire devices. Install pw-dump and pw-record and check the PipeWire session")?;
        serde_json::from_slice(&dump).context("reading pw-dump JSON")
    }

    pub(crate) fn capture_pipewire(
        &self,
        output: &Path,
        options: &CaptureOptions,
        stop: &StopRecording,
    ) -> Result<Tracks> {
        let limit = byte_limit(options.duration)?;
        let graph = self.pipewire_graph()?;
        let mic = device(&graph, options.mic.as_deref(), DeviceKind::Mic)?;
        let sink = device(&graph, options.sink.as_deref(), DeviceKind::Sink)?;
        self.cancel.check()?;
        ensure!(!stop.is_stopped(), "stopped before recording started");
        let [mic_wav, system_wav] = Wav::pair(output)?;
        let epoch = Instant::now();
        let mut streams = [
            Stream::start(mic_wav, &mic)?,
            Stream::start(system_wav, &sink)?,
        ];
        let recording = self.record(&mut streams, epoch, options.duration, stop, || {
            self.emit(Event::Recording {
                mic: mic.name.clone(),
                sink: sink.name.clone(),
            });
        });
        // From here on, another stop request cancels the job.
        stop.stop();
        // Save both files before reporting any error, including cancellation
        // or a lost device. Signal both streams before waiting for either.
        let [stop_mic, stop_system] = streams.each_mut().map(Stream::interrupt);
        let [drain_mic, drain_system] = streams.each_mut().map(|s| {
            s.drain(epoch)
                .with_context(|| format!("stopping {}", s.label))
        });
        let [mic, system] = &streams;
        let bytes = mic.wav.bytes.max(system.wav.bytes).min(limit) & !1;
        let aligned = mic.wav.bytes.abs_diff(system.wav.bytes) <= pcm_bytes(MAX_SKEW);
        let [save_mic, save_system] = streams.each_mut().map(|s| {
            if s.wav.bytes == 0 {
                return Ok(());
            }
            let length = if aligned { bytes } else { s.wav.bytes & !1 };
            s.wav.finish(length)
        });
        save_mic.and(save_system)?;
        recording
            .and(stop_mic)
            .and(stop_system)
            .and(drain_mic)
            .and(drain_system)?;
        ensure!(
            streams.iter().all(|s| s.wav.bytes > 0),
            "stopped before both PipeWire streams delivered audio"
        );
        ensure!(
            aligned,
            "PipeWire tracks diverged by more than 500 ms. Check the devices"
        );
        let [mic, system] = &streams;
        self.recorded(output, &mic.wav, &system.wav, bytes)
    }

    /// Fill both files until a stop request, the time limit or an error.
    /// Calls `ready` once both streams deliver audio.
    fn record(
        &self,
        streams: &mut [Stream; 2],
        epoch: Instant,
        duration: Option<Duration>,
        stop: &StopRecording,
        ready: impl Fn(),
    ) -> Result<()> {
        let mut started = false;
        loop {
            self.cancel.check()?;
            for s in streams.iter_mut() {
                ensure!(
                    s.read(epoch)?,
                    "PipeWire {} stream ended unexpectedly",
                    s.label
                );
                ensure!(
                    s.last_data.elapsed() < TIMEOUT,
                    "no data from PipeWire {} for {} seconds. Check device routing and permissions",
                    s.label,
                    TIMEOUT.as_secs()
                );
            }
            if !started && streams.iter().all(|s| s.wav.bytes > 0) {
                started = true;
                ready();
            }
            if stop.is_stopped() || duration.is_some_and(|d| epoch.elapsed() >= d) {
                return Ok(());
            }
            thread::sleep(TICK);
        }
    }
}
