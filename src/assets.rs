//! Pinned downloads, the shared model cache and per-job runtimes.
use crate::{AsrModel, Event, Recorder, SummaryModel, process::Vulkan};
use anyhow::{Context, Result, bail, ensure};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    env,
    fs::{self, File},
    io::{self, Read, Seek, Write},
    os::unix::fs::{MetadataExt, PermissionsExt},
    path::{Path, PathBuf},
    sync::LazyLock,
    time::Duration,
};
use tempfile::TempDir;

pub(crate) static MANIFEST: LazyLock<HashMap<String, Asset>> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../assets.json")).expect("valid assets.json")
});

#[derive(Clone, Deserialize)]
pub(crate) struct Asset {
    url: String,
    pub size: u64,
    sha256: String,
    unpacked: Option<Unpacked>,
}

#[derive(Clone, Deserialize)]
struct Unpacked {
    size: u64,
    blake3: String,
}

impl Unpacked {
    /// Hash the private copy, never a path that can change before copying.
    fn verified(&self, file: &mut File) -> Result<bool> {
        if file.metadata()?.len() != self.size {
            return Ok(false);
        }
        file.rewind()?;
        let hash = blake3::Hasher::new().update_reader(file)?.finalize();
        Ok(hash == blake3::Hash::from_hex(&self.blake3)?)
    }

    fn restore(&self, cached: &Path, out: &mut File) -> Result<bool> {
        let m = cached.symlink_metadata()?;
        if !m.is_file() || m.len() != self.size {
            return Ok(false);
        }
        io::copy(&mut File::open(cached)?.take(self.size), out)?;
        self.verified(out)
    }

    fn save(cache: &Path, cached: &Path, out: &mut File) -> Result<()> {
        let mut temp = tempfile::NamedTempFile::new_in(cache)?;
        out.rewind()?;
        io::copy(out, temp.as_file_mut())?;
        temp.persist(cached)?;
        Ok(())
    }
}

impl Asset {
    fn filename(&self) -> &str {
        self.url
            .rsplit_once('/')
            .map_or(self.url.as_str(), |(_, name)| name)
    }

    /// Path and content of the file that remembers a verified model, so large
    /// weights are not hashed on every run. Runtime archives always are.
    fn model_stamp(&self, path: &Path) -> Option<(PathBuf, String)> {
        let extension = path.extension()?.to_str()?;
        if !matches!(extension, "gguf" | "bin") {
            return None;
        }
        let m = path.symlink_metadata().ok()?;
        if !m.is_file() || m.len() != self.size {
            return None;
        }
        Some((
            path.with_added_extension("verified"),
            format!(
                "{} {} {} {} {} {} {}",
                self.sha256,
                m.dev(),
                m.ino(),
                m.mtime(),
                m.mtime_nsec(),
                m.ctime(),
                m.ctime_nsec()
            ),
        ))
    }

    fn remember(&self, path: &Path) {
        if let Some((stamp, value)) = self.model_stamp(path) {
            let _ = fs::write(stamp, value);
        }
    }
}

/// Everything one transcription needs. Dropping it removes the runtimes.
pub(crate) struct SpeechAssets {
    pub speech: PathBuf,
    pub vulkan: Option<Vulkan>,
    pub whisper: Option<WhisperRuntime>,
    pub asr: PathBuf,
    pub vad: PathBuf,
    pub diarizer: PathBuf,
    _runtime: TempDir,
}

pub(crate) struct WhisperRuntime {
    pub program: PathBuf,
    pub vulkan: Option<Vulkan>,
}

impl SpeechAssets {
    #[cfg(test)]
    pub fn stub() -> Self {
        let script = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/speech.sh");
        let runtime = tempfile::tempdir().unwrap();
        let speech = runtime.path().join("speech");
        std::os::unix::fs::symlink(script, &speech).unwrap();
        Self {
            speech,
            vulkan: None,
            whisper: None,
            asr: "asr".into(),
            vad: "vad".into(),
            diarizer: "diarizer".into(),
            _runtime: runtime,
        }
    }

