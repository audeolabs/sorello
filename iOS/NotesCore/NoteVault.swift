import CryptoKit
import Foundation

/// Why a notes call failed. Content-free.
enum NoteError: Error, Equatable {
    /// Making a vault needs a device passcode.
    case noPasscode
    case vaultExists
    case noVault
    /// The notes directory holds a vault but the key store has no secret.
    case secretMissing
    case locked
    case authenticationCancelled
    case keyStoreFailed
    /// A file could not be read, as while the iPhone is locked.
    case unavailable
    case storageFailed
    case noRecoveryCode
    case malformedRecoveryCode
    case wrongRecoveryCode
    case noSuchNote
    case noteIsRecording
    case runEnded
}

/// Why the key store failed. Content-free.
enum NoteKeyStoreError: Error, Equatable {
    case notFound
    case cancelled
    case failed
}

/// The port to where the vault secret lives (ARCHITECTURE.md, "Notes", Key store): the Keychain in the app
/// (`KeychainNoteKeyStore`), a fake in the tests.
protocol NoteKeyStore: AnyObject {
    /// Whether the iPhone has a passcode, so a secret can be kept behind it.
    var deviceHasPasscode: Bool { get }
    /// Whether a secret is stored. Never asks the user to authenticate.
    func hasSecret() -> Bool
    /// Stores `secret`, replacing any.
    func storeSecret(_ secret: Data) throws
    /// The secret, after the user authenticates with `prompt` as the reason. Blocks until they do.
    func readSecret(prompt: String) throws -> Data
    /// Deletes the secret. No secret is not an error.
    func deleteSecret() throws
}

/// The vault's states (ARCHITECTURE.md, "Notes", States).
enum NoteVaultState: Equatable {
    case noVault
    case locked
    case unlocked
    case secretMissing
}

/// The vault's state with whether a vault can be made, as `NoteVault.status()` reads them together.
struct NoteVaultStatus: Equatable {
    var state: NoteVaultState
    /// There is no vault and the iPhone has a passcode.
    var canMakeVault: Bool
}

/// A note's body, sealed in its `body` record. Part of the stored format (ARCHITECTURE.md, "Notes", Body).
struct NoteBody: Codable, Equatable {
    static let schema = 1
    var schema = NoteBody.schema
    var text: String
    var created: Date
    var modified: Date
    /// The runs merged into this body whose files may remain, so a crash between the write and their removal
    /// never merges one twice.
    var mergedRuns: [UUID]
    /// True for a pinned note, and written only for one: absent means not pinned, as in every body written before
    /// pins, and an earlier build ignores it, so the schema stays 1.
    var pinned: Bool?

    var isPinned: Bool {
        get { pinned == true }
        set { pinned = newValue ? true : nil }
    }
}

/// The vault and, while it is unlocked, the library (ARCHITECTURE.md, "Notes", Vault and Library and search).
/// Thread-safe; `unlock` blocks while the user authenticates, so it is called off the main thread.
final class NoteVault: @unchecked Sendable {
    /// Reference type owned exclusively under `mutex` and released on `lock()`, avoiding CoW copies of `bodies`
    /// and caches on every mutation while guaranteeing locking drops every opened note and cache from memory.
    private final class Unlocked {
        var privateKey: Curve25519.KeyAgreement.PrivateKey
        var secret: Data
        /// Every note whose body opened.
        var bodies: [UUID: NoteBody] = [:]
        /// Notes whose body did not open: left as they are.
        var unreadable: Set<UUID> = []
        /// Notes that may have unmerged or recording run directories on disk.
        var notesWithPendingRuns: Set<UUID> = []
        /// Last `NoteStorage.runGeneration` incorporated into `notesWithPendingRuns`.
        var syncedRunGeneration: UInt64 = 0
        /// Per-run HPKE-derived symmetric keys keyed by encapsulated key (1 X25519 DH per run).
        var runKeys: [UUID: [Data: SymmetricKey]] = [:]
        /// Decrypted run starts keyed by run ID.
        var cachedStarts: [UUID: NoteRunStart] = [:]
        /// Decrypted immutable segment plaintexts keyed by `(runID, sequence)`.
        var cachedSegments: [NoteSegmentKey: String] = [:]
        /// Keys of `cachedSegments`, grouped by run ID for O(segments-in-run) eviction when a run is removed.
        var cachedSegmentKeysByRun: [UUID: [NoteSegmentKey]] = [:]

