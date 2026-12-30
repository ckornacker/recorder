//! Recorder's native 16 kHz mono PCM format.
use crate::Cancellation;
use hound::{SampleFormat, WavReader, WavSpec};
use std::{
    fs::File,
    io::{self, BufReader, Read},
    path::Path,
};

pub(crate) const RATE: u32 = 16_000;
#[cfg(any(target_os = "linux", target_os = "macos"))]
pub(crate) const BYTES_PER_SECOND: u64 = 2 * RATE as u64;
pub(crate) const HEADER: u64 = 44;
/// Largest whole number of samples that a WAV header can describe.
pub(crate) const MAX_BYTES: u64 = (u32::MAX as u64 - 36) & !1;

/// Open 16 kHz mono PCM, including WAV files with extra metadata chunks.
pub(crate) fn pcm(path: &Path) -> anyhow::Result<WavReader<BufReader<File>>> {
    let reader = WavReader::open(path)?;
    let spec = WavSpec {
        channels: 1,
        sample_rate: RATE,
        bits_per_sample: 16,
        sample_format: SampleFormat::Int,
    };
    anyhow::ensure!(reader.spec() == spec, "expected 16 kHz mono 16-bit PCM");
    anyhow::ensure!(
        (1..=MAX_BYTES / 2).contains(&u64::from(reader.len())),
        "invalid sample count for PCM WAV"
    );
    Ok(reader)
}

pub(crate) fn wav_header(bytes: u32) -> [u8; 44] {
    let mut h = *b"RIFF....WAVEfmt ....................data....";
    h[4..8].copy_from_slice(&(bytes + 36).to_le_bytes());
    h[16..20].copy_from_slice(&16u32.to_le_bytes());
    h[20..22].copy_from_slice(&1u16.to_le_bytes()); // PCM
    h[22..24].copy_from_slice(&1u16.to_le_bytes()); // mono
    h[24..28].copy_from_slice(&RATE.to_le_bytes());
    h[28..32].copy_from_slice(&(RATE * 2).to_le_bytes());
    h[32..34].copy_from_slice(&2u16.to_le_bytes());
    h[34..36].copy_from_slice(&16u16.to_le_bytes());
    h[40..44].copy_from_slice(&bytes.to_le_bytes());
    h
}

/// Only skip complete recordings of digital silence in our exact format.
/// Leave other WAV layouts and any read failures to the speech runtime.
pub(crate) fn silent(path: &Path, cancel: &Cancellation) -> io::Result<bool> {
    let mut file = File::open(path)?;
    let len = file.metadata()?.len();
    if !(HEADER + 2..=HEADER + MAX_BYTES).contains(&len) || !len.is_multiple_of(2) {
        return Ok(false);
    }
    let mut header = [0; HEADER as usize];
    file.read_exact(&mut header)?;
    let mut left = len - HEADER;
    if header != wav_header(left as u32) {
        return Ok(false);
    }
    let mut buffer = [0; 32 * 1024];
    while left > 0 {
        if cancel.is_cancelled() {
            return Ok(false);
        }
        let count = left.min(buffer.len() as u64) as usize;
        file.read_exact(&mut buffer[..count])?;
        if buffer[..count].iter().any(|&byte| byte != 0) {
            return Ok(false);
        }
        left -= count as u64;
    }
    Ok(file.metadata()?.len() == len)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn only_complete_nonempty_digital_silence_qualifies() -> io::Result<()> {
        let temp = tempfile::NamedTempFile::new()?;
        let path = temp.path();
        let cancel = Cancellation::default();
        let check = |data: &[u8]| -> io::Result<bool> {
            fs::write(path, data)?;
            silent(path, &cancel)
        };
        let mut data = wav_header(64000).to_vec();
        data.resize(data.len() + 64000, 0);
        assert!(check(&data)?);
        assert!(!check(&wav_header(0))?);
        assert!(!check(&data[..data.len() - 2])?);
        let last_sample = data.len() - 2;
        data[last_sample] = 1;
        assert!(!check(&data)?);
        data[last_sample] = 0;
        data[22] = 2;
        assert!(!check(&data)?);
        data[22] = 1;
        cancel.cancel();
        assert!(!check(&data)?);
        Ok(())
    }
}