    /// Drop the speech runtime, keeping the GPU name to find it in llama.cpp.
    pub fn into_gpu_name(self) -> Option<String> {
        self.vulkan.map(|gpu| gpu.description)
    }
}

/// Everything one notes stage needs. Dropping it removes the runtime.
pub(crate) struct SummaryAssets {
    pub llama: PathBuf,
    pub vulkan: Option<Vulkan>,
    pub writer: PathBuf,
    pub reviewer: Option<PathBuf>,
    _runtime: TempDir,
}

/// Manifest keys of the CPU or Metal builds for one platform.
struct RuntimeKeys {
    speech: &'static str,
    llama: &'static str,
    whisper: &'static str,
}

fn runtime_keys() -> Result<RuntimeKeys> {
    match (env::consts::OS, env::consts::ARCH) {
        ("linux", "x86_64") => Ok(RuntimeKeys {
            speech: "speech-linux",
            llama: "llama-linux",
            whisper: "whisper-linux",
        }),
        ("macos", "aarch64") => Ok(RuntimeKeys {
            speech: "speech-macos",
            llama: "llama-macos",
            whisper: "whisper-macos",
        }),
        (os, arch) => {
            bail!("no prebuilt runtimes for {os}/{arch}. Use Linux x86_64 or macOS arm64")
        }
    }
}

fn unpack_program(archive: PathBuf, dir: &Path, binary: &str) -> Result<PathBuf> {
    tar::Archive::new(flate2::read::GzDecoder::new(File::open(archive)?)).unpack(dir)?;
    let program = dir.join(binary);
    ensure!(program.is_file(), "{binary} missing in runtime archive");
    Ok(program)
}

fn unpack_llama(archive: PathBuf, dir: &Path) -> Result<PathBuf> {
    unpack_program(archive, dir, "llama-b13368/llama-completion")
}

fn unpack_whisper(archive: PathBuf, dir: &Path) -> Result<PathBuf> {
    let name = archive
        .file_name()
        .and_then(|s| s.to_str())
        .and_then(|s| s.strip_suffix(".tar.gz"))
        .context("invalid Whisper runtime filename")?;
    let binary = format!("{name}/crispasr");
    unpack_program(archive, dir, &binary)
}

impl<F: Fn(Event)> Recorder<F> {
    /// Lock the cache and create a private directory for unpacked runtimes.
    /// The lock covers preparation only. The runtime lives as long as its stage.
    fn open_cache(&self) -> Result<(PathBuf, File, TempDir)> {
        self.cancel.check()?;
        let cache = &self.settings.cache;
        fs::create_dir_all(cache).with_context(|| format!("creating cache {}", cache.display()))?;
        let cache = cache.canonicalize()?;
        let lock = File::options()
            .write(true)
            .create(true)
            .truncate(false)
            .open(cache.join(".lock"))?;
        lock.try_lock()
            .context("another process is preparing this cache. Retry when it finishes")?;
        let runtime = tempfile::Builder::new()
            .prefix("runtime-")
            .permissions(fs::Permissions::from_mode(0o700))
            .tempdir_in(&cache)?;
        Ok((cache, lock, runtime))
    }

    /// Keep a non-executable copy of the ZIP member. Only the verified
    /// per-job copy receives execute permission, including on cache hits.
    fn speech_program(&self, cache: &Path, asset: &Asset, speech: PathBuf) -> Result<PathBuf> {
        self.cancel.check()?;
        let pin = asset
            .unpacked
            .as_ref()
            .context("missing speech runtime pin")?;
        let name = format!("{}.unpacked", asset.filename());
        let cached = cache.join(&name);
        let mut out = File::create_new(&speech)?;
        self.emit(Event::Verifying { file: name });
        if !pin.restore(&cached, &mut out).unwrap_or(false) {
            let archive = self.fetch(cache, asset)?;
            let mut zip = zip::ZipArchive::new(File::open(archive)?)?;
            out.set_len(0)?;
            out.rewind()?;
            io::copy(&mut zip.by_name("speech")?, &mut out)?;
            ensure!(pin.verified(&mut out)?, "invalid unpacked speech runtime");
            // Running from a verified archive also works when space is tight.
            let _ = Unpacked::save(cache, &cached, &mut out);
        }
        out.set_permissions(fs::Permissions::from_mode(0o700))?;
        Ok(speech)
    }

