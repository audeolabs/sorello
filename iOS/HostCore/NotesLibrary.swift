import Foundation

/// The session core's voice note, as the Notes screens record through it: `HostSessionCore` in the app, a fake in the
/// tests (ARCHITECTURE.md, "Host app", `NotesLibrary`).
@MainActor
protocol NoteRecordingHost: AnyObject {
    /// The note the core writes into while one prepares, records or saves.
    var voiceNoteID: UUID? { get }
    var onNoteChange: (@MainActor (NoteChange) -> Void)? { get set }
    var onNoteProvisional: (@MainActor (_ noteID: UUID, _ provisional: String) -> Void)? { get set }
    func userStartNote(_ target: NoteRunTarget) -> NoteStartOutcome
    @discardableResult func stopNote() -> Bool
}

extension HostSessionCore: NoteRecordingHost {}

/// What the Notes screens show, between the vault and the session core (ARCHITECTURE.md, "Host app", `NotesLibrary`).
/// It holds note text only while the vault is unlocked; a lock saves the draft and drops it all, keeping only which note
/// is open. Nothing here logs.
@MainActor
final class NotesLibrary {
    /// How long after an edit the draft is saved at the latest.
    static let draftSaveDelay: TimeInterval = 0.75
    /// The reason iOS shows when it asks for the passcode.
    static let unlockPrompt = "Open your notes"

    private let vault: NoteVault
    private let host: NoteRecordingHost
    private let format: NoteRunFormatter
    private let after: (TimeInterval, @escaping @MainActor () -> Void) -> Void

    private(set) var state: NoteVaultState
    private(set) var canMakeVault: Bool
    private(set) var hasRecoveryCode = false
    private(set) var isUnlocking = false
    private(set) var isRestoring = false
    private(set) var isErasing = false
    private(set) var isSavingDraft = false
    private var pendingMerges = 0
    var isMerging: Bool { pendingMerges > 0 }
    var hasPendingBackgroundWork: Bool { isUnlocking || isRestoring || isErasing || isMerging || isSavingDraft }
    /// The vault was just made: the recovery code is offered until it is made or skipped. In memory only.
    private(set) var offersRecoveryCode = false
    /// A recovery code just made, as it shows, until the user is done with it or the vault locks.
    private(set) var recoveryCode: String?
    private(set) var query = ""
    /// The notes the query matches, newest first; for no query, every note, pinned first. Empty unless unlocked.
    private(set) var hits: [NoteSearchHit] = []
    private(set) var unreadableCount = 0
    /// The note screen's note. Kept through a lock, which drops its text.
    private(set) var openNoteID: UUID?
    private(set) var openNote: Note? {
        didSet { cachedLiveSplit = nil }
    }
    /// The open note's text as it is edited; nil unless it is edited.
    private(set) var draft: String?
    /// The open note's provisional tail while it records with the vault unlocked.
    private(set) var provisional = ""
    /// The note the core writes into, nil when none.
    private(set) var recordingNoteID: UUID?
    /// How the open note's last recording ended, when not by the user's stop.
    private(set) var openNoteEnding: NoteEndReason?
    /// The last refusal or failure, as a content-free sentence, until dismissed.
    private(set) var message: String?
    /// Called after every change.
    var onChange: (@MainActor () -> Void)?

    private var index: NoteSearch.Index?
    /// Cached formatted `(before, after)` for `openNote`, invalidated whenever `openNote` changes.
    private var cachedLiveSplit: NoteLiveText.Split?
    /// Coordinates synchronous main-actor vault writes (`saveDraft`, `setPinned`, `delete`, `lock`) with off-main-actor
    /// autosaves and post-recording merges so stale background work never overwrites a newer write or a deleted/locked note.
    private final class WriteGate: @unchecked Sendable {
        private let lock = NSLock()
        private var locks = 0
        private var versions: [UUID: UInt64] = [:]
        private var deleted: Set<UUID> = []

        func withLock<T>(_ body: () throws -> T) rethrows -> T {
            lock.lock()
            defer { lock.unlock() }
            return try body()
        }

        func currentLocks() -> Int { withLock { locks } }