        init(privateKey: Curve25519.KeyAgreement.PrivateKey, secret: Data, syncedRunGeneration: UInt64 = 0) {
            self.privateKey = privateKey
            self.secret = secret
            self.syncedRunGeneration = syncedRunGeneration
        }

        func evictRunCaches(for runID: UUID) {
            runKeys[runID] = nil
            cachedStarts[runID] = nil
            if let keys = cachedSegmentKeysByRun.removeValue(forKey: runID) {
                for key in keys { cachedSegments[key] = nil }
            }
        }
    }

    private struct MergeOutcome {
        var hasRecordingRun: Bool
        var hasPendingRuns: Bool
    }

    private let storage: NoteStorage
    private let keyStore: NoteKeyStore
    private let format: NoteRunFormatter
    private let now: () -> Date
    private let mutex = NSLock()
    private var unlocked: Unlocked?
    /// Counts locks, so an unlock that waited on the user while the vault was locked ends locked.
    private var lockCount = 0

    init(storage: NoteStorage, keyStore: NoteKeyStore, formatRun: @escaping NoteRunFormatter,
         now: @escaping () -> Date = Date.init) {
        self.storage = storage
        self.keyStore = keyStore
        self.format = formatRun
        self.now = now
    }

    // MARK: State

    var state: NoteVaultState {
        mutex.withLock { currentState() }
    }

    /// Whether a vault can be made: there is none, and the iPhone has a passcode.
    var canMakeVault: Bool { status().canMakeVault }

    /// The state and whether a vault can be made, in one look: the key store is asked once whether it holds a
    /// secret, and whether the iPhone has a passcode only when there is no vault.
    func status() -> NoteVaultStatus {
        let state = mutex.withLock { currentState() }
        return NoteVaultStatus(state: state, canMakeVault: state == .noVault && keyStore.deviceHasPasscode)
    }

    /// Makes a vault: stores a new secret, writes the public key, and leaves the vault unlocked with no notes.
    func makeVault() throws {
        try mutex.withLock {
            guard keyStore.deviceHasPasscode else { throw NoteError.noPasscode }
            guard currentState() == .noVault else { throw NoteError.vaultExists }
            let secret = NoteVaultKeys.makeSecret()
            guard let privateKey = NoteVaultKeys.privateKey(for: secret) else { throw NoteError.keyStoreFailed }
            do {
                try keyStore.storeSecret(secret)
            } catch {
                throw NoteError.keyStoreFailed
            }
            try storage.writePublicKey(privateKey.publicKey.rawRepresentation)
            unlocked = Unlocked(privateKey: privateKey, secret: secret, syncedRunGeneration: storage.runSnapshot())
        }
    }

    /// Unlocks: reads the secret through the key store, so the user authenticates, then opens the notes and merges
    /// the pending runs. A lock, or an erase, while the user authenticates wins.
    func unlock(prompt: String) throws {
        let locks = mutex.withLock { unlocked == nil ? lockCount : nil }
        guard let locks else { return }
        let secret: Data
        do {
            secret = try keyStore.readSecret(prompt: prompt)
        } catch NoteKeyStoreError.cancelled {
            throw NoteError.authenticationCancelled
        } catch NoteKeyStoreError.notFound {
            throw storage.holdsVault ? NoteError.secretMissing : NoteError.noVault
        } catch {
            throw NoteError.keyStoreFailed
        }
        guard let privateKey = NoteVaultKeys.privateKey(for: secret) else { throw NoteError.keyStoreFailed }
        try mutex.withLock {
            guard lockCount == locks else { throw NoteError.locked }
            try open(secret: secret, privateKey: privateKey)
        }
    }

    /// Locks: drops the secret, the private key and every opened note.
    func lock() {
        mutex.withLock { lockHeld() }
    }

    // MARK: Recovery code

    var hasRecoveryCode: Bool { storage.hasRecoveryWrap }

    /// Makes a new recovery code, which replaces any earlier one. Needs the vault unlocked.
    func makeRecoveryCode() throws -> NoteRecoveryCode {
        try mutex.withLock {
            guard let unlocked else { throw NoteError.locked }
            let code = NoteRecoveryCode.make()
            try storage.writeRecoveryWrap(try code.wrap(unlocked.secret))
            return code
        }
    }

