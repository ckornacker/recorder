import ServiceManagement
import SwiftUI

@MainActor
func choice(_ title: String, _ value: Binding<String>, _ items: [(String, String)]) -> some View {
    Picker(title, selection: value) {
        ForEach(items, id: \.0) { id, label in Text(label).tag(id) }
        if !items.contains(where: { $0.0 == value.wrappedValue }) {
            Text("Unavailable · \(value.wrappedValue)").tag(value.wrappedValue)
        }
    }
}

struct RecorderSettings: View {
    let catalog: Catalog?
    @Binding var profile: String
    @Binding var offline: Bool
    @AppStorage("export-transcript") private var transcript = true
    @AppStorage("export-summary") private var summary = true
    @AppStorage("summary-language") private var summaryLanguage = "auto"
    @AppStorage("output-directory") private var directory = ""
    @AppStorage("keep-audio") private var keep = false
    @AppStorage("mic") private var mic = ""
    @AppStorage("sink") private var sink = ""
    @AppStorage("language") private var language = "auto"
    @AppStorage("echo-cancellation") private var echo = false
    @AppStorage("shared-mic") private var shared = false
    @AppStorage("mic-name") private var name = ""
    @AppStorage("asr-model") private var asrModel = "profile"
    @AppStorage("summary-model") private var summaryModel = "profile"

    @Environment(\.appearsActive) private var active
    @State private var login = SMAppService.Status.notRegistered
    @State private var loginError: String?
    @State private var choosingFolder = false
    @State private var devices: Devices?
    @State private var deviceMessage: String?

    private var audioOnly: Bool { !transcript && !summary }
    private var languages: [(String, String)] {
        catalog?.languages.sorted { $0.value < $1.value } ?? []
    }

    var body: some View {
        TabView {
            Tab("General", systemImage: "gearshape") { general.fixedSize(horizontal: false, vertical: true) }
            Tab("Recording", systemImage: "mic") { recording.fixedSize(horizontal: false, vertical: true) }
            Tab("Models", systemImage: "cpu") { models.fixedSize(horizontal: false, vertical: true) }
        }
        .formStyle(.grouped)
        .frame(width: 500)
    }

    private var general: some View {
        Form {
            Section {
                Toggle("Open at login", isOn: Binding(get: { login == .enabled }, set: { setLogin($0) }))
                if let loginError { Text(loginError) }
                if login == .requiresApproval {
                    Button("Allow in System Settings…") { SMAppService.openSystemSettingsLoginItems() }
                }
            }

            Section("Markdown") {
                Toggle("Transcript", isOn: $transcript)
                Toggle("Summary", isOn: $summary)
                choice("Summary language", $summaryLanguage, [("auto", "Follow the meeting")] + languages)
                    .disabled(!summary)
            }

            Section("Storage") {
                LabeledContent {
                    Button("Choose…") { choosingFolder = true }
                } label: {
                    Text("Recordings folder")
                    Text((outputRoot(directory).path as NSString).abbreviatingWithTildeInPath)
                        .lineLimit(1).truncationMode(.middle)
                }
                .fileImporter(isPresented: $choosingFolder, allowedContentTypes: [.folder]) { result in
                    if let folder = try? result.get() { directory = folder.path }
                }
                Toggle(isOn: audioOnly || echo ? .constant(true) : $keep) {
                    Text("Keep audio recordings")
                    if audioOnly {
                        Text("Audio only. Both WAV files are kept and no models run.")
                    } else if echo {
                        Text("Echo cancellation keeps both original WAV files.")
                    } else {
                        Text("Both WAV files are always kept if processing fails.")
                    }
                }
                .disabled(audioOnly || echo)
            }
        }
        .onChange(of: active, initial: true) {
            login = SMAppService.mainApp.status
        }
    }

    private func setLogin(_ enabled: Bool) {
        let service = SMAppService.mainApp
        do {
            if enabled { try service.register() } else { try service.unregister() }
            loginError = nil
        } catch {
            loginError = error.localizedDescription
        }
        login = service.status
    }

    private var recording: some View {
        Form {
            Section("Audio Sources") {
                choice("Microphone", $mic, [("", "System default")] + (devices?.choices("mic") ?? []))
                choice("System audio output", $sink, [("", "All outputs")] + (devices?.choices("sink") ?? []))
                if let deviceMessage { Text(deviceMessage) }
            }
            Section("Speech") {
                choice("Spoken language", $language, [("auto", "Detect automatically")] + languages)
                Toggle(isOn: $echo) {
                    Text("Echo cancellation")
                    Text("Quiet replies can be lost. Both original recordings are kept.")
                }
                Toggle(isOn: $shared) {
                    Text("Shared microphone")
                    Text("Identify several people speaking into the microphone.")
                }
                TextField("Your name in the transcript", text: $name, prompt: Text("Optional"))
                    .disabled(shared)
            }
        }
        .task {
            do {
                let result: Devices = try await query("--list-devices")
                devices = result
                deviceMessage = result.devices.isEmpty ? "No Core Audio devices found." : nil
            } catch {
                deviceMessage = "Could not load Core Audio devices."
            }
        }
    }

    private var models: some View {
        Form {
            Section {
                choice("Profile", $profile, catalog?.choices ?? [])
                Toggle(isOn: $offline) {
                    Text("Offline only")
                    Text("Only use models and runtimes already on this Mac.")
                }
            }
            Section("Individual Models") {
                if let catalog {
                    let preset = catalog.profiles[profile]
                    choice("Transcription", $asrModel, modelChoices(catalog.asrModels, preset?.asr))
                    choice("Summary", $summaryModel, modelChoices(catalog.summaryModels, preset?.summary))
                        .disabled(!summary)
                } else {
                    Text("Could not load models. Reinstall Recorder to update the local CLI.")
                }
            }
        }
        .disabled(audioOnly)
    }

    private func modelChoices(_ models: [String: String], _ preset: String?) -> [(String, String)] {
        let label = preset.flatMap { models[$0] }.map { "Profile default · " + $0 } ?? "Profile default"
        return [("profile", label)] + models.sorted { $0.value < $1.value }
    }
}