        func version(of id: UUID) -> UInt64 { withLock { versions[id] ?? 0 } }

        func versionLocked(of id: UUID) -> UInt64 { versions[id] ?? 0 }

        func bumpLocksLocked() -> Int {
            locks += 1
            deleted.removeAll()
            return locks
        }

        func bumpVersionLocked(of id: UUID) -> UInt64 {
            let next = (versions[id] ?? 0) &+ 1
            versions[id] = next
            return next
        }

        func markDeletedLocked(_ id: UUID) -> UInt64 {
            deleted.insert(id)
            return bumpVersionLocked(of: id)
        }

        func clearDeleted(_ id: UUID) {
            withLock { _ = deleted.remove(id) }
        }

        func resetDeleted() {
            withLock { deleted.removeAll() }
        }

        func isCurrentLocked(id: UUID, issuedLocks: Int, expectedVersion: UInt64) -> Bool {
            locks == issuedLocks && !deleted.contains(id) && (versions[id] ?? 0) == expectedVersion
        }

        func isAliveLocked(id: UUID, issuedLocks: Int) -> Bool {
            locks == issuedLocks && !deleted.contains(id)
        }
    }

    private enum AutosaveOutcome: Sendable {
        case saved(Note, version: UInt64)
        case stale
        case failure(Error)
    }

    private struct MergeWorkResult: Sendable {
        var mergeError: Error?
        var note: Note?
        var noteError: Error?
        var version: UInt64
        var stale: Bool
    }

    private let writeGate = WriteGate()
    private var draftNeedsSaving = false
    private var saveScheduled = false
    private var draftRevision: UInt64 = 0
    /// Counts `noteChanged` deliveries so an off-main-actor unlock/restore never installs a snapshot made before a note
    /// started, wrote or ended while it was running.
    private var noteEvents = 0
    /// Serializes off-`@MainActor` vault work (autosaves, post-recording merges, restore, erase).
    private var vaultTask: Task<Void, Never>?
    /// The entry of the Notes screen that showed last, so only an entry's first showing asks for the unlock.
    private var lastEntry: UUID?

    private struct LoadedVault: Sendable {
        var index: NoteSearch.Index
        var unreadableCount: Int
        var hasRecoveryCode: Bool
    }

    /// `after` runs work on the main actor once a delay has passed.
    init(vault: NoteVault, host: NoteRecordingHost, format: @escaping NoteRunFormatter,
         after: @escaping (TimeInterval, @escaping @MainActor () -> Void) -> Void = NotesLibrary.mainAfter) {
        self.vault = vault
        self.host = host
        self.format = format
        self.after = after
        // Placeholders until `refresh()` below reads the vault once: each read asks the key store (the Keychain).
        state = .noVault
        canMakeVault = false
        recordingNoteID = host.voiceNoteID
        host.onNoteChange = { [weak self] in self?.noteChanged($0) }
        refresh()
    }

    nonisolated static func mainAfter(_ delay: TimeInterval, _ work: @escaping @MainActor () -> Void) {
        DispatchQueue.main.asyncAfter(deadline: .now() + delay) { MainActor.assumeIsolated { work() } }
    }

    var screen: NotesScreen {
        NotesScreen(vault: state, canMakeVault: canMakeVault, offersRecoveryCode: offersRecoveryCode)
    }

    /// The open note as it records: its text with the provisional tail at the run's place.
    var liveText: NoteLiveText? {
        guard state == .unlocked, let openNote else { return nil }
        let split = cachedLiveSplit ?? NoteLiveText.Split(note: openNote, format: format)
        cachedLiveSplit = split
        return NoteLiveText(split: split, provisional: provisional)
    }

    /// Whether the core's provisional tail is wanted: the open note records and the vault is unlocked.
    var listensForProvisional: Bool {
        state == .unlocked && openNoteID != nil && openNoteID == recordingNoteID
    }

    // MARK: Vault

    func makeVault() {
        do {
            try vault.makeVault()
            offersRecoveryCode = true
        } catch {
            fail(error)
        }
        refresh()
    }

