//! Private, recoverable WAV files for both capture backends.
use crate::wav::{BYTES_PER_SECOND, HEADER, MAX_BYTES, RATE, wav_header};
use crate::{Event, Recorder, Tracks};
use anyhow::{Context, Result, ensure};
use std::{
    fs::DirBuilder,
    io::{Seek, SeekFrom, Write},
    os::unix::fs::{DirBuilderExt, FileExt},
    path::Path,
    time::Duration,
};
use tempfile::NamedTempFile;

/// Bytes of 16-bit mono PCM, rounded down to whole samples.
pub(crate) fn pcm_bytes(duration: Duration) -> u64 {
    (duration.as_nanos() * RATE as u128 / 1_000_000_000 * 2).min(u64::MAX as u128) as u64
}

pub(crate) fn byte_limit(duration: Option<Duration>) -> Result<u64> {
    let limit = duration.map_or(MAX_BYTES, pcm_bytes);
    ensure!(
        (2..=MAX_BYTES).contains(&limit),
        "duration exceeds the WAV recording range"
    );
    Ok(limit)
}

pub(crate) struct Wav {
    file: NamedTempFile,
    pub bytes: u64,
}

impl Wav {
    /// Reserve both paths before opening either device. Empty files disappear
    /// on a failed start so they don't block a retry.
    pub fn pair(output: &Path) -> Result<[Self; 2]> {
        DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(output)?;
        let create = |name: &str| -> Result<Self> {
            let mut file = tempfile::Builder::new()
                .prefix(name)
                .rand_bytes(0)
                .tempfile_in(output)
                .with_context(|| {
                    format!(
                        "creating {} (choose a fresh directory with -o)",
                        output.join(name).display()
                    )
                })?;
            file.write_all(&wav_header(0))?;
            Ok(Self { file, bytes: 0 })
        };
        Ok([create("mic.wav")?, create("system.wav")?])
    }

    pub fn pad_to(&mut self, bytes: u64) -> Result<()> {
        self.file.seek(SeekFrom::Start(HEADER + bytes))?;
        self.bytes = bytes;
        Ok(())
    }

    pub fn append(&mut self, data: &[u8]) -> Result<()> {
        self.file.disable_cleanup(true);
        ensure!(
            self.bytes + data.len() as u64 <= MAX_BYTES,
            "recording reached the WAV size limit"
        );
        let previous = self.bytes;
        self.file.write_all(data)?;
        self.bytes += data.len() as u64;
        // Keep the file playable if this process is killed.
        if self.bytes / BYTES_PER_SECOND != previous / BYTES_PER_SECOND {
            self.file
                .as_file()
                .write_all_at(&wav_header((self.bytes & !1) as u32), 0)?;
        }
        Ok(())
    }

    pub fn finish(&mut self, bytes: u64) -> Result<()> {
        let save = || -> std::io::Result<()> {
            let file = self.file.as_file();
            file.set_len(HEADER + bytes)?;
            file.write_all_at(&wav_header(bytes as u32), 0)?;
            file.sync_all()
        };
        save().with_context(|| format!("saving {}", self.file.path().display()))?;
        self.file.disable_cleanup(true);
        Ok(())
    }
}

impl<F: Fn(Event)> Recorder<F> {
    pub(crate) fn recorded(
        &self,
        output: &Path,
        mic: &Wav,
        system: &Wav,
        bytes: u64,
    ) -> Result<Tracks> {
        let tracks = Tracks {
            mic: output.join("mic.wav"),
            system: output.join("system.wav"),
            originals: [
                mic.file.as_file().metadata()?,
                system.file.as_file().metadata()?,
            ],
        };
        self.emit(Event::Recorded {
            mic: tracks.mic.clone(),
            system: tracks.system.clone(),
            duration_ms: bytes * 1000 / BYTES_PER_SECOND,
        });
        Ok(tracks)
    }
}
