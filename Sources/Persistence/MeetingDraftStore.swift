import Foundation
import MeetingTranscription
import Synchronization

/// One recoverable meeting per app. The directory is excluded before even a temporary file can contain text.
/// Reads and erasure wait behind submitted writes, so no delayed save can undo Clear or an opt-out.
public final class MeetingDraftStore: Sendable {
    private let queue = DispatchQueue(label: "sorello.meeting.draft", qos: .utility)
    /// Notify once per run of failed writes. Clearing or a successful retry withdraws a pending warning.
    private let warning = Mutex<Task<Void, Never>?>(nil)
    private let directory: URL
    private var file: URL { directory.appendingPathComponent("draft.json") }

    public init(paths: AppPaths) {
        directory = paths.root.appendingPathComponent("MeetingRecovery.noindex", isDirectory: true)
    }

    public func read() throws -> MeetingDraft? {
        try queue.sync {
            guard !StoredFile.isConfirmedMissing(directory) else { return nil }
            for url in try FileManager.default.contentsOfDirectory(at: directory, includingPropertiesForKeys: nil)
                where StoredFile.isTemporary(url.lastPathComponent) {
                try FileManager.default.removeItem(at: url)
            }
            switch StoredFile.readVersioned(MeetingDraft.self, from: file, version: 1) {
            case .missing: return nil
            case .value(let draft) where draft.isValid: return draft
            case .inaccessible: throw CocoaError(.fileReadNoPermission)
            default: throw CocoaError(.fileReadCorruptFile)
            }
        }
    }

    public func write(_ meeting: Meeting, failed: @escaping @MainActor @Sendable () -> Void) {
        queue.async { [self] in
            guard let draft = MeetingDraft(meeting) else { return }
            do {
                var folder = directory
                try StoredFile.ensurePrivateDirectory(folder)
                var values = URLResourceValues()
                values.isExcludedFromBackup = true
                try folder.setResourceValues(values)
                try StoredFile.writeVersioned(draft, to: file)
                withdrawWarning()
            } catch {
                warning.withLock { pending in
                    guard pending == nil else { return }
                    pending = Task { @MainActor in
                        if !Task.isCancelled { failed() }
                    }
                }
            }
        }
    }

    private func withdrawWarning() {
        warning.withLock { pending in
            pending?.cancel()
            pending = nil
        }
    }

    /// A noninteractive shutdown gives already submitted writes a chance to complete.
    public func flush() async {
        await withCheckedContinuation { done in queue.async { done.resume() } }
    }

    public func remove() throws {
        try queue.sync {
            withdrawWarning()
            guard !StoredFile.isConfirmedMissing(directory) else { return }
            try FileManager.default.removeItem(at: directory)
        }
    }
}