    /// Asks the user to authenticate, off the main thread, and builds the initial search index there too.
    /// A lock meanwhile wins.
    func unlock() {
        guard state == .locked, !isUnlocking else { return }
        isUnlocking = true
        onChange?()
        let vault = vault, prompt = Self.unlockPrompt, issued = writeGate.currentLocks(), eventsAtStart = noteEvents
        Task { [weak self] in
            let outcome: Result<LoadedVault, Error> = await Task.detached(priority: .userInitiated) {
                do {
                    try vault.unlock(prompt: prompt)
                    return .success(try Self.loadVault(vault))
                } catch {
                    return .failure(error)
                }
            }.value
            self?.unlockEnded(outcome, issued: issued, eventsAtStart: eventsAtStart)
        }
    }

    private func unlockEnded(_ outcome: Result<LoadedVault, Error>, issued: Int, eventsAtStart: Int) {
        isUnlocking = false
        // A lock after the request, even one before the authentication began, wins.
        if writeGate.currentLocks() != issued {
            vault.lock()
            refresh()
            return
        }
        switch outcome {
        case .success(let loaded):
            if noteEvents != eventsAtStart {
                refresh()
            } else {
                applyLoadedVault(loaded)
            }
        case .failure(let failure):
            // The user's cancel and a lock that won need no sentence.
            if failure as? NoteError != .authenticationCancelled, failure as? NoteError != .locked {
                fail(failure)
            }
            refresh()
        }
    }

    /// The Notes screen shows itself. `entry` is new each time it is entered from Home and the same at every showing
    /// until the user goes back there; an entry's first showing asks for the unlock when the vault is locked.
    func appeared(entry: UUID) {
        guard entry != lastEntry else { return }
        lastEntry = entry
        unlock()
    }

    /// Saves the draft, locks the vault and drops every note's text. A recording goes on.
    func lock() {
        saveDraft()
        writeGate.withLock {
            _ = writeGate.bumpLocksLocked()
            vault.lock()
        }
        refresh()
    }

    /// Reads the vault's state again, as when the app becomes active: a passcode set in Settings meanwhile counts.
    /// When the vault stayed unlocked, updates metadata without rebuilding the search index. Does nothing while an
    /// unlock, restore or erase runs: each reads the state when it ends, and an erase holds the vault until then.
    func refreshState() {
        guard !isUnlocking, !isRestoring, !isErasing else { return }
        let next = vault.status()
        if state == .unlocked, next.state == .unlocked, index != nil {
            let nextRecovery = vault.hasRecoveryCode
            let changed = canMakeVault != next.canMakeVault || hasRecoveryCode != nextRecovery
            canMakeVault = next.canMakeVault
            hasRecoveryCode = nextRecovery
            if changed { onChange?() }
            return
        }
        refresh(next)
    }

    func makeRecoveryCode() {
        do {
            recoveryCode = try vault.makeRecoveryCode().displayText
            offersRecoveryCode = false
            hasRecoveryCode = true
        } catch {
            fail(error)
        }
        if state != vault.state {
            refresh()
        } else {
            onChange?()
        }
    }

    func skipRecoveryCode() {
        offersRecoveryCode = false
        onChange?()
    }

    func doneWithRecoveryCode() {
        recoveryCode = nil
        onChange?()
    }

    /// With notes but no secret: the recovery code puts the secret back and unlocks, off the main thread.
    func restore(recoveryCode text: String) {
        guard !isRestoring else { return }
        isRestoring = true
        onChange?()
        let vault = vault, issued = writeGate.currentLocks(), eventsAtStart = noteEvents
        enqueueVaultWork {
            do {
                try vault.restore(recoveryCode: text)
                return Result<LoadedVault, Error>.success(try Self.loadVault(vault))
            } catch {
                return .failure(error)
            }
        } completion: { [weak self] outcome in
            self?.restoreEnded(outcome, issued: issued, eventsAtStart: eventsAtStart)
        }
    }

    private func restoreEnded(_ outcome: Result<LoadedVault, Error>, issued: Int, eventsAtStart: Int) {
        isRestoring = false
        if writeGate.currentLocks() != issued {
            vault.lock()
            refresh()
            return
        }
        switch outcome {
        case .success(let loaded):
            if noteEvents != eventsAtStart {
                refresh()
            } else {
                applyLoadedVault(loaded)
            }
        case .failure(let error):
            fail(error)
            refresh()
        }
    }

