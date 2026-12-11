import AppKit
import UniformTypeIdentifiers

/// The system's open and save panels for the Transcribe screen, each shown as a sheet on the main window
/// (ARCHITECTURE.md, section 8, "Windows"). A window that already has a sheet gets no second one.
@MainActor
struct TranscribePanels {
    /// The main window, once it has been made.
    let window: () -> NSWindow?

    /// The file picker, offering audio and video files, one at a time. `chosen` hears the file, if one is chosen.
    func chooseFile(_ chosen: @escaping @MainActor (URL) -> Void) {
        guard let window = window(), window.attachedSheet == nil else { return }
        let panel = NSOpenPanel()
        panel.allowedContentTypes = [.audio, .audiovisualContent]
        panel.allowsMultipleSelection = false
        panel.canChooseDirectories = false
        panel.canChooseFiles = true
        panel.beginSheetModal(for: window) { response in
            guard response == .OK, let file = panel.url else { return }
            MainActor.assumeIsolated { chosen(file) }
        }
    }

    /// The save panel, offering `name`, and then `text` written where the user chose, as plain UTF-8 text. If it
    /// cannot be written, a sheet says so; it never names the file or quotes the text.
    func save(_ text: String, name: String, completed: @escaping @MainActor (Bool) -> Void) {
        guard let window = window(), window.attachedSheet == nil else { return completed(false) }
        let panel = savePanel(name)
        panel.beginSheetModal(for: window) { response in
            MainActor.assumeIsolated {
                completed(response == .OK && write(text, to: panel.url, presentingOn: window))
            }
        }
    }

    /// At launch and quit the app may have no window to host a sheet.
    func saveModal(_ text: String, name: String) -> Bool {
        NSApp.activate()
        let panel = savePanel(name)
        return panel.runModal() == .OK && write(text, to: panel.url)
    }

    private func savePanel(_ name: String) -> NSSavePanel {
        let panel = NSSavePanel()
        panel.allowedContentTypes = [.plainText]
        panel.nameFieldStringValue = name
        panel.canCreateDirectories = true
        panel.isExtensionHidden = false
        return panel
    }

    private func write(_ text: String, to destination: URL?, presentingOn window: NSWindow? = nil) -> Bool {
        guard let destination else { return false }
        do {
            try Data(text.utf8).write(to: destination, options: .atomic)
            return true
        } catch {
            let alert = NSAlert()
            alert.messageText = String(localized: "The text couldn’t be saved")
            alert.informativeText = String(localized: "Choose another place, or check there is room on the disk.")
            if let window {
                alert.beginSheetModal(for: window)
            } else {
                NSApp.activate()
                alert.runModal()
            }
            return false
        }
    }
}
