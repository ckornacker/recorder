import Foundation

struct Event: Decodable {
    let event: String
    let track, path, transcript, summary, message: String?
    let bytes, part, total: Int?
}

@MainActor
final class RecorderJob {
    enum Phase {
        case starting, recording, stopping, processing, saving, cancelling, complete, cancelled, failed
    }

    let directory: URL
    private let options: RecordingOptions
    private(set) var phase = Phase.starting
    private(set) var warning: String?
    private(set) var error: String?
    private(set) var hasTranscript = false
    private(set) var hasSummary = false

    private let process = Process()
    private let output = Pipe()
    private var input: FileHandle?
    private var recorded = false
    private var complete = false
    private var cancelled = false

    init(executable: URL, directory: URL, options: RecordingOptions) {
        self.directory = directory
        self.options = options
        let pipe = Pipe()
        input = pipe.fileHandleForWriting
        process.executableURL = executable
        process.arguments = ["--record", "--json", "--stop-on-eof", "--profile", options.profile,
                             "--output-dir", directory.path] + options.flags
        var environment = ProcessInfo.processInfo.environment
        environment["RECORDER_DISCLAIMED"] = "1"
        process.environment = environment
        process.standardInput = pipe
        process.standardOutput = output
        process.standardError = FileHandle.nullDevice
    }

    func stop() {
        guard phase == .starting || phase == .recording else { return }
        phase = .stopping
        closeInput()
    }

    private func closeInput() {
        do {
            try input?.close()
        } catch {
            if process.isRunning { process.interrupt() }
        }
        input = nil
    }

    func cancelProcessing() {
        guard phase == .processing else { return }
        phase = .cancelling
        if process.isRunning { process.interrupt() }
    }

    func run(changed: (Event) -> Void) async throws {
        try await Task.detached { [process] in try process.run() }.value
        let decoder = JSONDecoder()
        do {
            for try await line in output.fileHandleForReading.bytes.lines {
                if error != nil { continue }
                guard let event = try? decoder.decode(Event.self, from: Data(line.utf8)) else {
                    unreadableProgress()
                    continue
                }
                handle(event)
                changed(event)
            }
        } catch {
            unreadableProgress()
            try? output.fileHandleForReading.close()
        }
        closeInput()

        // A fast exit can leave the last events queued in the pipe.
        let status = await withCheckedContinuation { done in
            process.terminationHandler = { done.resume(returning: $0.terminationStatus) }
        }
        if cancelled && error == nil {
            phase = .cancelled
        } else if status == 0 && complete && error == nil {
            phase = .complete
        } else {
            phase = .failed
            error = error ?? "Recorder exited before finishing. Check the CLI installation."
        }
    }

    private func unreadableProgress() {
        error = "Could not read the recorder’s progress."
        closeInput()
        if process.isRunning { process.interrupt() }
    }

    private func handle(_ event: Event) {
        let transcript = directory.appending(path: "transcript.md").path
        let summary = directory.appending(path: "summary.md").path
        switch event.event {
        case "recording":
            if phase == .starting { phase = .recording }
        case "recorded":
            recorded = true
            phase = options.transcript || options.summary ? .processing : .saving
        case "warning": warning = event.message
        case "error": error = event.message ?? "Recorder failed."
        case "cancelled": cancelled = true
        case "transcript":
            hasTranscript = event.path == transcript
        case "complete":
            hasTranscript = hasTranscript || event.transcript == transcript
            hasSummary = event.summary == summary
            complete = recorded && event.transcript == (options.transcript ? transcript : nil)
                && event.summary == (options.summary ? summary : nil)
        default: break
        }
    }
}
