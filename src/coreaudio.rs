//! macOS capture through a microphone IOProc and a separate process tap.
mod device;
mod io;
mod permissions;
mod timeline;

use self::{io::Stream, timeline::Timeline};
use crate::{
    CaptureOptions, DeviceKind, Event, Recorder, StopRecording, Tracks,
    capture::{Wav, byte_limit, pcm_bytes},
};
use anyhow::{Context, Result, ensure};
pub(crate) use device::devices;
use objc2_core_audio::{AudioConvertHostTimeToNanos, AudioGetCurrentHostTime};
use std::{
    path::Path,
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

const TICK: Duration = Duration::from_millis(10);
const POLL: Duration = Duration::from_millis(250);

fn check(status: i32, action: &str) -> Result<()> {
    ensure!(status == 0, "{action}: OSStatus {status} ({status:#x})");
    Ok(())
}

#[derive(Default)]
struct Silence {
    since: Option<Instant>,
    backoff: Duration,
    warned: bool,
}

#[derive(Debug, PartialEq)]
enum Action {
    Wait,
    Rebuild,
    Warn,
}

impl Silence {
    fn reset(&mut self) {
        self.since = None;
        self.backoff = Duration::ZERO;
    }

    fn poll(&mut self, now: Instant, playing: bool, sound: bool) -> Action {
        const GRACE: Duration = Duration::from_secs(15);
        if sound || !playing {
            self.reset();
            return Action::Wait;
        }
        let elapsed = now.duration_since(*self.since.get_or_insert(now));
        if elapsed < GRACE {
            return Action::Wait;
        }
        if !self.backoff.is_zero() && !self.warned {
            self.warned = true;
            return Action::Warn;
        }
        if elapsed < self.backoff {
            return Action::Wait;
        }
        self.since = Some(now);
        self.backoff = (2 * self.backoff).clamp(Duration::from_secs(30), Duration::from_secs(300));
        Action::Rebuild
    }
}

struct Replacement {
    route: Option<String>,
    ready: mpsc::Receiver<Result<Stream>>,
}

struct Recording<'a> {
    epoch: u64,
    mic: Stream,
    system: Stream,
    tracks: [Timeline; 2],
    pinned: Option<&'a str>,
    route: Option<String>,
    replacement: Option<Replacement>,
    retry: Option<(Instant, Duration)>,
    silence: Silence,
    sound: bool,
}

impl Recording<'_> {
    fn replace_tap(&mut self) -> Result<()> {
        let Some(pending) = self.replacement.take() else {
            return Ok(());
        };
        match pending.ready.try_recv() {
            Err(mpsc::TryRecvError::Empty) => self.replacement = Some(pending),
            result => {
                self.system = result.context("starting replacement tap")??;
                self.route = pending.route;
                self.retry = None;
                self.sound = false;
            }
        }
        Ok(())
    }

    fn poll(&mut self, now: Instant) -> Result<Action> {
        self.mic.poll()?;
        if self.replacement.is_some() {
            return Ok(Action::Wait);
        }
        let route = if self.pinned.is_none() {
            device::default_output().ok()
        } else {
            None
        };
        let broken = route != self.route || self.system.poll().is_err();
        let sound = std::mem::take(&mut self.sound);
        if self.retry.is_some_and(|(at, _)| now < at) {
            return Ok(Action::Wait);
        }
        let playing = !broken && device::playing();
        let action = if broken {
            self.silence.reset();
            Action::Rebuild
        } else if self.retry.is_some() && playing && !sound {
            Action::Rebuild
        } else {
            self.retry = None;
            self.silence.poll(now, playing, sound)
        };
        if action == Action::Rebuild {
            self.replacement = Some(Replacement {
                route,
                ready: Stream::tap(self.pinned),
            });
        }
        Ok(action)
    }

    fn elapsed(&self) -> Duration {
        let nanos = unsafe { AudioConvertHostTimeToNanos(AudioGetCurrentHostTime() - self.epoch) };
        Duration::from_nanos(nanos)
    }

    fn finish(mut self, limit: u64, warn: impl Fn(String)) -> Result<([Wav; 2], u64)> {
        let end = pcm_bytes(self.elapsed());
        let [mic, system] = &mut self.tracks;
        let drain_mic = self.mic.drain(self.epoch, mic);
        let drain_system = self.system.drain(self.epoch, system);
        let [flush_mic, flush_system] = self.tracks.each_mut().map(Timeline::flush);
        let [mut mic, mut system] = self.tracks.map(|t| t.wav);
        let bytes = end.max(mic.bytes).max(system.bytes).min(limit);
        let save = if mic.bytes > 0 || system.bytes > 0 {
            mic.finish(bytes).and(system.finish(bytes))
        } else {
            Ok(())
        };

        // HAL can hang during a route change. Save both files before stopping IO.
        for closed in [self.mic.close(), self.system.close()] {
            match closed.recv_timeout(Duration::from_secs(1)) {
                Ok(Ok(())) => (),
                Ok(Err(error)) => warn(format!("{error:#}")),
                Err(_) => warn("Core Audio has not confirmed that capture stopped.".into()),
            }
        }
        save?;
        drain_mic.and(drain_system)?;
        flush_mic.and(flush_system)?;
        Ok(([mic, system], bytes))
    }
}