    /// Restores the secret from a recovery code when the key store has none, and leaves the vault unlocked. A wrong
    /// or malformed code changes nothing.
    func restore(recoveryCode text: String) throws {
        try mutex.withLock {
            let state = currentState()
            guard state == .secretMissing else { throw state == .noVault ? NoteError.noVault : NoteError.vaultExists }
            guard let code = NoteRecoveryCode(text) else { throw NoteError.malformedRecoveryCode }
            let wrap: Data
            switch storage.readRecoveryWrap() {
            case .absent: throw NoteError.noRecoveryCode
            case .unreadable: throw NoteError.unavailable
            case .data(let data): wrap = data
            }
            guard let secret = code.unwrap(wrap), let privateKey = NoteVaultKeys.privateKey(for: secret) else {
                throw NoteError.wrongRecoveryCode
            }
            if case .data(let stored) = storage.readPublicKey(), stored != privateKey.publicKey.rawRepresentation {
                throw NoteError.wrongRecoveryCode
            }
            guard keyStore.deviceHasPasscode else { throw NoteError.noPasscode }
            do {
                try keyStore.storeSecret(secret)
            } catch {
                throw NoteError.keyStoreFailed
            }
            try open(secret: secret, privateKey: privateKey)
        }
    }

    /// Erases every note: deletes the secret, then the notes directory. Refused while a run records, and no run
    /// begins, and nothing else happens to the vault, until it is done.
    func eraseAll() throws {
        try mutex.withLock {
            try storage.erase {
                lockHeld()
                do {
                    try keyStore.deleteSecret()
                } catch {
                    throw NoteError.keyStoreFailed
                }
            }
        }
    }

    /// The state, with the mutex held. Making, unlocking, restoring and erasing hold it throughout, so each sees the
    /// vault the others left.
    private func currentState() -> NoteVaultState {
        if unlocked != nil { return .unlocked }
        if keyStore.hasSecret() { return .locked }
        return storage.holdsVault ? .secretMissing : .noVault
    }

    private func lockHeld() {
        unlocked = nil
        lockCount += 1
    }

    // MARK: Library

    /// Every note, newest first.
    func notes() throws -> [Note] {
        try withUnlocked { unlocked in
            syncPendingRuns(in: unlocked)
            var result: [Note] = []
            result.reserveCapacity(unlocked.bodies.count + unlocked.notesWithPendingRuns.count)
            for (id, body) in unlocked.bodies where !unlocked.notesWithPendingRuns.contains(id) {
                result.append(Self.cleanNote(id: id, body: body))
            }
            for id in Array(unlocked.notesWithPendingRuns) {
                if let note = noteWithRuns(id, in: unlocked) {
                    result.append(note)
                }
            }
            return result.sorted(by: Note.isNewer)
        }
    }

    /// One note.
    func note(_ id: UUID) throws -> Note {
        try withUnlocked { unlocked in
            syncPendingRuns(in: unlocked)
            guard let note = note(id, in: unlocked) else { throw NoteError.noSuchNote }
            return note
        }
    }

    /// Notes that hold a body that does not open, left as they are.
    func unreadableNoteCount() throws -> Int {
        try withUnlocked { $0.unreadable.count }
    }

    /// Every note, made ready to be searched: one listing, searched as often as the query changes ([NoteSearch]).
    func searchIndex() throws -> NoteSearch.Index {
        NoteSearch.Index(try notes())
    }

    /// Merges every run that is not recording into its note. Does nothing while the vault is locked.
    func mergePendingRuns() throws {
        mutex.lock()
        defer { mutex.unlock() }
        guard let unlocked else { return }
        syncPendingRuns(in: unlocked)
        for id in Array(unlocked.notesWithPendingRuns) {
            _ = try merge(id, in: unlocked)
        }
    }

