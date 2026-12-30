//! Acoustic echo cancellation on a private copy of the microphone track.
use crate::{Cancellation, wav};
use anyhow::Result;
use hound::WavWriter;
use sonora::{AudioProcessing, Config, StreamConfig, config::EchoCanceller};
use std::{fs::File, io::BufWriter, path::Path};

const FRAME: usize = wav::RATE as usize / 100; // 10 ms
// Measured AEC3 output latency at 16 kHz. Sonora estimates the acoustic
// delay between the speakers and microphone separately.
const LATENCY: usize = 128;

fn frame(samples: &mut impl Iterator<Item = hound::Result<i16>>) -> Result<[i16; FRAME]> {
    let mut buffer = [0; FRAME];
    for (dest, sample) in buffer.iter_mut().zip(samples) {
        *dest = sample?;
    }
    Ok(buffer)
}

pub(crate) fn cancel_echo(
    mic: &Path,
    playback: &Path,
    output: &Path,
    cancel: &Cancellation,
) -> Result<()> {
    let mic = wav::pcm(mic)?;
    let playback = wav::pcm(playback)?;
    let mut writer = WavWriter::new(BufWriter::new(File::create_new(output)?), mic.spec())?;
    let stream = StreamConfig::new(wav::RATE, 1);
    let mut processor = AudioProcessing::builder()
        .config(Config {
            echo_canceller: Some(EchoCanceller {
                enforce_high_pass_filtering: false,
                ..Default::default()
            }),
            ..Default::default()
        })
        .capture_config(stream)
        .render_config(stream)
        .build();

    // Pad short inputs with silence and flush the last samples. Only write
    // the original mic interval so both tracks stay on the same timeline.
    let mut remaining = mic.len() as usize;
    let mut mic = mic.into_samples();
    let mut playback = playback.into_samples();
    let mut skip = LATENCY;
    let mut processed = [0; FRAME];
    while remaining > 0 {
        cancel.check()?;
        processor.process_render_i16(&frame(&mut playback)?, &mut processed)?;
        processor.process_capture_i16(&frame(&mut mic)?, &mut processed)?;
        let count = remaining.min(FRAME - skip);
        for &sample in &processed[skip..skip + count] {
            writer.write_sample(sample)?;
        }
        remaining -= count;
        skip = 0;
    }
    writer.finalize()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn process(mic: &[i16], playback: &[i16]) -> Result<Vec<i16>> {
        let dir = tempfile::tempdir()?;
        let write = |name: &str, samples: &[i16]| -> Result<_> {
            let path = dir.path().join(name);
            let mut data = wav::wav_header(2 * samples.len() as u32).to_vec();
            data.extend(samples.iter().flat_map(|s| s.to_le_bytes()));
            fs::write(&path, data)?;
            Ok(path)
        };
        let mic = write("mic.wav", mic)?;
        let playback = write("system.wav", playback)?;
        let output = dir.path().join("clean.wav");
        cancel_echo(&mic, &playback, &output, &Cancellation::default())?;
        Ok(wav::pcm(&output)?
            .into_samples()
            .collect::<hound::Result<_>>()?)
    }

    #[test]
    fn preserves_mic_timing_through_the_last_sample() -> Result<()> {
        for len in [1, FRAME - 1, FRAME, FRAME + 1, FRAME * 10 + 97] {
            let mut mic = vec![0; len];
            mic[len - 1] = 10_000;
            let cleaned = process(&mic, &[0; FRAME])?;
            assert_eq!(cleaned.len(), len);
            let peak = cleaned
                .iter()
                .enumerate()
                .max_by_key(|(_, s)| s.unsigned_abs())
                .unwrap();
            assert_eq!(peak.0, len - 1);
            assert!(*peak.1 > 5_000);
        }
        Ok(())
    }

    #[test]
    fn attenuates_a_delayed_copy_of_playback() -> Result<()> {
        // Deterministic broadband noise with a 50 ms echo and no local talker.
        let mut seed = 42u32;
        let playback: Vec<_> = (0..3 * wav::RATE)
            .map(|_| {
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                (seed as i32 >> 18) as i16
            })
            .collect();
        let mut mic = vec![0; 5 * FRAME];
        mic.extend(playback.iter().map(|s| s / 2));
        let cleaned = process(&mic, &playback)?;
        let energy = |samples: &[i16]| {
            samples[2 * wav::RATE as usize..]
                .iter()
                .map(|&s| i64::from(s).pow(2))
                .sum::<i64>()
        };
        assert!(energy(&cleaned) < energy(&mic) / 10);
        Ok(())
    }
}