impl<F: Fn(Event)> Recorder<F> {
    pub(crate) fn capture_coreaudio(
        &self,
        output: &Path,
        options: &CaptureOptions,
        stop: &StopRecording,
    ) -> Result<Tracks> {
        let limit = byte_limit(options.duration)?;
        let devices = devices()?;
        let mic = device::select(&devices, options.mic.as_deref(), DeviceKind::Mic)?;
        let sink = device::select(&devices, options.sink.as_deref(), DeviceKind::Sink)?;
        objc2::rc::autoreleasepool(|_| permissions::authorize(&self.cancel, stop))?;
        let tracks = Wav::pair(output)?.map(Timeline::new);
        let pinned = options.sink.as_ref().map(|_| sink.name.as_str());
        // Start the microphone first. A tap waiting for its first sound blocks
        // every later device start in this process.
        let input = self.started(Stream::microphone(mic.serial as u32), stop)?;
        let epoch = unsafe { AudioGetCurrentHostTime() };
        let system = self.started(Stream::tap(pinned), stop)?;
        let mut recording = Recording {
            epoch,
            mic: input,
            system,
            tracks,
            pinned,
            route: pinned.is_none().then(|| sink.name.clone()),
            replacement: None,
            retry: None,
            silence: Silence::default(),
            sound: false,
        };
        let event = Event::Recording {
            mic: mic.description.clone(),
            sink: if pinned.is_some() {
                sink.description.clone()
            } else {
                "all outputs".into()
            },
        };
        let result = self.record(&mut recording, options.duration, stop, event);
        stop.stop();
        let ([mic, system], bytes) = recording.finish(limit, |message| self.warn(message))?;
        self.cancel.check()?;
        result?;
        ensure!(mic.bytes > 0, "no microphone samples after conversion");
        self.recorded(output, &mic, &system, bytes)
    }

    fn started(
        &self,
        stream: mpsc::Receiver<Result<Stream>>,
        stop: &StopRecording,
    ) -> Result<Stream> {
        loop {
            self.cancel.check()?;
            ensure!(!stop.is_stopped(), "stopped before recording started");
            match stream.recv_timeout(TICK) {
                Err(mpsc::RecvTimeoutError::Timeout) => continue,
                result => return result.context("starting capture")?,
            }
        }
    }

    fn record(
        &self,
        recording: &mut Recording,
        duration: Option<Duration>,
        stop: &StopRecording,
        ready: Event,
    ) -> Result<()> {
        let mut ready = Some(ready);
        let mut last_mic = Instant::now();
        let mut last_poll = last_mic;
        loop {
            self.cancel.check()?;
            let [input, playback] = &mut recording.tracks;
            let (received, _) = recording.mic.drain(recording.epoch, input)?;
            recording.sound |= recording.system.drain(recording.epoch, playback)?.1;
            if received {
                last_mic = Instant::now();
                if let Some(event) = ready.take() {
                    self.emit(event);
                }
            }
            ensure!(
                last_mic.elapsed() < Duration::from_secs(5),
                "no data from microphone for 5 seconds"
            );
            if stop.is_stopped() || duration.is_some_and(|d| recording.elapsed() >= d) {
                ensure!(
                    ready.is_none(),
                    "stopped before the microphone delivered audio"
                );
                return Ok(());
            }
            if let Err(error) = recording.replace_tap() {
                let previous = recording.retry.map_or(Duration::ZERO, |(_, delay)| delay);
                // A headset that is still connecting can fail for a moment.
                let delay = (2 * previous).clamp(Duration::from_secs(1), Duration::from_secs(60));
                recording.retry = Some((Instant::now() + delay, delay));
                if previous.is_zero() {
                    self.warn(format!("Could not restart system audio: {error:#}"));
                }
            }
            if last_poll.elapsed() >= POLL {
                last_poll = Instant::now();
                if recording.poll(last_poll)? == Action::Warn {
                    self.warn("No system audio is arriving although an app is playing. This is normal if that app is silent.");
                }
            }
            thread::sleep(TICK);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn silent_playback_retries_back_off_and_warn_only_once() {
        let mut silence = Silence::default();
        let start = Instant::now();
        let mut actions = Vec::new();
        for sec in 0..=1100 {
            let playing = sec >= 20;
            let sound = sec == 1060;
            let action = silence.poll(start + Duration::from_secs(sec), playing, sound);
            if action != Action::Wait {
                actions.push((sec, action));
            }
        }
        use Action::{Rebuild, Warn};
        assert_eq!(
            actions,
            [
                (35, Rebuild),
                (50, Warn),
                (65, Rebuild),
                (125, Rebuild),
                (245, Rebuild),
                (485, Rebuild),
                (785, Rebuild),
                (1076, Rebuild),
            ]
        );
    }
}
