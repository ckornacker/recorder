use super::check;
use crate::{
    capture::Wav,
    wav::{BYTES_PER_SECOND, MAX_BYTES, RATE},
};
use anyhow::{Result, ensure};
use objc2_audio_toolbox::*;
use objc2_core_audio_types::*;
use std::{
    ffi::c_void,
    ptr::{NonNull, null_mut},
};

pub(super) struct Timeline {
    pub wav: Wav,
    converter: Option<Converter>,
    drift: f64,
}

impl Timeline {
    pub fn new(wav: Wav) -> Self {
        Self {
            wav,
            converter: None,
            drift: 0.0,
        }
    }

    fn correction(&mut self, delta: i64, rate: f64) -> i64 {
        let error = delta as f64 / rate;
        if self.converter.is_none() || error.abs() >= 0.020 {
            self.drift = 0.0;
            return delta;
        }

        // Average out packet jitter and account for our own correction immediately.
        self.drift += (error - self.drift) / 100.0;
        if self.drift.abs() <= 0.00025 {
            return 0;
        }
        let sample = self.drift.signum();
        self.drift -= sample / rate;
        sample as i64
    }

    /// The converter buffers input, so measure drift in source frames, never
    /// from the number of resampled frames already written to disk.
    pub fn packet(&mut self, seconds: f64, rate: f64, samples: &[f32]) -> Result<()> {
        let start = (seconds * rate).round() as i64;
        if self.converter.as_ref().is_some_and(|c| c.rate != rate) {
            self.flush()?;
        }
        let next = self.converter.as_ref().map_or_else(
            || (self.wav.bytes as f64 * rate / BYTES_PER_SECOND as f64).round() as i64,
            |c| c.next,
        );
        let correction = self.correction(start - next, rate);

        let skip = (-correction).max(0) as usize;
        if skip >= samples.len() {
            return Ok(());
        }
        if correction > 1 {
            // Idle taps can go hours without a callback. Leave a sparse hole.
            self.flush()?;
            let bytes = (seconds * f64::from(RATE)).round() as u64 * 2;
            ensure!(bytes <= MAX_BYTES, "recording reached the WAV size limit");
            if bytes > self.wav.bytes {
                self.wav.pad_to(bytes)?;
            }
        }
        let converter = match &mut self.converter {
            Some(converter) => converter,
            None => self.converter.insert(Converter::new(rate)?),
        };
        if correction == 1 {
            converter.convert(&mut self.wav, &samples[..1])?;
        }
        converter.convert(&mut self.wav, &samples[skip..])?;
        converter.next = next + correction + samples.len() as i64;
        Ok(())
    }

    pub fn flush(&mut self) -> Result<()> {
        self.drift = 0.0;
        if let Some(mut converter) = self.converter.take() {
            converter.convert(&mut self.wav, &[])?;
        }
        Ok(())
    }
}

fn mono(rate: f64) -> AudioStreamBasicDescription {
    AudioStreamBasicDescription {
        mSampleRate: rate,
        mFormatID: kAudioFormatLinearPCM,
        mFormatFlags: kAudioFormatFlagsNativeFloatPacked,
        mBytesPerPacket: 4,
        mFramesPerPacket: 1,
        mBytesPerFrame: 4,
        mChannelsPerFrame: 1,
        mBitsPerChannel: 32,
        mReserved: 0,
    }
}

struct Converter {
    raw: AudioConverterRef,
    rate: f64,
    next: i64,
    pcm: Vec<u8>,
}

struct Input<'a> {
    samples: &'a [f32],
    eof: bool,
}

// Zero packets with success means EOF. A nonzero status returns the available
// output without flushing the filter between packets.
const NEED_INPUT: i32 = i32::from_be_bytes(*b"wait");

unsafe extern "C-unwind" fn supply(
    _: AudioConverterRef,
    mut count: NonNull<u32>,
    mut data: NonNull<AudioBufferList>,
    _: *mut *mut AudioStreamPacketDescription,
    context: *mut c_void,
) -> i32 {
    let input = unsafe { &mut *context.cast::<Input>() };
    let count = unsafe { count.as_mut() };
    let n = input.samples.len().min(*count as usize);
    *count = n as u32;
    if n == 0 && !input.eof {
        return NEED_INPUT;
    }
    unsafe { data.as_mut() }.mBuffers[0] = AudioBuffer {
        mNumberChannels: 1,
        mDataByteSize: n as u32 * 4,
        mData: input.samples.as_ptr().cast_mut().cast(),
    };
    input.samples = &input.samples[n..];
    0
}

