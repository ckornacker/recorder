use crate::{Event, Recorder};
use anyhow::{Context, Result, anyhow, ensure};
#[cfg(target_os = "linux")]
use rustix::{
    event::{PollFd, PollFlags, poll},
    process::{Pid, PidfdFlags, pidfd_open},
};
use serde::Deserialize;
use serde_json::error::Category;
use std::{
    env, fmt,
    fs::File,
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    process::{Command, ExitStatus, Stdio},
    time::Duration,
};

/// A GPU build of an inference tool and the device it should use.
pub(crate) struct Vulkan {
    program: PathBuf,
    device: String,
    pub description: String,
}

impl Vulkan {
    pub fn command(&self, original: &Command) -> Command {
        let mut cmd = Command::new(&self.program);
        cmd.args(original.get_args())
            .arg("--device")
            .arg(&self.device);
        cmd
    }

    /// CrispASR takes the numeric ggml Vulkan index, e.g. 1 for Vulkan1.
    pub fn for_whisper(&self, program: PathBuf) -> Result<Self> {
        let index = self
            .device
            .strip_prefix("Vulkan")
            .context("expected a Vulkan device")?;
        Ok(Self {
            program,
            device: index.parse::<usize>()?.to_string(),
            description: self.description.clone(),
        })
    }
}

/// A tool that exited unsuccessfully. The message leaves out `stderr`, which can
/// quote the meeting, because frontends show messages in notifications.
#[derive(Debug)]
pub struct ToolError {
    pub tool: String,
    pub status: ExitStatus,
    /// The end of the tool's error output.
    pub stderr: String,
}

impl fmt::Display for ToolError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} failed ({})", self.tool, self.status)
    }
}

impl std::error::Error for ToolError {}

/// Describe invalid tool output without the input, which can quote the meeting.
pub(crate) fn json_error(error: &serde_json::Error) -> anyhow::Error {
    let reason = match error.classify() {
        Category::Data => "unexpected JSON fields or types",
        Category::Eof => "incomplete JSON",
        _ => "invalid JSON",
    };
    anyhow!(
        "{reason} at line {}, column {}",
        error.line(),
        error.column()
    )
}

#[derive(Deserialize)]
struct Device {
    name: String,
    description: String,
    kind: String,
}

fn preferred_gpu(json: &[u8]) -> Result<Option<Device>> {
    #[derive(Deserialize)]
    struct Devices {
        devices: Vec<Device>,
    }
    let devices = serde_json::from_slice::<Devices>(json)?.devices;
    Ok(devices
        .into_iter()
        .filter(|d| d.name.starts_with("Vulkan") && matches!(d.kind.as_str(), "gpu" | "igpu"))
        .max_by_key(|d| d.kind == "gpu"))
}

/// Find the llama.cpp name of a GPU, since both engines number devices
/// independently. Each line reads `Vulkan0: Name (4096 MiB, 3900 MiB free)`.
fn llama_device(list: &str, description: &str) -> Option<String> {
    list.lines().find_map(|line| {
        let (id, info) = line.trim().split_once(": ")?;
        let (name, _) = info.rsplit_once(" (")?;
        (id.starts_with("Vulkan") && name == description).then(|| id.to_owned())
    })
}

impl<F: Fn(Event)> Recorder<F> {
    /// Speech runtimes accept other WAV formats. Echo cancellation needs 16 kHz mono PCM.
    pub(crate) fn decode(&self, input: &Path, wav: PathBuf, require_pcm: bool) -> Result<PathBuf> {
        self.emit(Event::Decoding);
        let path = input.canonicalize()?;
        let mut header = [0; 12];
        File::open(&path)?
            .read_exact(&mut header)
            .context("empty or incomplete audio file")?;
        if &header[..4] == b"RIFF"
            && &header[8..] == b"WAVE"
            && (!require_pcm || crate::wav::pcm(&path).is_ok())
        {
            return Ok(path);
        }
        self.execute(
            Command::new("ffmpeg")
                .args([
                    "-nostdin",
                    "-v",
                    "error",
                    "-protocol_whitelist",
                    "file",
                    "-i",
                ])
                .arg(path)
                .args([
                    "-map",
                    "0:a:0",
                    "-vn",
                    "-ac",
                    "1",
                    "-ar",
                    "16000",
                    "-c:a",
                    "pcm_s16le",
                ])
                // Omit FFmpeg's encoder tag so converted tracks can also
                // use the native WAV silence check before echo cancellation.
                .args(require_pcm.then_some("-bitexact"))
                .arg(&wav),
        )
        .context("decoding audio. Install FFmpeg or provide a 16 kHz mono 16-bit PCM WAV file")?;
        ensure!(wav.metadata()?.len() > 44, "no audio samples");
        Ok(wav)
    }