    /// Erases every note off the main thread. Refused while a note records.
    func eraseAll() {
        guard !isErasing else { return }
        isErasing = true
        onChange?()
        let vault = vault
        enqueueVaultWork {
            do {
                try vault.eraseAll()
                return Result<Void, Error>.success(())
            } catch {
                return .failure(error)
            }
        } completion: { [weak self] outcome in
            self?.eraseEnded(outcome)
        }
    }

    private func eraseEnded(_ outcome: Result<Void, Error>) {
        isErasing = false
        switch outcome {
        case .success:
            writeGate.withLock { _ = writeGate.bumpLocksLocked() }
            openNoteID = nil
            offersRecoveryCode = false
        case .failure(let error):
            fail(error)
        }
        refresh()
    }

    func dismissMessage() {
        message = nil
        onChange?()
    }

    // MARK: List

    func search(_ query: String) {
        guard state == .unlocked else { return }
        self.query = query
        hits = index.map { listed(in: $0) } ?? []
        onChange?()
    }

    /// Pins or unpins a note of the list. Refused while it records.
    func setPinned(_ pinned: Bool, of id: UUID) {
        guard state == .unlocked else { return }
        do {
            guard id != recordingNoteID else { throw NoteError.noteIsRecording }
            let updated: Note = try writeGate.withLock {
                try vault.setPinned(pinned, of: id)
                _ = writeGate.bumpVersionLocked(of: id)
                return try vault.note(id)
            }
            upsertIntoIndex(updated)
            if openNoteID == id { openNote = updated }
        } catch {
            fail(error)
        }
        onChange?()
    }

    /// Deletes a note; the open note closes with it. Refused while it records.
    func delete(_ id: UUID) {
        guard state == .unlocked else { return }
        do {
            guard id != recordingNoteID else { throw NoteError.noteIsRecording }
            try writeGate.withLock {
                try vault.deleteNote(id)
                _ = writeGate.markDeletedLocked(id)
            }
            index?.remove(id)
            hits = index.map { listed(in: $0) } ?? []
            if openNoteID == id {
                openNoteID = nil
                openNote = nil
                draft = nil
                draftNeedsSaving = false
                openNoteEnding = nil
            }
            syncProvisionalObserver()
        } catch {
            fail(error)
        }
        onChange?()
    }

    /// Record from the Notes screen: a new note, opened when the vault is unlocked.
    func record() {
        let outcome = host.userStartNote(.newNote)
        if let sentence = outcome.message { message = sentence }
        if outcome == .started, state == .unlocked, let id = host.voiceNoteID {
            open(id)
        } else {
            onChange?()
        }
    }

    /// Stops the note in progress, wherever it started. Never needs an unlock.
    func stop() {
        host.stopNote()
        onChange?()
    }

    // MARK: Note

    /// Opens a note. The open note's draft is saved first; one that cannot be saved stays open.
    func open(_ id: UUID) {
        guard openNoteID == id || saveDraft() else { return }
        openNoteID = id
        openNote = nil
        draft = nil
        draftNeedsSaving = false
        openNoteEnding = nil
        if state == .unlocked {
            if let existing = index?.note(id) {
                openNote = existing
                draft = existing.isRecording ? nil : existing.text
            } else {
                refreshOpenNoteFromVault(id)
            }
        }
        syncProvisionalObserver()
        onChange?()
    }

    /// Leaves the note screen: the draft is saved first; one that cannot be saved stays open.
    func close() {
        guard openNoteID != nil, saveDraft() else { return }
        openNoteID = nil
        openNote = nil
        draft = nil
        draftNeedsSaving = false
        openNoteEnding = nil
        syncProvisionalObserver()
        onChange?()
    }

    /// An edit to the open note's text, saved off the main thread within `draftSaveDelay`.
    func edit(_ text: String) {
        guard state == .unlocked, openNoteID != nil, let draft, text != draft else { return }
        self.draft = text
        draftNeedsSaving = true
        draftRevision &+= 1
        scheduleDraftAutosave()
        onChange?()
    }