    /// Replaces a note's text; its pending runs count as replaced. Refused while it records.
    func replaceText(of id: UUID, with text: String) throws {
        try withUnlocked { unlocked in
            syncPendingRuns(in: unlocked)
            guard !unlocked.unreadable.contains(id) else { throw NoteError.noSuchNote }
            if unlocked.notesWithPendingRuns.contains(id) {
                // One listing decides both: a run that begins after it is not counted as replaced.
                let body = unlocked.bodies[id]
                let stored = storage.runs(of: id, skippingRuns: Set(body?.mergedRuns ?? []),
                                          cachedStarts: Set(unlocked.cachedStarts.keys),
                                          cachedSegments: Set(unlocked.cachedSegments.keys))
                guard !stored.contains(where: \.isRecording) else { throw NoteError.noteIsRecording }
                let pending = pendingRuns(of: id, from: stored, mergedInto: body, in: unlocked)
                guard body != nil || !pending.isEmpty else { throw NoteError.noSuchNote }
                let created = body?.created ?? pending.compactMap(\.startedAt).min() ?? now()
                let updated = NoteBody(text: text, created: created, modified: now(), mergedRuns: stored.map(\.id),
                                       pinned: body?.pinned)
                try write(updated, of: id, with: unlocked.privateKey.publicKey)
                unlocked.bodies[id] = updated
                var allRemoved = true
                for run in stored {
                    if storage.removeRun(run.id, order: run.order, of: id) {
                        unlocked.evictRunCaches(for: run.id)
                    } else {
                        allRemoved = false
                    }
                }
                if allRemoved { unlocked.notesWithPendingRuns.remove(id) }
            } else {
                guard let current = unlocked.bodies[id] else { throw NoteError.noSuchNote }
                guard !storage.isRecording(noteID: id) else { throw NoteError.noteIsRecording }
                let updated = NoteBody(text: text, created: current.created, modified: now(), mergedRuns: [],
                                       pinned: current.pinned)
                try write(updated, of: id, with: unlocked.privateKey.publicKey)
                unlocked.bodies[id] = updated
            }
        }
    }

    /// Pins or unpins a note, rewriting only the pin: its text and dates stay. Its ended runs are merged first; refused
    /// while it records, or while a run of it cannot be merged now.
    func setPinned(_ pinned: Bool, of id: UUID) throws {
        try withUnlocked { unlocked in
            syncPendingRuns(in: unlocked)
            guard !unlocked.unreadable.contains(id) else { throw NoteError.noSuchNote }
            let hasPending = unlocked.notesWithPendingRuns.contains(id)
            guard unlocked.bodies[id] != nil || hasPending else { throw NoteError.noSuchNote }
            if hasPending {
                // Refuse before merging if any run of this note is actively recording.
                guard !storage.isRecording(noteID: id) else { throw NoteError.noteIsRecording }
                let outcome = try merge(id, in: unlocked)
                guard !outcome.hasRecordingRun else { throw NoteError.noteIsRecording }
                guard !outcome.hasPendingRuns else { throw NoteError.unavailable }
            } else if storage.isRecording(noteID: id) {
                throw NoteError.noteIsRecording
            }
            guard var body = unlocked.bodies[id] else { throw NoteError.noSuchNote }
            guard body.isPinned != pinned else { return }
            body.isPinned = pinned
            try write(body, of: id, with: unlocked.privateKey.publicKey)
            unlocked.bodies[id] = body
        }
    }

    /// Deletes a note. Refused while it records.
    func deleteNote(_ id: UUID) throws {
        try withUnlocked { unlocked in
            syncPendingRuns(in: unlocked)
            guard !unlocked.unreadable.contains(id) else { throw NoteError.noSuchNote }
            let hasPending = unlocked.notesWithPendingRuns.contains(id)
            guard unlocked.bodies[id] != nil || hasPending else { throw NoteError.noSuchNote }
            let runIDs = hasPending ? storage.runIDs(of: id) : []
            if unlocked.bodies[id] == nil && runIDs.isEmpty { throw NoteError.noSuchNote }
            try storage.deleteNote(id)
            unlocked.bodies[id] = nil
            unlocked.notesWithPendingRuns.remove(id)
            for runID in runIDs { unlocked.evictRunCaches(for: runID) }
        }
    }

    // MARK: Opening

    /// Opens the vault with `secret`, with the mutex held: rewrites the public key if it differs, removes leftovers,
    /// opens every body and merges the pending runs.
    private func open(secret: Data, privateKey: Curve25519.KeyAgreement.PrivateKey) throws {
        guard unlocked == nil else { return }
        let publicKey = privateKey.publicKey.rawRepresentation
        if storage.readPublicKey() != .data(publicKey) {
            try storage.writePublicKey(publicKey)
        }
        storage.removeLeftovers()
        let startGeneration = storage.runSnapshot()
        let opened = Unlocked(privateKey: privateKey, secret: secret, syncedRunGeneration: startGeneration)
        let ids = storage.noteIDs()
        for id in ids {
            switch storage.readBody(of: id) {
            case .absent: break
            case .unreadable: opened.unreadable.insert(id)
            case .data(let record):
                if let body = openBody(record, of: id, with: privateKey) {
                    opened.bodies[id] = body
                } else {
                    opened.unreadable.insert(id)
                }
            }
        }
        for id in ids where !opened.unreadable.contains(id) {
            do {
                _ = try merge(id, in: opened)
            } catch {
                opened.notesWithPendingRuns.insert(id)
            }
        }
        unlocked = opened
    }