    pub(crate) fn speech_assets(&self) -> Result<SpeechAssets> {
        self.cancel.check()?;
        self.emit(Event::Preparing {
            profile: self.settings.profile,
        });
        let keys = runtime_keys()?;
        let (cache, _lock, runtime) = self.open_cache()?;
        let get = |key: &str| self.fetch(&cache, &MANIFEST[key]);
        let speech = self.speech_program(
            &cache,
            &MANIFEST[keys.speech],
            runtime.path().join("speech"),
        )?;
        let vulkan = self.optional_vulkan(|| {
            let program = self.speech_program(
                &cache,
                &MANIFEST["speech-vulkan"],
                runtime.path().join("speech-vulkan"),
            )?;
            self.speech_gpu(program)
        })?;

        let model = self.settings.asr();
        let (whisper, vad) = if model == AsrModel::WhisperTurbo {
            let program = unpack_whisper(get(keys.whisper)?, runtime.path())?;
            let vulkan = self.optional_vulkan(|| {
                let Some(gpu) = &vulkan else { return Ok(None) };
                let program = unpack_whisper(get("whisper-vulkan")?, runtime.path())?;
                Ok(Some(gpu.for_whisper(program)?))
            })?;
            (Some(WhisperRuntime { program, vulkan }), "whisper-vad")
        } else {
            (None, "vad")
        };
        Ok(SpeechAssets {
            speech,
            vulkan,
            whisper,
            vad: get(vad)?,
            diarizer: get("diarizer")?,
            asr: get(model.asset())?,
            _runtime: runtime,
        })
    }

    pub(crate) fn summary_assets(&self, gpu_name: Option<String>) -> Result<SummaryAssets> {
        let keys = runtime_keys()?;
        let (cache, _lock, runtime) = self.open_cache()?;
        let get = |key: &str| self.fetch(&cache, &MANIFEST[key]);
        let llama = unpack_llama(get(keys.llama)?, runtime.path())?;
        let vulkan = self.optional_vulkan(|| {
            let Some(name) = gpu_name else {
                return Ok(None);
            };
            let program = unpack_llama(get("llama-vulkan")?, &runtime.path().join("vulkan"))?;
            self.llama_gpu(program, name)
        })?;
        let (writer, reviewer) = self.summary_weights(get)?;
        Ok(SummaryAssets {
            llama,
            vulkan,
            writer,
            reviewer,
            _runtime: runtime,
        })
    }

    /// Fetch the writer and any reviewer. Both roles can share one model.
    fn summary_weights(
        &self,
        mut get: impl FnMut(&str) -> Result<PathBuf>,
    ) -> Result<(PathBuf, Option<PathBuf>)> {
        let mut weights = |model: SummaryModel| -> Result<PathBuf> {
            let paths = model
                .assets()
                .iter()
                .map(|key| get(key))
                .collect::<Result<Vec<_>>>()?;
            paths.into_iter().next().context("model without weights")
        };
        let model = self.settings.writer();
        let writer = weights(model)?;
        let reviewer = match self.settings.reviewer() {
            Some(reviewer) if reviewer == model => Some(writer.clone()),
            Some(reviewer) => Some(weights(reviewer)?),
            None => None,
        };
        Ok((writer, reviewer))
    }

    fn fetch(&self, cache: &Path, asset: &Asset) -> Result<PathBuf> {
        let name = asset.filename();
        let path = cache.join(name);
        let part = cache.join(format!("{name}.part"));
        self.cancel.check()?;
        if path.try_exists()? {
            if let Some((stamp, expected)) = asset.model_stamp(&path)
                && fs::read_to_string(stamp).is_ok_and(|s| s == expected)
            {
                return Ok(path);
            }
            self.emit(Event::Verifying { file: name.into() });
            if self.valid(&path, asset)? {
                asset.remember(&path);
                return Ok(path);
            }
            ensure!(
                !self.settings.offline,
                "invalid cached file {} in offline mode",
                path.display()
            );
            self.warn(format!("Replacing invalid cached file {name}"));
        }
        ensure!(
            !self.settings.offline,
            "missing {name}. Run --prepare for this profile without --offline"
        );
        if !self.valid(&part, asset)? {
            self.download(asset, &part)
                .with_context(|| format!("downloading {name}. Retry to resume"))?;
            if !self.valid(&part, asset)? {
                fs::remove_file(&part)?;
                bail!("checksum verification failed for {name}");
            }
        }
        fs::rename(part, &path)?;
        asset.remember(&path);
        Ok(path)
    }