    private func scheduleDraftAutosave() {
        guard !saveScheduled else { return }
        saveScheduled = true
        after(Self.draftSaveDelay) { [weak self] in
            self?.saveScheduled = false
            self?.autosaveDraft()
        }
    }

    /// Saves the current draft off the main thread (750 ms autosave).
    private func autosaveDraft() {
        guard draftNeedsSaving, !isSavingDraft, let id = openNoteID, let text = draft, state == .unlocked else { return }
        isSavingDraft = true
        let revision = draftRevision
        let issued = writeGate.currentLocks()
        let expectedVersion = writeGate.version(of: id)
        let vault = self.vault, gate = self.writeGate
        enqueueVaultWork {
            gate.withLock {
                guard gate.isCurrentLocked(id: id, issuedLocks: issued, expectedVersion: expectedVersion) else {
                    return AutosaveOutcome.stale
                }
                do {
                    try vault.replaceText(of: id, with: text)
                    let version = gate.bumpVersionLocked(of: id)
                    return .saved(try vault.note(id), version: version)
                } catch {
                    return .failure(error)
                }
            }
        } completion: { [weak self] outcome in
            self?.autosaveEnded(outcome, id: id, revision: revision, issued: issued)
        }
    }

    private func autosaveEnded(_ outcome: AutosaveOutcome, id: UUID, revision: UInt64, issued: Int) {
        isSavingDraft = false
        guard writeGate.currentLocks() == issued, state == .unlocked else { return }
        switch outcome {
        case .saved(let saved, let version):
            if writeGate.version(of: id) == version {
                upsertIntoIndex(saved)
                if openNoteID == id {
                    if draftRevision == revision {
                        draftNeedsSaving = false
                        openNote = saved
                    } else if draftNeedsSaving {
                        scheduleDraftAutosave()
                    }
                }
            }
        case .stale:
            if openNoteID == id, draftNeedsSaving {
                scheduleDraftAutosave()
            }
            return
        case .failure(let error):
            fail(error)
        }
        onChange?()
    }

    /// Saves the draft synchronously if it changed (leaving a note, opening another, Resume, or locking).
    /// False if it could not be saved.
    @discardableResult
    func saveDraft() -> Bool {
        guard draftNeedsSaving, let id = openNoteID, let draft, state == .unlocked else { return true }
        do {
            let saved: Note? = try writeGate.withLock {
                try vault.replaceText(of: id, with: draft)
                _ = writeGate.bumpVersionLocked(of: id)
                return try? vault.note(id)
            }
            draftNeedsSaving = false
            draftRevision &+= 1
            if let saved {
                upsertIntoIndex(saved)
                openNote = saved
            }
        } catch {
            fail(error)
            onChange?()
            return false
        }
        onChange?()
        return true
    }

    /// Resume: saves the draft, then records into the open note at `place` (`NoteCursor`).
    func resume(at place: NoteRunPlace) {
        guard state == .unlocked, let id = openNoteID, saveDraft() else { return }
        let outcome = host.userStartNote(.note(id, at: place))
        if let sentence = outcome.message { message = sentence }
        onChange?()
    }

    /// Deletes the open note and closes it. Refused while it records.
    func deleteOpenNote() {
        guard let id = openNoteID else { return }
        delete(id)
    }

    // MARK: The core's note

