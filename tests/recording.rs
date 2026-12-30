#![cfg(target_os = "linux")]

use nix::{
    sys::signal::{Signal, kill},
    unistd::Pid,
};
use serde_json::Value;
use std::{
    fs,
    io::{BufRead, BufReader},
    os::unix::fs::PermissionsExt,
    path::Path,
    process::{Command, Output, Stdio},
};

/// Synthetic `pw-dump` and `pw-record`. As the whole PATH, they keep tests away
/// from real devices.
const PIPEWIRE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/pipewire");

fn record(dir: &Path) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_recorder"));
    cmd.current_dir(dir).env("PATH", PIPEWIRE).args([
        "--record",
        "--offline",
        "--cache-dir",
        "cache",
        "--json",
        "-o",
        "meeting",
    ]);
    cmd
}

fn progress(out: &Output) -> Vec<Value> {
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

fn wav(dir: &Path, name: &str, expected: u8) -> usize {
    let path = dir.join("meeting").join(name);
    assert_eq!(path.metadata().unwrap().permissions().mode() & 0o777, 0o600);
    let data = fs::read(path).unwrap();
    assert_eq!(&data[0..4], b"RIFF");
    assert_eq!(&data[8..16], b"WAVEfmt ");
    let field = |i| u32::from_le_bytes(data[i..i + 4].try_into().unwrap()) as usize;
    assert_eq!(field(4), data.len() - 8);
    assert_eq!(field(24), 16000);
    assert_eq!(field(40), data.len() - 44);
    assert!(data[44..].contains(&expected));
    assert!(data[44..].iter().all(|b| *b == expected || *b == 0));
    data.len()
}

fn check_stopped(dir: &Path) {
    for name in ["101.pid", "202.pid"] {
        let pid = fs::read_to_string(dir.join(name)).unwrap();
        let pid = Pid::from_raw(pid.trim().parse().unwrap());
        assert_eq!(kill(pid, None), Err(nix::errno::Errno::ESRCH));
    }
}

#[test]
fn lists_devices_without_capturing_or_loading_models() {
    let dir = tempfile::tempdir().unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_recorder"))
        .current_dir(dir.path())
        .env("PATH", PIPEWIRE)
        .args(["--list-devices", "--json", "--cache-dir", "cache"])
        .output()
        .unwrap();
    assert!(out.status.success());
    let event: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(event["event"], "devices");
    let devices = &event["devices"];
    assert_eq!(devices[0]["kind"], "mic");
    assert_eq!(devices[0]["name"], "headset");
    assert_eq!(devices[1]["kind"], "sink");
    assert_eq!(devices[1]["serial"], 202);
    for path in ["cache", "101.pid", "202.pid"] {
        assert!(!dir.path().join(path).exists());
    }
}

#[test]
fn disabling_both_exports_always_keeps_audio_and_skips_models() {
    let dir = tempfile::tempdir().unwrap();
    let out = record(dir.path())
        .args([
            "--duration",
            "1",
            "--no-summary",
            "--no-transcript",
            "--echo-cancellation",
        ])
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    let events: Vec<Value> = String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(
        events
            .iter()
            .map(|e| e["event"].as_str().unwrap())
            .collect::<Vec<_>>(),
        ["recording", "recorded", "complete"]
    );
    assert_eq!(
        events[2],
        serde_json::json!({"event": "complete", "transcript": null, "summary": null})
    );
    for path in ["cache", "meeting/transcript.md", "meeting/summary.md"] {
        assert!(!dir.path().join(path).exists());
    }
    wav(dir.path(), "mic.wav", b'0');
    wav(dir.path(), "system.wav", b' ');
}

#[test]
fn timer_records_separate_private_tracks_then_attempts_offline_processing() {
    let dir = tempfile::tempdir().unwrap();
    let out = record(dir.path())
        .args(["--duration", "1"])
        .output()
        .unwrap();
    let events = progress(&out);
    assert_eq!(events[0]["event"], "recording");
    assert_eq!(events[0]["mic"], "headset");
    assert_eq!(events[0]["sink"], "output");
    assert_eq!(events[1]["event"], "recorded");
    assert_eq!(events[2]["event"], "decoding");
    assert!(events.iter().all(|e| e["event"] != "cancelling_echo"));
    assert!(events.iter().any(|e| e["event"] == "preparing"));
    assert!(
        events.last().unwrap()["message"]
            .as_str()
            .unwrap()
            .contains("--prepare")
    );
    let len = wav(dir.path(), "mic.wav", b'0');
    assert_eq!(len, wav(dir.path(), "system.wav", b' '));
    assert!((20000..=32044).contains(&len));
    check_stopped(dir.path());
}

#[test]
fn closing_frontend_stdin_stops_capture_without_cancelling_notes() {
    let dir = tempfile::tempdir().unwrap();
    let mut child = record(dir.path())
        .arg("--stop-on-eof")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut events = BufReader::new(child.stdout.take().unwrap()).lines();
    let first = events.next().unwrap().unwrap();
    assert!(first.contains("\"recording\""), "{first}");
    drop(child.stdin.take());
    let rest = events.collect::<Result<Vec<_>, _>>().unwrap();
    assert_eq!(child.wait().unwrap().code(), Some(1)); // deliberately empty offline cache
    assert!(rest[0].contains("\"recorded\""), "{rest:?}");
    assert!(rest.iter().any(|e| e.contains("\"preparing\"")));
    check_stopped(dir.path());
}

#[test]
fn interrupt_stops_capture_and_continues_processing() {
    let dir = tempfile::tempdir().unwrap();
    let mut child = record(dir.path())
        .args(["--mic", "101", "--sink", "output"])
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut events = BufReader::new(child.stdout.take().unwrap()).lines();
    let first = events.next().unwrap().unwrap();
    assert!(first.contains("\"recording\""), "{first}");
    kill(Pid::from_raw(child.id() as i32), Signal::SIGINT).unwrap();
    let rest = events.collect::<Result<Vec<_>, _>>().unwrap();
    assert_eq!(child.wait().unwrap().code(), Some(1));
    assert!(rest[0].contains("\"recorded\""), "{rest:?}");
    assert!(rest.iter().any(|e| e.contains("\"preparing\"")));
    assert!(!rest.iter().any(|e| e.contains("\"cancelled\"")));
    check_stopped(dir.path());
}

#[test]
fn second_interrupt_cancels_the_job_and_preserves_recorded_tracks() {
    let dir = tempfile::tempdir().unwrap();
    let mut child = record(dir.path())
        .env("SLOW_STOP", "1")
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut events = BufReader::new(child.stdout.take().unwrap()).lines();
    let first = events.next().unwrap().unwrap();
    assert!(first.contains("\"recording\""), "{first}");
    let pid = Pid::from_raw(child.id() as i32);
    kill(pid, Signal::SIGINT).unwrap();
    for _ in 0..100 {
        if dir.path().join("stopping").exists() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    kill(pid, Signal::SIGINT).unwrap();
    let rest = events.collect::<Result<Vec<_>, _>>().unwrap();
    assert_eq!(child.wait().unwrap().code(), Some(130));
    assert!(rest.last().unwrap().contains("\"cancelled\""));
    assert!(!dir.path().join("cache").exists());
    wav(dir.path(), "mic.wav", b'0');
    wav(dir.path(), "system.wav", b' ');
    check_stopped(dir.path());
}

#[test]
fn lost_playback_stops_both_and_finalizes_partial_audio_without_inference() {
    let dir = tempfile::tempdir().unwrap();
    let out = record(dir.path()).env("FAIL", "202").output().unwrap();
    let events = progress(&out);
    assert_eq!(events.last().unwrap()["event"], "error");
    assert!(
        events.last().unwrap()["message"]
            .as_str()
            .unwrap()
            .contains("system stream ended")
    );
    assert!(!dir.path().join("cache").exists());
    wav(dir.path(), "mic.wav", b'0');
    wav(dir.path(), "system.wav", b' ');
    check_stopped(dir.path());
}

#[test]
fn never_falls_back_to_monitor_for_mic_or_overwrites_a_prior_track() {
    let dir = tempfile::tempdir().unwrap();
    let mut cmd = record(dir.path());
    let out = cmd.args(["--mic", "output"]).output().unwrap();
    assert!(
        progress(&out)[0]["message"]
            .as_str()
            .unwrap()
            .contains("Audio/Source")
    );
    assert!(!dir.path().join("101.pid").exists());
    let meeting = dir.path().join("meeting");
    fs::create_dir(&meeting).unwrap();
    let path = meeting.join("system.wav");
    fs::write(&path, "original").unwrap();
    let out = record(dir.path()).output().unwrap();
    assert_eq!(progress(&out)[0]["event"], "error");
    assert_eq!(fs::read_to_string(path).unwrap(), "original");
    assert!(!meeting.join("mic.wav").exists());
    assert!(!dir.path().join("101.pid").exists());
}
