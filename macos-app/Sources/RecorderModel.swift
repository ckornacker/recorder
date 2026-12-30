import AppKit
import Observation
import UserNotifications

@MainActor
@Observable
final class RecorderModel {
    private let defaults = UserDefaults.standard
    private var job: RecorderJob?
    private var message: String?
    private var authorization: Task<Void, Never>?
    private(set) var catalog: Catalog?
    private(set) var lastMeeting: Meeting?
    private(set) var phase: RecorderJob.Phase?
    private(set) var elapsed = ""

    init() {
        defaults.registerRecorderDefaults()
        Task { catalog = try? await query("--capabilities") }
        Task {
            await refreshMeeting()
            for await _ in NotificationCenter.default.notifications(named: NSMenu.didBeginTrackingNotification) {
                await refreshMeeting()
            }
        }
    }

    private func refreshMeeting() async {
        guard let path = defaults.string(forKey: "last-meeting") else { return }
        let meeting = await Meeting(path: path)
        if path == defaults.string(forKey: "last-meeting") { lastMeeting = meeting }
    }

    var symbol: String {
        switch phase {
        case nil: "mic"
        case .starting, .stopping: "record.circle"
        case .recording: "record.circle.fill"
        default: "waveform"
        }
    }

    var action: String {
        switch phase {
        case nil: "Start Recording"
        case .processing, .cancelling: "Cancel Processing"
        default: "Stop Recording"
        }
    }

    var status: String? {
        switch phase {
        case .starting: "Starting…"
        case .recording: "Recording"
        case .stopping: "Stopping…"
        case .saving: "Saving audio…"
        case .cancelling: "Cancelling…"
        default: message
        }
    }

    func activate() {
        if let job {
            if phase == .processing { job.cancelProcessing() } else { job.stop() }
            phase = job.phase
            return
        }

        let root = outputRoot(defaults.string(forKey: "output-directory") ?? "")
        let next = RecorderJob(executable: recorder, directory: Meeting.newDirectory(in: root),
                               options: defaults.recordingOptions())
        job = next
        phase = next.phase
        Task { await run(next) }
    }

    private func run(_ job: RecorderJob) async {
        let info = ProcessInfo.processInfo
        let activity = info.beginActivity(options: .userInitiated, reason: "Recording and processing a meeting")
        defer { info.endActivity(activity) }
        do {
            try await job.run { progress($0, job) }
            // A menu grows to fit its longest item. The notification has the full error.
            message = job.error.map { $0.count > 120 ? $0.prefix(120) + "…" : $0 } ?? job.outcome
            notify(job)
        } catch {
            message = "Could not start Recorder. \(error.localizedDescription)"
        }
        self.job = nil
        phase = nil
        await refreshMeeting()
    }

    private func progress(_ event: Event, _ job: RecorderJob) {
        phase = job.phase
        switch event.event {
        case "recording":
            defaults.set(job.directory.path, forKey: "last-meeting")
            Task { try await tick(job) }
            Task { await refreshMeeting() }
        case "recorded":
            message = "Preparing audio…"
            if authorization == nil {
                authorization = Task {
                    _ = try? await UNUserNotificationCenter.current().requestAuthorization(options: .alert)
                }
            }
        case "cancelling_echo": message = "Cancelling microphone echo…"
        case "preparing", "verifying": message = "Checking models…"
        case "download":
            if let bytes = event.bytes, let total = event.total, total > 0 {
                let percent = (Double(bytes) / Double(total)).formatted(
                    .percent.precision(.fractionLength(0)).rounded(rule: .down)
                )
                message = "Downloading models · \(percent)"
            }
        case "transcribing": message = "Transcribing microphone and system audio…"
        case "diarizing": message = "Identifying speakers…"
        case "transcript":
            message = "Transcript saved"
            Task { await refreshMeeting() }
        case "summarizing":
            if let part = event.part, let total = event.total, total > 1 {
                message = "Writing summary · \(part) of \(total)"
            } else {
                message = "Writing summary…"
            }
        default: break
        }
    }

    // Text(date, style: .timer) redraws continuously in a MenuBarExtra label.
    private func tick(_ job: RecorderJob) async throws {
        let start = ContinuousClock.now
        while job.phase == .recording {
            let duration = Duration.seconds(start.duration(to: .now).components.seconds)
            elapsed = duration.formatted(.time(pattern: duration < .seconds(3600) ? .minuteSecond : .hourMinuteSecond))
            try await Task.sleep(for: .seconds(1))
        }
    }

    private func notify(_ job: RecorderJob) {
        let content = UNMutableNotificationContent()
        content.title = job.outcome
        content.body = job.error ?? job.warning ?? ""
        content.userInfo = ["directory": job.directory.path]
        let request = UNNotificationRequest(identifier: UUID().uuidString, content: content, trigger: nil)
        Task {
            await authorization?.value
            try? await UNUserNotificationCenter.current().add(request)
        }
    }
}

private extension RecorderJob {
    var outcome: String {
        switch (phase, hasTranscript, hasSummary) {
        case (.cancelled, _, _): "Processing cancelled"
        case (.failed, true, _): "Processing failed · transcript saved"
        case (.failed, _, _): "Recorder failed"
        case (_, true, true): "Transcript and summary ready"
        case (_, true, false): "Transcript ready"
        case (_, false, true): "Summary ready"
        case (_, false, false): "Audio recording saved"
        }
    }
}
