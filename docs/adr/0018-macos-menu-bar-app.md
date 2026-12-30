# 0018. Run the bundled CLI from a macOS menu bar app

**Accepted**

## Context

Mac users need to start and stop meetings without a terminal. They need
to recognize the app in both [audio permission prompts](0017-macos-capture.md).
Quitting the app should leave the CLI free to finish the meeting.

## Decision

Use SwiftUI’s standard [`MenuBarExtra` and `Settings` scenes](../../macos-app/Sources/RecorderApp.swift).
Leave appearance, window management and keyboard shortcuts to the system.
Share settings through `@AppStorage`. The [app model](../../macos-app/Sources/RecorderModel.swift)
snapshots UserDefaults at Start.

Bundle the CLI so both update together. Use the same [JSONL interface](../integration.md)
as the GNOME extension. Read model and language choices from the CLI.

Declare both usage descriptions in the [app bundle](../../macos-app/Info.plist).
Pass `RECORDER_DISCLAIMED=1` to the [recording process](../../macos-app/Sources/RecorderJob.swift)
so macOS attributes capture to the app. Keep stdin open during capture.
Stop closes the pipe. Quitting closes it when the app exits. Cancel Processing
sends SIGINT.

Default to `~/Recorder`. Documents can sync to iCloud and may require another
permission. Save the last meeting path when capture starts and check for
exports when the menu opens. Ask about notifications when the first recording
ends. Each notification identifies its own meeting so a click still opens
the right result after another recording.

## Consequences

The app shares the [local pipeline](0001-local-processing.md) without a
service or a Swift binding to Rust. It prevents idle sleep during a job.
Locking the screen leaves capture running. After quitting, reopen the app
to find exports from the background process. Ad hoc signing means macOS
can ask for access again after updates.