    fn valid(&self, path: &Path, asset: &Asset) -> Result<bool> {
        if !path.try_exists()? {
            return Ok(false);
        }
        let mut f = File::open(path)?;
        if f.metadata()?.len() != asset.size {
            return Ok(false);
        }
        let mut hash = Sha256::new();
        let mut buf = vec![0; 1024 * 1024];
        loop {
            self.cancel.check()?;
            let n = f.read(&mut buf)?;
            if n == 0 {
                break;
            }
            hash.update(&buf[..n]);
        }
        Ok(format!("{:x}", hash.finalize()) == asset.sha256)
    }

    fn download(&self, asset: &Asset, part: &Path) -> Result<()> {
        let mut done = fs::metadata(part).map_or(0, |m| m.len());
        if done >= asset.size {
            done = 0;
        }
        let progress = |bytes| {
            self.emit(Event::Download {
                file: asset.filename().into(),
                bytes,
                total: asset.size,
            })
        };
        progress(done);
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .https_only(true)
            .timeout_connect(Some(Duration::from_secs(20)))
            .timeout_per_read(Some(Duration::from_secs(60)))
            .build()
            .into();
        let mut req = agent.get(&asset.url);
        if done != 0 {
            req = req.header("Range", format!("bytes={done}-"));
        }
        let mut res = req.call()?;
        match res.status().as_u16() {
            200 => done = 0, // The host ignored Range and sent the whole file.
            206 => {
                let range = res
                    .headers()
                    .get("Content-Range")
                    .context("missing Content-Range")?
                    .to_str()?;
                ensure!(
                    range.starts_with(&format!("bytes {done}-")),
                    "invalid resume offset"
                );
            }
            status => bail!("unexpected HTTP response {status}"),
        }
        let mut file = File::options().create(true).append(true).open(part)?;
        if done == 0 {
            file.set_len(0)?;
        }
        let mut reader = res.body_mut().as_reader();
        let mut buf = vec![0; 256 * 1024];
        let mut last = done;
        loop {
            self.cancel.check()?;
            let count = reader.read(&mut buf)?;
            if count == 0 {
                break;
            }
            done += count as u64;
            ensure!(done <= asset.size, "response exceeds pinned file size");
            file.write_all(&buf[..count])?;
            if done - last >= asset.size / 100 {
                progress(done);
                last = done;
            }
        }
        ensure!(
            done == asset.size,
            "incomplete download ({done}/{} bytes)",
            asset.size
        );
        file.sync_all()?;
        if last != done {
            progress(done);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Cancellation, Profile, Settings};

    fn recorder(cache: &Path, profile: Profile, offline: bool) -> Recorder<impl Fn(Event)> {
        let settings = Settings {
            profile,
            offline,
            ..Settings::new(cache)
        };
        Recorder::new(settings, Cancellation::default(), |_| {})
    }

    #[test]
    fn both_parts_are_required_offline_and_shared_with_the_reviewer() {
        let tmp = tempfile::tempdir().unwrap();
        let cache = tmp.path();
        let recorder = recorder(cache, Profile::HighAccuracy, true);
        let mut assets = MANIFEST.clone();
        let keys = SummaryModel::Qwen4_35bA3b.assets();
        assert_eq!(keys.len(), 2);
        for &key in keys {
            let asset = assets.get_mut(key).unwrap();
            asset.size = key.len() as u64;
            asset.sha256 = format!("{:x}", Sha256::digest(key));
        }
        let [first, second] = [keys[0], keys[1]].map(|key| cache.join(assets[key].filename()));
        let get = |key: &str| recorder.fetch(cache, &assets[key]);
        fs::write(&first, keys[0]).unwrap();
        assert!(recorder.summary_weights(get).is_err());
        fs::write(&second, keys[1]).unwrap();
        let mut calls = vec![];
        let paths = recorder
            .summary_weights(|key| {
                calls.push(key.to_owned());
                get(key)
            })
            .unwrap();
        assert_eq!(calls, keys);
        assert_eq!(paths, (first.clone(), Some(first.clone())));
        fs::remove_file(first).unwrap();
        assert!(recorder.summary_weights(get).is_err());
    }

    #[test]
    fn replacing_model_invalidates_cached_verification() {
        let tmp = tempfile::tempdir().unwrap();
        let cache = tmp.path();
        let item = Asset {
            url: "https://example.invalid/test.gguf".into(),
            size: 3,
            sha256: format!("{:x}", Sha256::digest(b"abc")),
            unpacked: None,
        };
        let path = cache.join(item.filename());
        fs::write(&path, "abc").unwrap();
        let recorder = recorder(cache, Profile::Lightweight, true);
        assert_eq!(recorder.fetch(cache, &item).unwrap(), path);
        fs::rename(&path, cache.join("backup")).unwrap();
        fs::write(&path, "xyz").unwrap();
        assert!(recorder.fetch(cache, &item).is_err());
    }

    #[test]
    fn speech_cache_checks_private_bytes_and_repairs_damage_offline() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let cache = tmp.path();
        let archive = cache.join("runtime.zip");
        let cached = cache.join("runtime.zip.unpacked");
        let mut zip = zip::ZipWriter::new(File::create(&archive)?);
        zip.start_file("speech", zip::write::SimpleFileOptions::default())?;
        zip.write_all(b"abc")?;
        zip.finish()?;
        let asset = Asset {
            url: "https://example.invalid/runtime.zip".into(),
            size: archive.metadata()?.len(),
            sha256: format!("{:x}", Sha256::digest(fs::read(&archive)?)),
            unpacked: Some(Unpacked {
                size: 3,
                blake3: blake3::hash(b"abc").to_string(),
            }),
        };
        let recorder = recorder(cache, Profile::Lightweight, true);
        let load = |name| recorder.speech_program(cache, &asset, cache.join(name));
        let first = load("first")?;
        assert_eq!(first.metadata()?.mode() & 0o777, 0o700);
        assert_eq!(cached.metadata()?.mode() & 0o777, 0o600);
        fs::write(&cached, "xyz")?;
        assert_eq!(fs::read(first)?, b"abc");
        assert_eq!(fs::read(load("repaired")?)?, b"abc");
        fs::remove_file(archive)?;
        assert_eq!(fs::read(load("warm")?)?, b"abc");
        fs::write(&cached, "xyz")?;
        assert!(load("invalid").is_err());
        assert_eq!(cache.join("invalid").metadata()?.mode() & 0o111, 0);
        Ok(())
    }

    #[test]
    fn manifest_pins_https_downloads_by_digest() {
        for asset in MANIFEST.values() {
            assert!(asset.url.starts_with("https://"));
            assert_eq!(asset.sha256.len(), 64);
        }
        for key in ["speech-linux", "speech-vulkan", "speech-macos"] {
            let pin = MANIFEST[key].unpacked.as_ref().unwrap();
            assert!(pin.size > 0 && blake3::Hash::from_hex(&pin.blake3).is_ok());
        }
    }

    #[test]
    #[ignore = "fetches the small VAD model and a runtime over HTTPS"]
    fn verify_download_and_resume() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let cache = temp.path();
        let recorder = recorder(cache, Profile::Lightweight, false);
        for key in ["vad", "speech-linux"] {
            let item = &MANIFEST[key];
            let full = recorder.fetch(cache, item)?;
            let part = full.with_file_name(format!("{}.part", item.filename()));
            fs::rename(full, &part)?;
            File::options()
                .write(true)
                .open(&part)?
                .set_len(item.size / 2)?;
            let fetched = recorder.fetch(cache, item)?;
            assert!(recorder.valid(&fetched, item)?);
        }
        Ok(())
    }
}