    /// Load a Vulkan runtime, falling back to CPU if it is unavailable.
    pub(crate) fn optional_vulkan(
        &self,
        load: impl FnOnce() -> Result<Option<Vulkan>>,
    ) -> Result<Option<Vulkan>> {
        if self.settings.cpu_only || !cfg!(target_os = "linux") {
            return Ok(None);
        }
        match load() {
            Ok(Some(gpu)) => {
                self.emit(Event::Vulkan {
                    device: gpu.description.clone(),
                });
                Ok(Some(gpu))
            }
            Ok(None) => Ok(None),
            Err(e) => {
                self.cancel.check()?;
                self.warn(format!("Vulkan unavailable ({e}). Using CPU"));
                Ok(None)
            }
        }
    }

    pub(crate) fn speech_gpu(&self, program: PathBuf) -> Result<Option<Vulkan>> {
        let json = self.execute(Command::new(&program).args(["devices", "--json"]))?;
        Ok(preferred_gpu(&json)?.map(|d| Vulkan {
            program,
            device: d.name,
            description: d.description,
        }))
    }

    pub(crate) fn llama_gpu(
        &self,
        program: PathBuf,
        description: String,
    ) -> Result<Option<Vulkan>> {
        let list = self.execute(Command::new(&program).arg("--list-devices"))?;
        let device = llama_device(std::str::from_utf8(&list)?, &description)
            .context("selected GPU missing in llama.cpp")?;
        Ok(Some(Vulkan {
            program,
            device,
            description,
        }))
    }

    /// Run a command on the GPU if one is selected, retrying once on the CPU.
    /// A failure clears `vulkan`, so the caller's stage stays on the CPU.
    pub(crate) fn inference(&self, cmd: Command, vulkan: &mut Option<&Vulkan>) -> Result<Vec<u8>> {
        self.inference_with_fallback(cmd, vulkan, |_| true)
    }

    pub(crate) fn inference_with_fallback(
        &self,
        cmd: Command,
        vulkan: &mut Option<&Vulkan>,
        retry_on_cpu: impl FnOnce(&anyhow::Error) -> bool,
    ) -> Result<Vec<u8>> {
        if let Some(gpu) = vulkan {
            match self.run_inference(gpu.command(&cmd)) {
                Ok(output) => return Ok(output),
                Err(e) if !retry_on_cpu(&e) => return Err(e),
                Err(_) => {}
            }
            self.cancel.check()?;
            self.warn(format!(
                "Vulkan failed on {}. Retrying on CPU",
                gpu.description
            ));
            *vulkan = None;
        }
        self.run_inference(cmd)
    }

    pub(crate) fn run_inference(&self, mut cmd: Command) -> Result<Vec<u8>> {
        if let Some(threads) = self.settings.threads {
            cmd.arg("--threads").arg(threads.to_string());
        }
        self.execute(&mut cmd)
    }