    private func noteChanged(_ change: NoteChange) {
        noteEvents &+= 1
        switch change {
        case .started(let id):
            recordingNoteID = id
            writeGate.clearDeleted(id)
            if id == openNoteID {
                draft = nil
                draftNeedsSaving = false
                openNoteEnding = nil
            }
            if state == .unlocked {
                refreshNote(id)
            }
            syncProvisionalObserver()
            onChange?()
        case .wrote(let id):
            // The next report's tail follows at once.
            if id == openNoteID { provisional = "" }
            if state == .unlocked {
                refreshNote(id)
            }
            onChange?()
        case .ended(let id, let reason):
            if recordingNoteID == id { recordingNoteID = nil }
            if id == openNoteID {
                openNoteEnding = reason.message == nil ? nil : reason
                provisional = ""
            }
            syncProvisionalObserver()
            if state == .unlocked {
                // Read the ended note immediately (segments are cached in memory) so an open note never flashes an
                // empty editor while `mergePendingRuns()` runs off the main thread.
                refreshNote(id)
                pendingMerges += 1
                let issued = writeGate.currentLocks(), vault = self.vault, gate = self.writeGate
                onChange?()
                enqueueVaultWork {
                    var mergeError: Error?
                    do {
                        try vault.mergePendingRuns()
                    } catch {
                        mergeError = error
                    }
                    return gate.withLock {
                        guard gate.isAliveLocked(id: id, issuedLocks: issued) else {
                            return MergeWorkResult(mergeError: mergeError, note: nil, noteError: nil, version: 0, stale: true)
                        }
                        let version = gate.versionLocked(of: id)
                        do {
                            return MergeWorkResult(mergeError: mergeError, note: try vault.note(id), noteError: nil,
                                                   version: version, stale: false)
                        } catch {
                            return MergeWorkResult(mergeError: mergeError, note: nil, noteError: error,
                                                   version: version, stale: false)
                        }
                    }
                } completion: { [weak self] result in
                    self?.mergeEnded(result, id: id, reason: reason, issued: issued)
                }
                return
            }
            // The open note's screen says how it ended; otherwise Notes says it.
            if let sentence = reason.message, openNoteID != id {
                message = sentence
            }
            onChange?()
        }
    }

    private func mergeEnded(_ result: MergeWorkResult, id: UUID, reason: NoteEndReason, issued: Int) {
        pendingMerges -= 1
        guard writeGate.currentLocks() == issued, state == .unlocked else { return }
        if let mergeError = result.mergeError { fail(mergeError) }
        if !result.stale, let merged = result.note {
            if recordingNoteID != id, writeGate.version(of: id) == result.version {
                upsertIntoIndex(merged)
                if openNoteID == id {
                    openNote = merged
                    if merged.isRecording {
                        draft = nil
                    } else if draft == nil {
                        draft = merged.text
                    }
                }
            }
        } else if result.stale || result.noteError as? NoteError == .noSuchNote {
            index?.remove(id)
            hits = index.map { listed(in: $0) } ?? []
            if openNoteID == id {
                if let sentence = openNoteEnding?.message { message = sentence }
                openNoteEnding = nil
                openNoteID = nil
                openNote = nil
                draft = nil
                draftNeedsSaving = false
            }
        } else if let noteError = result.noteError {
            fail(noteError)
        }
        // The open note's screen says how it ended; otherwise Notes says it.
        if let sentence = reason.message, openNoteID != id {
            message = sentence
        }
        syncProvisionalObserver()
        onChange?()
    }

    private func noteProvisional(_ id: UUID, _ text: String) {
        guard listensForProvisional, id == openNoteID else { return }
        provisional = text
        onChange?()
    }

    // MARK: State

    /// Reads the vault's state; unlocked, takes a new listing and re-reads the open note, and locked, drops every
    /// note's text.
    /// `status`, when the caller has just read it, saves asking the key store again.
    private func refresh(_ status: NoteVaultStatus? = nil) {
        let status = status ?? vault.status()
        state = status.state
        canMakeVault = status.canMakeVault
        if state == .unlocked {
            hasRecoveryCode = vault.hasRecoveryCode
            reload()
        } else {
            dropText()
            // Only an unlock opens the note again; with no secret or no vault there is none.
            if state != .locked { openNoteID = nil }
        }
        syncProvisionalObserver()
        onChange?()
    }

