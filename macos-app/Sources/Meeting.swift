import AppKit

struct Meeting {
    let date: Date
    let directory: URL
    let exists: Bool
    let transcript, summary: URL?

    private static let name: DateFormatter = {
        let format = DateFormatter()
        format.locale = Locale(identifier: "en_US_POSIX")
        format.calendar = Calendar(identifier: .gregorian)
        format.dateFormat = "yyyy-MM-dd HH.mm.ss'.recording'"
        return format
    }()

    static func newDirectory(in root: URL) -> URL {
        root.appending(path: name.string(from: .now))
    }

    init?(path: String) async {
        let folder = URL(filePath: path, directoryHint: .isDirectory)
        guard path.hasPrefix("/"), let date = Self.name.date(from: folder.lastPathComponent),
              Self.name.string(from: date) == folder.lastPathComponent else { return nil }

        func type(_ url: URL) -> FileAttributeType? {
            let attributes = try? FileManager.default.attributesOfItem(atPath: url.path)
            return attributes?[.type] as? FileAttributeType
        }

        self.date = date
        directory = folder
        exists = type(folder) == .typeDirectory
        let text = folder.appending(path: "transcript.md")
        let notes = folder.appending(path: "summary.md")
        transcript = exists && type(text) == .typeRegular ? text : nil
        summary = exists && type(notes) == .typeRegular ? notes : nil
    }

    @MainActor func open(_ file: URL? = nil) {
        if let file {
            NSWorkspace.shared.open(file, configuration: .init(), completionHandler: nil)
        } else if exists {
            NSWorkspace.shared.activateFileViewerSelecting([directory])
        }
    }
}
