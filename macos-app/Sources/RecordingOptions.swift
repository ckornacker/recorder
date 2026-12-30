import Foundation

struct RecordingOptions {
    let profile: String
    let transcript, summary: Bool
    let flags: [String]
}

extension UserDefaults {
    func registerRecorderDefaults() {
        register(defaults: [
            "asr-model": "profile", "summary-model": "profile",
            "language": "auto", "summary-language": "auto",
            "export-transcript": true, "export-summary": true,
        ])
    }

    func recordingOptions() -> RecordingOptions {
        let transcript = bool(forKey: "export-transcript")
        let summary = bool(forKey: "export-summary")
        let audioOnly = !transcript && !summary
        let echo = !audioOnly && bool(forKey: "echo-cancellation")
        let shared = bool(forKey: "shared-mic")
        var flags: [String] = []
        if !transcript { flags.append("--no-transcript") }
        if !summary { flags.append("--no-summary") }
        if echo { flags.append("--echo-cancellation") }
        if audioOnly || echo || bool(forKey: "keep-audio") { flags.append("--keep-audio") }
        if bool(forKey: "offline") { flags.append("--offline") }
        if shared { flags.append("--shared-mic") }

        for key in ["mic", "sink", "mic-name", "language", "summary-language", "asr-model", "summary-model"] {
            if key == "mic-name" && shared { continue }
            let value = (string(forKey: key) ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
            if value.isEmpty || (key.hasSuffix("-model") && value == "profile") { continue }
            flags.append("--\(key)=\(value)")
        }
        let profile = string(forKey: "profile") ?? "lightweight"
        return RecordingOptions(profile: profile, transcript: transcript, summary: summary, flags: flags)
    }
}

func outputRoot(_ path: String) -> URL {
    path.hasPrefix("/") ? URL(filePath: path, directoryHint: .isDirectory) : .homeDirectory.appending(path: "Recorder")
}
