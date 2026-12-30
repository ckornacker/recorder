use serde_json::Value;
use std::{
    collections::BTreeSet,
    fs,
    path::Path,
    process::{Command, Output},
};

fn cli(cache: &Path) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_recorder"));
    cmd.arg("--cache-dir")
        .arg(cache)
        .args(["--offline", "--json"]);
    cmd
}

fn events(out: &Output) -> Vec<Value> {
    std::str::from_utf8(&out.stdout)
        .unwrap()
        .lines()
        .map(|s| serde_json::from_str(s).unwrap())
        .collect()
}

#[test]
fn capabilities_describe_cli_choices_without_preparing_models() {
    use clap::ValueEnum;
    use recorder::{AsrModel, Language, Profile, SummaryModel};
    let tmp = tempfile::tempdir().unwrap();
    let cache = tmp.path().join("cache");
    let out = cli(&cache)
        .env("PATH", "")
        .arg("--capabilities")
        .output()
        .unwrap();
    assert!(out.status.success());
    assert!(!cache.exists());
    let info: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(info["event"], "capabilities");
    if cfg!(target_os = "linux") {
        assert_eq!(info["capture_backend"], "pipewire");
    } else if cfg!(target_os = "macos") {
        assert_eq!(info["capture_backend"], "coreaudio");
    } else {
        assert!(info["capture_backend"].is_null());
    }
    fn check_choices<T: ValueEnum>(object: &Value) {
        let keys = object.as_object().unwrap();
        assert_eq!(keys.len(), T::value_variants().len());
        for key in keys.keys() {
            assert!(T::from_str(key, false).is_ok(), "invalid CLI choice {key}");
        }
    }
    check_choices::<Profile>(&info["profiles"]);
    check_choices::<AsrModel>(&info["asr_models"]);
    check_choices::<SummaryModel>(&info["summary_models"]);
    let languages = info["languages"].as_object().unwrap();
    assert_eq!(languages.len(), Language::value_variants().len() - 1);
    for code in languages.keys() {
        assert!(Language::from_str(code, false).is_ok());
    }
    assert_eq!(languages["pt"], "Portuguese");
    assert_eq!(
        info["summary_models"]["qwen4-35b-a3b"],
        "Qwen4 35B-A3B · Q4_K_M"
    );
    assert_eq!(info["profiles"]["lightweight"]["asr"], "cohere2-nano");
    assert_eq!(info["profiles"]["recommended"]["asr"], "cohere2");
    assert_eq!(info["profiles"]["high-accuracy"]["asr"], "cohere2-f16");
    for (name, writer, reviewer, bytes) in [
        ("lightweight", "qwen3.5-4b", None, 3_341_615_520_u64),
        (
            "recommended",
            "gemma4-e4b",
            Some("qwen3.5-9b"),
            13_059_731_456,
        ),
        (
            "high-accuracy",
            "qwen4-35b-a3b",
            Some("qwen4-35b-a3b"),
            39_595_607_008,
        ),
    ] {
        let profile = &info["profiles"][name];
        assert_eq!(profile["summary"], writer);
        assert_eq!(profile.get("reviewer"), Some(&serde_json::json!(reviewer)));
        assert_eq!(profile["bytes"], bytes);
        assert!(info["asr_models"][profile["asr"].as_str().unwrap()].is_string());
        assert!(info["summary_models"][profile["summary"].as_str().unwrap()].is_string());
    }
}

#[test]
fn gnome_settings_offer_exactly_the_cli_choices() {
    use clap::ValueEnum;
    use recorder::{AsrModel, Language, Profile, SummaryModel};
    fn names<T: ValueEnum>() -> BTreeSet<String> {
        T::value_variants()
            .iter()
            .filter_map(|value| Some(value.to_possible_value()?.get_name().to_owned()))
            .collect()
    }
    let with_default = |mut names: BTreeSet<String>| {
        names.insert("profile".into());
        names
    };
    let schema = include_str!(
        "../gnome-extension/schemas/org.gnome.shell.extensions.meeting-recorder.gschema.xml"
    );
    for (key, expected) in [
        ("profile", names::<Profile>()),
        ("asr-model", with_default(names::<AsrModel>())),
        ("summary-model", with_default(names::<SummaryModel>())),
        ("language", names::<Language>()),
        ("summary-language", names::<Language>()),
    ] {
        let (_, rest) = schema.split_once(&format!("<key name=\"{key}\"")).unwrap();
        let choices: BTreeSet<_> = rest
            .split_once("</key>")
            .unwrap()
            .0
            .split("<choice value=\"")
            .skip(1)
            .map(|choice| choice.split_once('"').unwrap().0.to_owned())
            .collect();
        assert_eq!(choices, expected, "{key}");
    }
}

#[test]
fn profiles_have_machine_readable_errors_and_never_download_offline() {
    let tmp = tempfile::tempdir().unwrap();
    for p in ["lightweight", "recommended", "high-accuracy"] {
        let out = cli(tmp.path())
            .args(["--prepare", "-p", p])
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(1));
        let progress = events(&out);
        assert_eq!(progress[0]["profile"], p);
        assert_eq!(progress.last().unwrap()["event"], "error");
        assert!(progress.iter().all(|e| e["event"] != "download"));
    }
}