    private func openBody(_ record: Data, of id: UUID, with privateKey: Curve25519.KeyAgreement.PrivateKey) -> NoteBody? {
        guard let plaintext = NoteSealing.open(record, as: .body(id), with: privateKey),
              let body = NoteCoding.decode(NoteBody.self, from: plaintext), body.schema == NoteBody.schema
        else { return nil }
        return body
    }

    private func write(_ body: NoteBody, of id: UUID, with publicKey: Curve25519.KeyAgreement.PublicKey) throws {
        let record: Data
        do {
            record = try NoteSealing.seal(try NoteCoding.encode(body), as: .body(id), to: publicKey)
        } catch {
            throw NoteError.storageFailed
        }
        try storage.writeBody(record, of: id)
    }

    // MARK: Runs

    private func syncPendingRuns(in unlocked: Unlocked) {
        let (touched, generation) = storage.notesWithRunsTouched(after: unlocked.syncedRunGeneration)
        unlocked.syncedRunGeneration = generation
        for id in touched where !unlocked.unreadable.contains(id) {
            unlocked.notesWithPendingRuns.insert(id)
        }
    }

    private static func cleanNote(id: UUID, body: NoteBody) -> Note {
        Note(id: id, text: body.text, body: body.text, created: body.created, modified: body.modified, pendingRuns: [],
             isPinned: body.isPinned)
    }

    private func pendingRuns(of id: UUID, from stored: [NoteStoredRun], mergedInto body: NoteBody?,
                             in unlocked: Unlocked) -> [NotePendingRun] {
        let merged = Set(body?.mergedRuns ?? [])
        return stored.filter { !merged.contains($0.id) }.map { run in
            var keyCache = unlocked.runKeys[run.id] ?? [:]
            let start: NoteRunStart?
            if run.hasStart, let cached = unlocked.cachedStarts[run.id] {
                start = cached
            } else if let startRecord = run.start,
                      let plaintext = NoteSealing.open(startRecord, as: .runStart(id, run: run.id),
                                                       with: unlocked.privateKey, keyCache: &keyCache),
                      let decoded = NoteCoding.decode(NoteRunStart.self, from: plaintext),
                      decoded.schema == NoteRunStart.schema {
                unlocked.cachedStarts[run.id] = decoded
                start = decoded
            } else {
                start = nil
            }
            var pieces: [String] = []
            pieces.reserveCapacity(run.segments.count)
            for segment in run.segments {
                let segKey = NoteSegmentKey(runID: run.id, sequence: segment.sequence)
                if let cached = unlocked.cachedSegments[segKey] {
                    pieces.append(cached)
                } else if let record = segment.record,
                          let plaintext = NoteSealing.open(record, as: .segment(id, run: run.id, sequence: segment.sequence),
                                                           with: unlocked.privateKey, keyCache: &keyCache) {
                    let piece = String(decoding: plaintext, as: UTF8.self)
                    unlocked.cachedSegments[segKey] = piece
                    unlocked.cachedSegmentKeysByRun[run.id, default: []].append(segKey)
                    pieces.append(piece)
                }
            }
            if !keyCache.isEmpty { unlocked.runKeys[run.id] = keyCache }
            return NotePendingRun(id: run.id, place: start?.place ?? .end, startedAt: start?.startedAt, pieces: pieces,
                                  isRecording: run.isRecording, isReadable: run.isReadable)
        }
    }

    /// The note as it shows, or nil if it has no body and no pending run, or its body does not open.
    private func note(_ id: UUID, in unlocked: Unlocked) -> Note? {
        guard !unlocked.unreadable.contains(id) else { return nil }
        if !unlocked.notesWithPendingRuns.contains(id) {
            return unlocked.bodies[id].map { Self.cleanNote(id: id, body: $0) }
        }
        return noteWithRuns(id, in: unlocked)
    }