impl Converter {
    fn new(rate: f64) -> Result<Self> {
        let mut raw: AudioConverterRef = null_mut();
        let status = unsafe {
            AudioConverterNew(
                (&mono(rate)).into(),
                (&mono(RATE.into())).into(),
                (&mut raw).into(),
            )
        };
        check(status, "creating audio converter")?;
        Ok(Self {
            raw,
            rate,
            next: 0,
            pcm: Vec::new(),
        })
    }

    fn convert(&mut self, wav: &mut Wav, samples: &[f32]) -> Result<()> {
        let mut input = Input {
            samples,
            eof: samples.is_empty(),
        };
        self.pcm.clear();
        let mut output = [0f32; 2048];
        loop {
            let mut count = output.len() as u32;
            let mut list = AudioBufferList {
                mNumberBuffers: 1,
                mBuffers: [AudioBuffer {
                    mNumberChannels: 1,
                    mDataByteSize: count * 4,
                    mData: output.as_mut_ptr().cast(),
                }],
            };
            let status = unsafe {
                AudioConverterFillComplexBuffer(
                    self.raw,
                    Some(supply),
                    (&raw mut input).cast(),
                    (&mut count).into(),
                    (&mut list).into(),
                    null_mut(),
                )
            };
            if status != NEED_INPUT {
                check(status, "resampling audio")?;
            }
            for sample in &output[..count as usize] {
                let pcm = (sample * 32768.0).round() as i16;
                self.pcm.extend_from_slice(&pcm.to_le_bytes());
            }
            if status == NEED_INPUT || count == 0 {
                break;
            }
        }
        if !self.pcm.is_empty() {
            wav.append(&self.pcm)?;
        }
        Ok(())
    }
}

impl Drop for Converter {
    fn drop(&mut self) {
        unsafe { AudioConverterDispose(self.raw) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wav;
    use anyhow::Context;

    #[test]
    fn drifting_streams_stay_aligned_across_a_gap_and_rate_change() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let [mut mic, mut system] = Wav::pair(dir.path())?.map(Timeline::new);
        mic.packet(0.0, 48000.0, &[0.25; 480])?;
        system.packet(0.015, 32000.0, &[0.25; 320])?;

        // Two independent 10 ms packet clocks. The microphone loses 2 ms
        // over ten seconds, and both timestamps jitter by 4 ms.
        for i in 0..=1002 {
            let time = 3.0 + f64::from(i) * 0.01;
            let jitter = if i % 2 == 0 { 0.004 } else { -0.004 };
            let mut input = [0.25; 480];
            let mut playback = [0.25; 441];
            if i == 1000 {
                input[96..].fill(2.0);
                playback.fill(2.0);
            }
            mic.packet(time - f64::from(i) * 0.000002 + jitter, 48000.0, &input)?;
            system.packet(time - jitter, 44100.0, &playback)?;
        }
        let mut positions = Vec::new();
        for (mut track, name, start) in [(mic, "mic.wav", 0), (system, "system.wav", 240)] {
            track.flush()?;
            track.wav.finish(track.wav.bytes)?;
            let samples = wav::pcm(&dir.path().join(name))?
                .samples::<i16>()
                .collect::<hound::Result<Vec<_>>>()?;
            let first = samples.iter().position(|&s| s != 0);
            assert_eq!(first, Some(start), "{name} starts at the wrong time");
            assert!(samples[16000..2 * 16000].iter().all(|&s| s == 0));
            let steady = &samples[4 * 16000..12 * 16000];
            let minimum = steady.iter().copied().min().unwrap();
            assert!(minimum > 8000, "{name} steady signal dropped to {minimum}");
            let hit = samples
                .iter()
                .position(|&s| s == i16::MAX)
                .context("missing clipped pulse")?;
            assert!(hit.abs_diff(13 * 16000) <= 16, "{name} pulse at {hit}");
            positions.push(hit);
        }
        assert!(positions[0].abs_diff(positions[1]) <= 16);
        Ok(())
    }

    #[test]
    fn overlapping_packets_keep_only_the_new_audio() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let [wav, _] = Wav::pair(dir.path())?;
        let mut track = Timeline::new(wav);
        track.packet(0.0, 16000.0, &[0.5; 480])?;
        let mut overlap = [-2.0; 480];
        overlap[..320].fill(1.0);
        track.packet(0.010, 16000.0, &overlap)?;
        track.flush()?;
        track.wav.finish(track.wav.bytes)?;
        let samples = wav::pcm(&dir.path().join("mic.wav"))?
            .samples::<i16>()
            .collect::<hound::Result<Vec<_>>>()?;
        assert_eq!(&samples[..480], &[16384; 480]);
        assert_eq!(&samples[480..], &[i16::MIN; 160]);
        Ok(())
    }
}
