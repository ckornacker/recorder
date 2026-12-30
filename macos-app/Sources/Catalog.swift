import Foundation

let recorder = Bundle.main.bundleURL.appending(path: "Contents/Helpers/recorder")

func query<T: Decodable & Sendable>(_ option: String) async throws -> T {
    try await Task.detached {
        let process = Process()
        let pipe = Pipe()
        process.executableURL = recorder
        process.arguments = [option, "--json"]
        process.standardOutput = pipe
        process.standardError = FileHandle.nullDevice
        try process.run()
        let data = try pipe.fileHandleForReading.readToEnd()
        process.waitUntilExit()
        guard process.terminationStatus == 0, let data else { throw CocoaError(.fileReadUnknown) }
        let decoder = JSONDecoder()
        decoder.keyDecodingStrategy = .convertFromSnakeCase
        return try decoder.decode(T.self, from: data)
    }.value
}

struct Catalog: Decodable {
    struct Profile: Decodable {
        let title, asr, summary: String
        let bytes: Int64

        var label: String { "\(title) · \(bytes.formatted(.byteCount(style: .file, allowedUnits: .gb)))" }
    }

    let profiles: [String: Profile]
    let languages, asrModels, summaryModels: [String: String]

    var choices: [(String, String)] {
        profiles.sorted { $0.value.bytes < $1.value.bytes }.map { ($0.key, $0.value.label) }
    }
}

struct Devices: Decodable {
    struct Device: Decodable {
        let kind, name, description: String
        let serial: UInt64
    }

    let devices: [Device]

    func choices(_ kind: String) -> [(String, String)] {
        let nodes = devices.filter { $0.kind == kind }
        return nodes.map { device in
            let duplicate = nodes.contains { $0.name != device.name && $0.description == device.description }
            let label = duplicate ? "\(device.description) · \(device.serial)" : device.description
            return (device.name, label)
        }
    }
}
