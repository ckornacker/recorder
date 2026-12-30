import Foundation
import Testing
@testable import Recorder

private let mock = URL(filePath: #filePath).deletingLastPathComponent()
    .appending(path: "../../tests/gnome/mock-recorder").standardizedFileURL
private let options = RecordingOptions(profile: "high-accuracy", transcript: true, summary: true, flags: ["--offline"])
private let recorded = #"{"event":"recorded"}"#
private let saved = #"{"event":"complete","transcript":null,"summary":null}"#

// The shared mock gives its caller 200 ms to interrupt processing.
@Suite(.serialized, .timeLimit(.minutes(1)))
@MainActor
struct RecorderTests {
    @Test(arguments: [
        ("Demo & review 16.30", RecorderJob.Phase.complete),
        ("cancel", .cancelled), ("fail", .failed), ("malformed", .failed),
        ("unexpected", .failed), ("mismatch", .failed),
    ])
    func recording(name: String, expected: RecorderJob.Phase) async throws {
        let directory = FileManager.default.temporaryDirectory.appending(path: name)
        let job = RecorderJob(executable: mock, directory: directory, options: options)
        var stages: [Event] = []
        try await job.run { event in
            if job.phase == .recording {
                job.stop()
                job.stop()
            } else if job.phase == .processing {
                stages.append(event)
                if name == "cancel", event.event == "summarizing" { job.cancelProcessing() }
            }
        }

        #expect(job.phase == expected)
        switch name {
        case "fail", "cancel", "mismatch":
            if name == "fail" { #expect(job.error == "summary failed") }
            #expect(job.hasTranscript && !job.hasSummary)
        case "malformed":
            #expect(job.error == "Could not read the recorder’s progress.")
        case "unexpected":
            #expect(stages.isEmpty)
        default:
            #expect(job.hasTranscript && job.hasSummary)
            #expect(stages.map(\.event) == [
                "recorded", "transcribing", "transcribing", "diarizing", "transcript", "summarizing", "complete",
            ])
            #expect(stages.compactMap(\.track) == ["mic", "system"])
        }
    }

    @Test func stopDuringStartup() async throws {
        let root = URL.temporaryDirectory.appending(path: UUID().uuidString)
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: false)
        defer { try? FileManager.default.removeItem(at: root) }
        let marker = root.appending(path: "detach")
        let job = RecorderJob(executable: mock, directory: marker, options: options)
        job.stop()
        try await job.run { _ in }
        #expect(FileManager.default.fileExists(atPath: marker.path))
    }

    @Test(arguments: [
        ([recorded, saved], 0, RecorderJob.Phase.complete),
        ([recorded, saved], 1, .failed),
        ([saved], 0, .failed),
        ([recorded, #"{"event":"complete"}"#], 0, .complete),
        ([recorded, saved, #"{"event":"error","message":"write failed"}"#], 0, .failed),
        ([recorded, #"{"event":"cancelled"}"#, "invalid"], 130, .failed),
    ])
    func audioOnly(events: [String], status: Int, expected: RecorderJob.Phase) async throws {
        let child = URL.temporaryDirectory.appending(path: UUID().uuidString)
        let script = """
            #!/bin/sh
            [ "$RECORDER_DISCLAIMED" = 1 ] || exit 1
            cat <<'END'
            \(events.joined(separator: "\n"))
            END
            exit \(status)
            """
        try script.write(to: child, atomically: true, encoding: .utf8)
        defer { try? FileManager.default.removeItem(at: child) }
        try FileManager.default.setAttributes([.posixPermissions: 0o700], ofItemAtPath: child.path)
        let audio = RecordingOptions(profile: "lightweight", transcript: false, summary: false,
                                     flags: ["--no-transcript", "--no-summary", "--keep-audio"])
        let job = RecorderJob(executable: child, directory: .temporaryDirectory, options: audio)
        try await job.run { _ in
            if events.first == recorded { #expect(job.phase == .saving) }
        }
        #expect(job.phase == expected)
    }

    @Test(arguments: [
        (true, true, false, false, ["--offline", "--mic-name=Host & Guest"]),
        (false, true, true, true, ["--no-transcript", "--echo-cancellation", "--keep-audio", "--offline", "--shared-mic"]),
        (true, false, true, false, ["--no-summary", "--echo-cancellation", "--keep-audio", "--offline", "--mic-name=Host & Guest"]),
        (false, false, true, true, ["--no-transcript", "--no-summary", "--keep-audio", "--offline", "--shared-mic"]),
    ])
    func snapshot(transcript: Bool, summary: Bool, echo: Bool, shared: Bool, flags: [String]) throws {
        let suite = UUID().uuidString
        let defaults = try #require(UserDefaults(suiteName: suite))
        defer { defaults.removePersistentDomain(forName: suite) }
        defaults.registerRecorderDefaults()
        defaults.set(transcript, forKey: "export-transcript")
        defaults.set(summary, forKey: "export-summary")
        defaults.set(echo, forKey: "echo-cancellation")
        defaults.set(shared, forKey: "shared-mic")
        defaults.set(" Host & Guest ", forKey: "mic-name")
        defaults.set(true, forKey: "offline")
        defaults.set("de", forKey: "language")
        defaults.set("en", forKey: "summary-language")
        defaults.set("whisper-turbo", forKey: "asr-model")
        let options = defaults.recordingOptions()
        defaults.set(false, forKey: "offline")
        defaults.set("profile", forKey: "asr-model")

        #expect(options.transcript == transcript && options.summary == summary)
        #expect(options.flags == flags + ["--language=de", "--summary-language=en", "--asr-model=whisper-turbo"])
    }
}