    private func noteWithRuns(_ id: UUID, in unlocked: Unlocked) -> Note? {
        guard !unlocked.unreadable.contains(id) else { return nil }
        let body = unlocked.bodies[id]
        let stored = storage.runs(of: id, skippingRuns: Set(body?.mergedRuns ?? []),
                                  cachedStarts: Set(unlocked.cachedStarts.keys),
                                  cachedSegments: Set(unlocked.cachedSegments.keys))
        if stored.isEmpty {
            unlocked.notesWithPendingRuns.remove(id)
            return body.map { Self.cleanNote(id: id, body: $0) }
        }
        let runs = pendingRuns(of: id, from: stored, mergedInto: body, in: unlocked)
        guard body != nil || !runs.isEmpty else { return nil }
        let starts = runs.compactMap(\.startedAt)
        let created = body?.created ?? starts.min() ?? now()
        let modified = ([body?.modified].compactMap { $0 } + starts).max() ?? created
        let text = NoteMerge.merge(runs.map { NoteRunContent(place: $0.place, pieces: $0.pieces) },
                                   into: body?.text ?? "", format: format)
        return Note(id: id, text: text, body: body?.text ?? "", created: created, modified: modified, pendingRuns: runs,
                    isPinned: body?.isPinned ?? false)
    }

    /// Merges the runs of note `id` that have ended, up to the first that records or has a file that cannot be read,
    /// into its body, then removes their files. A run already named by the body is only removed. A new note whose runs hold no text is removed.
    private func merge(_ id: UUID, in unlocked: Unlocked) throws -> MergeOutcome {
        guard !unlocked.unreadable.contains(id) else {
            return MergeOutcome(hasRecordingRun: false, hasPendingRuns: false)
        }
        let body = unlocked.bodies[id]
        let alreadyMerged = Set(body?.mergedRuns ?? [])
        let stored = storage.runs(of: id, skippingRuns: alreadyMerged,
                                  cachedStarts: Set(unlocked.cachedStarts.keys),
                                  cachedSegments: Set(unlocked.cachedSegments.keys))
        guard !stored.isEmpty else {
            unlocked.notesWithPendingRuns.remove(id)
            if unlocked.bodies[id] == nil { storage.removeNoteIfEmpty(id) }
            return MergeOutcome(hasRecordingRun: false, hasPendingRuns: false)
        }
        let allPending = pendingRuns(of: id, from: stored, mergedInto: body, in: unlocked)
        // The ended runs before the first that records or cannot all be read, so the order of the runs never changes
        // and nothing is merged as missing that is only out of reach for now.
        let pending = Array(allPending.prefix { !$0.isRecording && $0.isReadable })
        if !pending.isEmpty {
            let text = NoteMerge.merge(pending.map { NoteRunContent(place: $0.place, pieces: $0.pieces) },
                                       into: body?.text ?? "", format: format)
            if body != nil || !text.isEmpty {
                let starts = pending.compactMap(\.startedAt)
                let created = body?.created ?? starts.min() ?? now()
                let modified = ([body?.modified].compactMap { $0 } + starts).max() ?? created
                let remaining = stored.map(\.id).filter { alreadyMerged.contains($0) }
                let merged = NoteBody(text: text, created: created, modified: modified,
                                      mergedRuns: remaining + pending.map(\.id), pinned: body?.pinned)
                try write(merged, of: id, with: unlocked.privateKey.publicKey)
                unlocked.bodies[id] = merged
            }
        }
        let removable = Set(pending.map(\.id)).union(alreadyMerged)
        var remainingStored = false
        for run in stored {
            if removable.contains(run.id) && !run.isRecording {
                if storage.removeRun(run.id, order: run.order, of: id) {
                    unlocked.evictRunCaches(for: run.id)
                } else {
                    remainingStored = true
                }
            } else {
                remainingStored = true
            }
        }
        if unlocked.bodies[id] == nil {
            storage.removeNoteIfEmpty(id)
        }
        if remainingStored {
            unlocked.notesWithPendingRuns.insert(id)
        } else {
            unlocked.notesWithPendingRuns.remove(id)
        }
        let remainingPending = allPending.dropFirst(pending.count)
        return MergeOutcome(hasRecordingRun: remainingPending.contains(where: \.isRecording),
                            hasPendingRuns: !remainingPending.isEmpty)
    }

    // MARK: Locking

    private func withUnlocked<T>(_ body: (Unlocked) throws -> T) throws -> T {
        mutex.lock()
        defer { mutex.unlock() }
        guard let unlocked else { throw NoteError.locked }
        return try body(unlocked)
    }
}