    private func applyLoadedVault(_ loaded: LoadedVault) {
        let status = vault.status()
        state = status.state
        canMakeVault = status.canMakeVault
        guard state == .unlocked else {
            dropText()
            if state != .locked { openNoteID = nil }
            syncProvisionalObserver()
            onChange?()
            return
        }
        hasRecoveryCode = loaded.hasRecoveryCode
        index = loaded.index
        hits = listed(in: loaded.index)
        unreadableCount = loaded.unreadableCount
        writeGate.resetDeleted()
        if let id = openNoteID {
            if let note = loaded.index.note(id) {
                openNote = note
                if note.isRecording {
                    draft = nil
                } else if draft == nil {
                    draft = note.text
                }
            } else {
                closeMissingOpenNote()
            }
        } else {
            openNote = nil
            draft = nil
        }
        syncProvisionalObserver()
        onChange?()
    }

    private func reload() {
        do {
            let loaded = try Self.loadVault(vault)
            index = loaded.index
            hits = listed(in: loaded.index)
            unreadableCount = loaded.unreadableCount
            hasRecoveryCode = loaded.hasRecoveryCode
            writeGate.resetDeleted()
        } catch {
            fail(error)
        }
        guard let id = openNoteID else {
            openNote = nil
            draft = nil
            return
        }
        if let existing = index?.note(id) {
            openNote = existing
            if existing.isRecording {
                draft = nil
            } else if draft == nil {
                draft = existing.text
            }
        } else {
            closeMissingOpenNote()
        }
    }

    /// Reads one note from the vault and updates the search index and open note incrementally, without rebuilding
    /// the entire vault index or reading `vault.note(id)` twice.
    private func refreshNote(_ id: UUID) {
        do {
            let note = try vault.note(id)
            upsertIntoIndex(note)
            if openNoteID == id {
                openNote = note
                if note.isRecording {
                    draft = nil
                } else if draft == nil {
                    draft = note.text
                }
            }
        } catch NoteError.noSuchNote {
            index?.remove(id)
            hits = index.map { listed(in: $0) } ?? []
            if openNoteID == id { closeMissingOpenNote() }
        } catch {
            fail(error)
        }
    }

    private func refreshOpenNoteFromVault(_ id: UUID) {
        do {
            let note = try vault.note(id)
            upsertIntoIndex(note)
            openNote = note
            draft = note.isRecording ? nil : note.text
        } catch NoteError.noSuchNote {
            closeMissingOpenNote()
        } catch {
            fail(error)
        }
    }

    private func closeMissingOpenNote() {
        // Its screen goes, so how it ended is said on Notes.
        if let sentence = openNoteEnding?.message { message = sentence }
        openNoteEnding = nil
        openNoteID = nil
        openNote = nil
        draft = nil
        draftNeedsSaving = false
    }

    private func upsertIntoIndex(_ note: Note) {
        if index == nil { index = NoteSearch.Index([]) }
        index?.upsert(note)
        hits = index.map { listed(in: $0) } ?? []
    }

    private func syncProvisionalObserver() {
        if listensForProvisional {
            if host.onNoteProvisional == nil {
                host.onNoteProvisional = { [weak self] in self?.noteProvisional($0, $1) }
            }
        } else {
            host.onNoteProvisional = nil
            provisional = ""
        }
    }

    /// The list: the query's hits, newest first, or with no query every note, pinned first.
    private func listed(in index: NoteSearch.Index) -> [NoteSearchHit] {
        query.isEmpty ? index.listing : index.search(query)
    }

    private func dropText() {
        index = nil
        hits = []
        query = ""
        unreadableCount = 0
        openNote = nil
        draft = nil
        draftNeedsSaving = false
        provisional = ""
        recoveryCode = nil
        writeGate.resetDeleted()
    }

    private func fail(_ error: Error) {
        message = (error as? NoteError ?? .storageFailed).message
    }

    private func enqueueVaultWork<T: Sendable>(
        _ work: @escaping @Sendable () -> T,
        completion: @escaping @MainActor (T) -> Void
    ) {
        let previous = vaultTask
        vaultTask = Task { [weak self] in
            await previous?.value
            let result = await Task.detached(priority: .userInitiated) { work() }.value
            guard self != nil else { return }
            completion(result)
        }
    }

    private nonisolated static func loadVault(_ vault: NoteVault) throws -> LoadedVault {
        LoadedVault(index: try vault.searchIndex(), unreadableCount: try vault.unreadableNoteCount(),
                    hasRecoveryCode: vault.hasRecoveryCode)
    }
}