    /// Run a tool to completion and return its stdout. Cancellation kills it.
    pub(crate) fn execute(&self, cmd: &mut Command) -> Result<Vec<u8>> {
        self.cancel.check()?;
        // Unlike pipes, files need no reader while we poll for cancellation.
        let mut stdout = tempfile::tempfile()?;
        let mut stderr = tempfile::tempfile()?;
        let tool = Path::new(cmd.get_program())
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        // llama.cpp reads defaults from these variables.
        for (key, _) in env::vars_os() {
            if key.to_string_lossy().starts_with("LLAMA_ARG_") {
                cmd.env_remove(key);
            }
        }
        let mut child = cmd
            .stdin(Stdio::null())
            .stdout(stdout.try_clone()?)
            .stderr(stderr.try_clone()?)
            .spawn()
            .with_context(|| format!("starting {tool}"))?;
        // A pidfd wakes us as soon as the tool exits. The timeout is only
        // for cancellation. Older kernels and macOS use short sleeps.
        #[cfg(target_os = "linux")]
        let exited = pidfd_open(Pid::from_child(&child), PidfdFlags::empty()).ok();
        let status = loop {
            if self.cancel.is_cancelled() {
                let _ = child.kill();
                let _ = child.wait();
                self.cancel.check()?;
            }
            if let Some(s) = child.try_wait()? {
                break s;
            }
            #[cfg(target_os = "linux")]
            if let Some(fd) = &exited {
                let timeout = Duration::from_millis(80).try_into().unwrap();
                if poll(&mut [PollFd::new(fd, PollFlags::IN)], Some(&timeout)).is_ok() {
                    continue;
                }
            }
            std::thread::sleep(Duration::from_millis(10));
        };
        if !status.success() {
            let tail = stderr.metadata()?.len().saturating_sub(1500);
            stderr.seek(SeekFrom::Start(tail))?;
            let mut reason = Vec::new();
            stderr.read_to_end(&mut reason)?;
            let stderr = String::from_utf8_lossy(&reason).trim().to_owned();
            return Err(ToolError {
                tool,
                status,
                stderr,
            }
            .into());
        }
        stdout.rewind()?;
        let mut bytes = Vec::new();
        stdout.read_to_end(&mut bytes)?;
        Ok(bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Cancellation, Settings};
    use std::cell::Cell;

    #[test]
    fn cancellation_interrupts_a_running_tool() -> Result<()> {
        let cancel = Cancellation::default();
        let recorder = Recorder::new(Settings::new("cache"), cancel.clone(), |_| {});
        let trigger = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(50));
            cancel.cancel();
        });
        let error = recorder
            .execute(Command::new("sleep").arg("3"))
            .unwrap_err();
        trigger.join().unwrap();
        assert_eq!(error.to_string(), "cancelled");
        Ok(())
    }

    #[test]
    fn prefers_discrete_graphics_and_matches_by_name_across_engines() -> Result<()> {
        let json = br#"{"devices":[
            {"name":"Vulkan0","description":"Integrated","kind":"igpu"},
            {"name":"Vulkan1","description":"Discrete (Mobile)","kind":"gpu"},
            {"name":"CPU","description":"Processor","kind":"cpu"}
        ]}"#;
        let gpu = preferred_gpu(json)?.unwrap();
        assert_eq!(gpu.name, "Vulkan1");
        let list = "Vulkan0: Discrete (Mobile) (4096 MiB, 3900 MiB free)\n\
                    Vulkan1: Integrated (8192 MiB, 7000 MiB free)";
        assert_eq!(
            llama_device(list, &gpu.description).as_deref(),
            Some("Vulkan0")
        );
        assert!(llama_device(list, "Other").is_none());
        let integrated =
            br#"{"devices":[{"name":"Vulkan0","description":"Integrated","kind":"igpu"}]}"#;
        assert_eq!(preferred_gpu(integrated)?.unwrap().name, "Vulkan0");
        let cpu = br#"{"devices":[{"name":"CPU","description":"Processor","kind":"cpu"}]}"#;
        assert!(preferred_gpu(cpu)?.is_none());
        Ok(())
    }

    #[test]
    fn a_failed_vulkan_command_retries_on_cpu_unless_cancelled() -> Result<()> {
        let cancel = Cancellation::default();
        let warnings = Cell::new(0);
        let recorder = Recorder::new(Settings::new("cache"), cancel.clone(), |event| {
            assert!(matches!(event, Event::Warning { .. }));
            warnings.set(warnings.get() + 1);
        });
        let selected = Vulkan {
            program: "false".into(),
            device: "Vulkan0".into(),
            description: "Test GPU".into(),
        };
        let mut gpu = Some(&selected);
        let mut cmd = Command::new("echo");
        cmd.arg("original");
        assert_eq!(recorder.inference(cmd, &mut gpu)?, b"original\n");
        assert!(gpu.is_none());
        assert_eq!(warnings.get(), 1);

        let mut next = Some(&selected);
        cancel.cancel();
        assert!(recorder.inference(Command::new("echo"), &mut next).is_err());
        assert!(next.is_some());
        assert_eq!(warnings.get(), 1);
        Ok(())
    }
}