#[test]
fn only_the_terminal_shows_the_output_of_a_failed_tool() {
    let tmp = tempfile::tempdir().unwrap();
    let audio = tmp.path().join("meeting.mp3");
    fs::write(&audio, "not a WAV file").unwrap();
    let run = |json: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_recorder"))
            .env(
                "PATH",
                concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/ffmpeg"),
            )
            .current_dir(tmp.path())
            .args(["--offline", "--cache-dir", "cache"])
            .args(json)
            .arg(&audio)
            .output()
            .unwrap()
    };
    let out = run(&["--json"]);
    assert_eq!(out.status.code(), Some(1));
    let message = events(&out).pop().unwrap()["message"].to_string();
    assert!(message.contains("ffmpeg failed"), "{message}");
    let everything = [out.stdout, out.stderr].concat();
    assert!(!String::from_utf8_lossy(&everything).contains("secret plan"));

    let out = run(&[]);
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stderr).contains("secret plan"));
}

#[test]
fn refuses_to_overwrite_a_prior_meeting() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("summary.md");
    fs::write(&path, "keep me").unwrap();
    let out = cli(tmp.path())
        .arg(&path)
        .arg("-o")
        .arg(tmp.path())
        .output()
        .unwrap();
    assert!(!out.status.success());
    assert!(
        events(&out)[0]["message"]
            .as_str()
            .unwrap()
            .contains("already exists")
    );
    assert_eq!(fs::read_to_string(path).unwrap(), "keep me");
}

#[cfg(target_os = "macos")]
#[test]
fn unknown_microphone_fails_before_creating_recordings() {
    let tmp = tempfile::tempdir().unwrap();
    let output = tmp.path().join("meeting");
    let out = cli(tmp.path())
        .args(["--record", "--mic", "recorder-nonexistent-mic", "-o"])
        .arg(&output)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    let progress = events(&out);
    assert_eq!(progress[0]["event"], "error");
    assert!(
        progress[0]["message"]
            .as_str()
            .unwrap()
            .contains("recorder-nonexistent-mic"),
        "{progress:?}"
    );
    assert!(!output.exists());
}

#[test]
fn recording_modes_cannot_be_combined_accidentally() {
    for args in [
        &["--record", "input.wav"][..],
        &["--prepare", "--record"],
        &["--prepare", "--keep-audio"],
        &["--record", "--system-audio", "other.wav"],
        &["--record", "--duration", "0"],
        &["--duration", "4", "input.wav"],
        &["--mic", "default", "input.wav"],
        &["--mic-name", "Lea", "input.wav"],
        &["--shared-mic", "input.wav"],
        &["--shared-mic", "--record", "--mic-name", "Lea"],
        &["--shared-mic", "--prepare"],
        &["--echo-cancellation", "input.wav"],
        &["--echo-cancellation", "--prepare"],
        &["--list-devices", "--record"],
        &["--list-devices", "--prepare"],
        &["--capabilities", "--record"],
        &["--capabilities", "--list-devices"],
        &["--no-transcript", "--no-summary", "input.wav"],
        &["--no-transcript", "--no-summary", "--prepare"],
    ] {
        let out = cli(Path::new("."))
            .env("PATH", "")
            .args(args)
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(2), "{args:?}");
    }
}

#[test]
fn rejects_invalid_profiles_and_speakers() {
    for args in [
        ["--profile", "high"],
        ["--asr-model", "other"],
        ["--summary-model", "other"],
        ["--speaker", "0=A"],
        ["--speaker", "9=A"],
        ["--speaker", "1="],
    ] {
        assert_eq!(
            cli(Path::new("."))
                .arg("unused")
                .args(args)
                .output()
                .unwrap()
                .status
                .code(),
            Some(2)
        );
    }
}

#[test]
fn shared_mic_accepts_speaker_numbers_up_to_sixteen() {
    let tmp = tempfile::tempdir().unwrap();
    for (speaker, code) in [("0=A", 2), ("9=A", 1), ("16=A", 1), ("17=A", 2)] {
        let out = cli(tmp.path())
            .current_dir(tmp.path())
            .args(["mic.wav", "--system-audio", "system.wav", "--shared-mic"])
            .args(["--speaker", speaker])
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(code), "{speaker}");
    }
}

#[test]
#[ignore = "requires RECORDER_TEST_CACHE and RECORDER_TEST_AUDIO, runs the lightweight profile offline"]
fn offline_meeting() {
    let tmp = tempfile::tempdir().unwrap();
    let cache = std::env::var_os("RECORDER_TEST_CACHE").unwrap();
    let audio = std::env::var_os("RECORDER_TEST_AUDIO").unwrap();
    let out = cli(Path::new(&cache))
        .args(["--profile", "lightweight", "--speaker", "1=Lea"])
        .arg(audio)
        .arg("-o")
        .arg(tmp.path())
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stdout)
    );
    let progress = events(&out);
    assert_eq!(progress.last().unwrap()["event"], "complete");
    assert!(progress.iter().all(|e| e["event"] != "download"));
    let saved = progress
        .iter()
        .position(|e| e["event"] == "transcript")
        .unwrap();
    assert!(
        progress[saved + 1..].iter().any(|e| {
            e["event"] == "verifying" && e["file"].as_str().unwrap().starts_with("llama-")
        }),
        "the transcript must be saved before checking the summary runtime"
    );
    let transcript = fs::read_to_string(tmp.path().join("transcript.md")).unwrap();
    let notes = fs::read_to_string(tmp.path().join("summary.md")).unwrap();
    assert!(transcript.contains("Lea") && transcript.contains("id=\"t001\""));
    assert!(notes.contains("transcript.md#t"));
    for target in notes.split("transcript.md#").skip(1) {
        let id = target.split_once(')').unwrap().0;
        assert!(transcript.contains(&format!("id=\"{id}\"")));
    }
}
