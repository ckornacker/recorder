import SwiftUI
import UserNotifications

@main
struct RecorderApp: App {
    @NSApplicationDelegateAdaptor(NotificationDelegate.self) private var delegate
    @State private var model = RecorderModel()
    @AppStorage("profile") private var profile = "lightweight"
    @AppStorage("offline") private var offline = false

    var body: some Scene {
        MenuBarExtra {
            if let status = model.status { Text(status) }
            Button(model.action, action: model.activate)
                .disabled([.stopping, .saving, .cancelling].contains(model.phase))

            choice("Profile", $profile, model.catalog?.choices ?? [])
                .disabled(model.catalog == nil)
            Toggle("Offline Only", isOn: $offline)

            if let meeting = model.lastMeeting {
                Section(meeting.date.formatted(date: .abbreviated, time: .shortened)) {
                    Button("Open Transcript") { meeting.open(meeting.transcript) }
                        .disabled(meeting.transcript == nil)
                    Button("Open Summary") { meeting.open(meeting.summary) }
                        .disabled(meeting.summary == nil)
                    Button("Show in Finder") { meeting.open() }
                        .disabled(!meeting.exists)
                }
            } else {
                Divider()
            }
            SettingsLink()
            Button("Quit") { NSApp.terminate(nil) }.keyboardShortcut("q")
        } label: {
            // MenuBarExtra ignores accessibility modifiers and reads the image description.
            if let icon = NSImage(systemSymbolName: model.symbol,
                                  accessibilityDescription: model.status ?? "Recorder") {
                Image(nsImage: icon)
            }
            if model.phase == .recording { Text(model.elapsed) }
        }

        Settings {
            RecorderSettings(catalog: model.catalog, profile: $profile, offline: $offline)
                .onAppear { NSApp.activate() }
        }
    }
}

private final class NotificationDelegate: NSObject, NSApplicationDelegate, UNUserNotificationCenterDelegate {
    func applicationDidFinishLaunching(_ notification: Notification) {
        UNUserNotificationCenter.current().delegate = self
    }

    nonisolated func userNotificationCenter(_ center: UNUserNotificationCenter,
                                            willPresent notification: UNNotification) async -> UNNotificationPresentationOptions {
        [.banner, .list]
    }

    nonisolated func userNotificationCenter(_ center: UNUserNotificationCenter,
                                            didReceive response: UNNotificationResponse) async {
        guard response.actionIdentifier == UNNotificationDefaultActionIdentifier,
              let path = response.notification.request.content.userInfo["directory"] as? String,
              let meeting = await Meeting(path: path) else { return }
        await meeting.open(meeting.summary ?? meeting.transcript)
    }
}
