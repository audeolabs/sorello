import Foundation

/// The session core's note as the Notes screens see it: a start writes a run with the fixture's recorder, each piece is
/// written and reported, and a stop ends the run (ARCHITECTURE.md, "Voice notes").
@MainActor
final class FakeNoteHost: NoteRecordingHost {
    var onNoteChange: (@MainActor (NoteChange) -> Void)?
    var onNoteProvisional: (@MainActor (_ noteID: UUID, _ provisional: String) -> Void)?
    private let notes: NoteFixture
    private var writer: NoteRunWriter?
    private(set) var targets: [NoteRunTarget] = []
    /// What the next start returns instead of starting.
    var refuse: NoteStartOutcome?

    init(_ notes: NoteFixture) {
        self.notes = notes
    }

    var voiceNoteID: UUID? { writer?.noteID }

    func userStartNote(_ target: NoteRunTarget) -> NoteStartOutcome {
        targets.append(target)
        if let refuse { return refuse }
        guard writer == nil else { return .busy }
        do {
            writer = try notes.recorder.beginRun(target)
        } catch NoteError.noVault {
            return .needsApp(.noVault)
        } catch {
            return .failed(.storageFailed)
        }
        onNoteChange?(.started(noteID: writer!.noteID))
        return .started
    }

    /// A report: its settled text is written, then its tail goes to the observer.
    func report(settled: String, provisional: String) {
        guard let writer else { return }
        if !settled.isEmpty {
            try! writer.append(settled)
            onNoteChange?(.wrote(noteID: writer.noteID))
        }
        onNoteProvisional?(writer.noteID, provisional)
    }

    func stopNote() -> Bool {
        guard writer != nil else { return false }
        end(.stopped)
        return true
    }

    func end(_ reason: NoteEndReason) {
        guard let writer else { return }
        self.writer = nil
        writer.end()
        onNoteChange?(.ended(noteID: writer.noteID, reason: reason))
    }
}

/// The Notes screens' state (ARCHITECTURE.md, "Host app", `NotesLibrary`), over a real notes directory and vault with
/// the fake key store, and the fake host. Test text is invented.
enum NotesLibraryTests {
    static var tests: [TestCase] {
        [
            ("firstUseMakesTheVaultAndOffersTheRecoveryCode", isolated(testFirstUseMakesTheVaultAndOffersTheRecoveryCode)),
            ("withoutAPasscodeNothingIsMade", isolated(testWithoutAPasscodeNothingIsMade)),
            ("launchReadsTheVaultOnce", isolated(testLaunchReadsTheVaultOnce)),
            ("aRecoveryCodeShowsUntilDoneOrLocked", isolated(testARecoveryCodeShowsUntilDoneOrLocked)),
            ("lockingLeavesNoNoteText", isolated(testLockingLeavesNoNoteText)),
            ("unlockShowsWhatWasRecordedMeanwhile", isolated(testUnlockShowsWhatWasRecordedMeanwhile)),
            ("aCancelledUnlockStaysLockedQuietly", isolated(testACancelledUnlockStaysLockedQuietly)),
            ("aLockDuringTheUnlockWins", isolated(testALockDuringTheUnlockWins)),
            ("recordOnALockedVaultStartsANewNote", isolated(testRecordOnALockedVaultStartsANewNote)),
            ("recordUnlockedOpensTheNewNote", isolated(testRecordUnlockedOpensTheNewNote)),
            ("theLiveTextFollowsPiecesAndTail", isolated(testTheLiveTextFollowsPiecesAndTail)),
            ("theTailIsAskedForOnlyWhileTheOpenNoteRecordsUnlocked", isolated(testTheTailIsAskedForOnlyWhileTheOpenNoteRecordsUnlocked)),
            ("anEndedNoteIsMergedAtOnce", isolated(testAnEndedNoteIsMergedAtOnce)),
            ("aNewNoteWithoutWordsCloses", isolated(testANewNoteWithoutWordsCloses)),
            ("editsSaveWithinTheDelay", isolated(testEditsSaveWithinTheDelay)),
            ("editsSaveBeforeALockAndOnLeaving", isolated(testEditsSaveBeforeALockAndOnLeaving)),
            ("resumeSavesThenRecordsAtTheCursor", isolated(testResumeSavesThenRecordsAtTheCursor)),
            ("searchFollowsTheQueryAndTheNotes", isolated(testSearchFollowsTheQueryAndTheNotes)),
            ("deleteClosesTheNoteAndWaitsForARecording", isolated(testDeleteClosesTheNoteAndWaitsForARecording)),
            ("eraseLeavesNoVaultAndWaitsForARecording", isolated(testEraseLeavesNoVaultAndWaitsForARecording)),
            ("becomingActiveDuringAnEraseReadsNothingUntilItsEnd", isolated(testBecomingActiveDuringAnEraseReadsNothingUntilItsEnd)),
            ("theRecoveryCodeRestoresAMissingSecret", isolated(testTheRecoveryCodeRestoresAMissingSecret)),
            ("unreadableNotesAreCounted", isolated(testUnreadableNotesAreCounted)),
            ("refusedStartsSaySo", isolated(testRefusedStartsSaySo)),
            ("aLockRightAfterUnlockWins", isolated(testALockRightAfterUnlockWins)),
            ("aPasscodeSetLaterIsSeen", isolated(testAPasscodeSetLaterIsSeen)),
            ("aDraftThatCannotBeSavedStaysOpen", isolated(testADraftThatCannotBeSavedStaysOpen)),
            ("anEndingNoEditorShowsIsSaid", isolated(testAnEndingNoEditorShowsIsSaid)),
            ("aLostSecretClosesTheOpenNote", isolated(testALostSecretClosesTheOpenNote)),
            ("theListPutsPinnedNotesFirst", isolated(testTheListPutsPinnedNotesFirst)),
            ("aRowIsDeletedOrPinnedButNotWhileItRecords", isolated(testARowIsDeletedOrPinnedButNotWhileItRecords)),
            ("enteringNotesAsksForTheUnlockOncePerEntry", isolated(testEnteringNotesAsksForTheUnlockOncePerEntry)),
            ("aCancelledUnlockOnEntryIsNotAskedAgain", isolated(testACancelledUnlockOnEntryIsNotAskedAgain)),
            ("enteringWithoutALockedVaultAsksForNothing", isolated(testEnteringWithoutALockedVaultAsksForNothing)),
            ("editDuringAutosaveSavesLatestText", isolated(testEditDuringAutosaveSavesLatestText)),
            ("refreshStateWhileUnlockedUpdatesMetadataWithoutDroppingNotes", isolated(testRefreshStateWhileUnlockedUpdatesMetadataWithoutDroppingNotes)),
            ("provisionalTailReusesFormattedLiveSplit", isolated(testProvisionalTailReusesFormattedLiveSplit)),
            ("endedOpenNotePopulatesDraftBeforeMergeSettles", isolated(testEndedOpenNotePopulatesDraftBeforeMergeSettles)),
            ("noteEndingDuringUnlockIsNotClobberedByStaleSnapshot", isolated(testNoteEndingDuringUnlockIsNotClobberedByStaleSnapshot)),
        ]
    }

    private static func isolated(_ body: @escaping @MainActor () -> Void) -> () -> Void {
        { MainActor.assumeIsolated { body() } }
    }

    /// The library over a fixture, with the draft's saves held until the test runs them.
    @MainActor
    private final class Harness {
        let notes = NoteFixture()
        let host: FakeNoteHost
        var library: NotesLibrary!
        private(set) var scheduled: [@MainActor () -> Void] = []

        init(vault: Bool = true) {
            host = FakeNoteHost(notes)
            if vault { try! notes.vault.makeVault() }
            relaunch()
        }

        /// A new library and vault on the same files, as a new process: locked.
        func relaunch() {
            notes.relaunch()
            library = NotesLibrary(vault: notes.vault, host: host, format: NoteFixture.format) { [unowned self] _, work in
                scheduled.append(work)
            }
        }

        func runScheduled(settle shouldSettle: Bool = true) {
            let work = scheduled
            scheduled = []
            for item in work { item() }
            if shouldSettle { settle() }
        }

        func settle() {
            TestSupport.expect(TestSupport.waitUntil(timeout: 2) { !library.hasPendingBackgroundWork },
                               "background note work never settled")
        }

        func unlock() {
            library.unlock()
            settle()
        }

        /// The Notes screen shows itself for `entry`, and any unlock it asked for ends.
        func appear(_ entry: UUID) {
            library.appeared(entry: entry)
            settle()
        }

        /// The note's text as the vault has it, read by a new process.
        func storedText(_ id: UUID) -> String {
            let reader = NoteVault(storage: NoteStorage(directory: notes.directory), keyStore: notes.keyStore,
                                   formatRun: NoteFixture.format)
            try! reader.unlock(prompt: "test")
            return try! reader.note(id).text
        }
    }

    // MARK: Vault

    @MainActor
    private static func testFirstUseMakesTheVaultAndOffersTheRecoveryCode() {
        let h = Harness(vault: false)
        TestSupport.expectEqual(h.library.screen, .firstUse)
        h.library.makeVault()
        TestSupport.expectEqual(h.library.state, .unlocked)
        TestSupport.expectEqual(h.library.screen, .recoveryOffer)
        h.library.skipRecoveryCode()
        TestSupport.expectEqual(h.library.screen, .unlocked)
        TestSupport.expect(h.library.hits.isEmpty, "a new vault lists a note")
        TestSupport.expect(!h.library.hasRecoveryCode, "skipping made a code")
    }

    @MainActor
    private static func testWithoutAPasscodeNothingIsMade() {
        let h = Harness(vault: false)
        h.notes.keyStore.deviceHasPasscode = false
        h.relaunch()
        TestSupport.expectEqual(h.library.screen, .needsPasscode)
        h.library.makeVault()
        TestSupport.expectEqual(h.library.state, .noVault)
        TestSupport.expectEqual(h.library.message, NoteError.noPasscode.message)
        TestSupport.expect(h.notes.files().isEmpty, "a vault without a passcode wrote files")
    }

    /// A new library, as at the app's launch, asks the key store once whether it holds a secret, and whether the
    /// iPhone has a passcode only when there is no vault: in the app each is a Keychain or LocalAuthentication round
    /// trip on the main thread.
    @MainActor
    private static func testLaunchReadsTheVaultOnce() {
        let empty = Harness(vault: false)
        empty.notes.keyStore.resetChecks()
        empty.relaunch()
        TestSupport.expectEqual(empty.library.screen, .firstUse)
        TestSupport.expect(empty.notes.keyStore.secretChecks == 1, "no vault: secretChecks")
        TestSupport.expect(empty.notes.keyStore.passcodeChecks == 1, "no vault: passcodeChecks")

        let locked = Harness()
        locked.notes.keyStore.resetChecks()
        locked.relaunch()
        TestSupport.expectEqual(locked.library.state, .locked)
        TestSupport.expect(!locked.library.canMakeVault, "a second vault can be made")
        TestSupport.expect(locked.notes.keyStore.secretChecks == 1, "locked: secretChecks")
        TestSupport.expect(locked.notes.keyStore.passcodeChecks == 0, "locked: passcodeChecks")
    }

    @MainActor
    private static func testARecoveryCodeShowsUntilDoneOrLocked() {
        let h = Harness(vault: false)
        h.library.makeVault()
        h.library.makeRecoveryCode()
        TestSupport.expect(h.library.recoveryCode.map { NoteRecoveryCode($0) != nil } == true, "no code shown")
        TestSupport.expectEqual(h.library.screen, .unlocked)
        TestSupport.expect(h.library.hasRecoveryCode, "the code was not made")
        h.library.doneWithRecoveryCode()
        TestSupport.expectEqual(h.library.recoveryCode, nil)
        // Replacing it shows the new one, once; a lock drops it.
        h.library.makeRecoveryCode()
        TestSupport.expect(h.library.recoveryCode != nil, "no replacement shown")
        h.library.lock()
        TestSupport.expectEqual(h.library.recoveryCode, nil)
    }

    @MainActor
    private static func testLockingLeavesNoNoteText() {
        let h = Harness()
        let id = h.notes.record(["Invented harbour inventory"])
        h.unlock()
        h.library.search("harbour")
        h.library.open(id)
        h.library.edit("Invented harbour inventory, revised")
        h.library.lock()
        TestSupport.expectEqual(h.library.state, .locked)
        TestSupport.expectEqual(h.library.screen, .locked)
        TestSupport.expect(h.library.hits.isEmpty, "the list outlived the lock")
        TestSupport.expectEqual(h.library.query, "")
        TestSupport.expectEqual(h.library.openNote, nil)
        TestSupport.expectEqual(h.library.draft, nil)
        TestSupport.expectEqual(h.library.liveText, nil)
        TestSupport.expectEqual(h.library.unreadableCount, 0)
        // Only which note is open stays.
        TestSupport.expectEqual(h.library.openNoteID, id)
        TestSupport.expectEqual(h.storedText(id), "Invented harbour inventory, revised")
    }

    @MainActor
    private static func testUnlockShowsWhatWasRecordedMeanwhile() {
        let h = Harness()
        h.unlock()
        h.library.record()
        let id = h.library.openNoteID!
        h.host.report(settled: "Quiet lanterns", provisional: "")
        h.library.lock()
        h.host.report(settled: "drift over the canal", provisional: "and")
        TestSupport.expectEqual(h.library.provisional, "")
        h.unlock()
        TestSupport.expectEqual(h.library.state, .unlocked)
        TestSupport.expectEqual(h.library.openNote?.text, "Quiet lanterns drift over the canal")
        h.host.end(.stopped)
        h.settle()
        TestSupport.expectEqual(h.library.draft, "Quiet lanterns drift over the canal")
        TestSupport.expectEqual(h.library.openNoteID, id)
    }

    @MainActor
    private static func testACancelledUnlockStaysLockedQuietly() {
        let h = Harness()
        h.notes.keyStore.userCancels = true
        h.unlock()
        TestSupport.expectEqual(h.library.state, .locked)
        TestSupport.expectEqual(h.library.message, nil)
    }

    @MainActor
    private static func testALockDuringTheUnlockWins() {
        let h = Harness()
        h.notes.record(["Invented sentence about kites"])
        let vault = h.notes.vault
        h.notes.keyStore.whileAsking = { vault.lock() }
        h.unlock()
        TestSupport.expectEqual(h.library.state, .locked)
        TestSupport.expect(h.library.hits.isEmpty, "a lock during the unlock left notes listed")
        TestSupport.expectEqual(h.library.message, nil)
    }

    // MARK: Recording

    @MainActor
    private static func testRecordOnALockedVaultStartsANewNote() {
        let h = Harness()
        TestSupport.expectEqual(h.library.screen, .locked)
        h.library.record()
        TestSupport.expectEqual(h.host.targets, [.newNote])
        TestSupport.expect(h.host.voiceNoteID != nil, "no note started")
        TestSupport.expectEqual(h.library.state, .locked)
        TestSupport.expectEqual(h.library.openNoteID, nil)
        TestSupport.expectEqual(h.library.recordingNoteID, h.host.voiceNoteID)
        h.library.stop()
        TestSupport.expectEqual(h.host.voiceNoteID, nil)
        TestSupport.expectEqual(h.library.recordingNoteID, nil)
    }

    @MainActor
    private static func testRecordUnlockedOpensTheNewNote() {
        let h = Harness()
        h.unlock()
        h.library.record()
        TestSupport.expect(h.library.openNoteID != nil, "the new note did not open")
        TestSupport.expectEqual(h.library.openNoteID, h.host.voiceNoteID)
        TestSupport.expectEqual(h.library.draft, nil)
        TestSupport.expectEqual(h.library.liveText?.before, "")
    }

    @MainActor
    private static func testTheLiveTextFollowsPiecesAndTail() {
        let h = Harness()
        h.unlock()
        h.library.record()
        h.host.report(settled: "", provisional: "Seven")
        TestSupport.expectEqual(h.library.liveText, live("", "Seven", ""))
        h.host.report(settled: "Seven violet", provisional: "kites")
        TestSupport.expectEqual(h.library.liveText, live("Seven violet", " kites", ""))
        TestSupport.expectEqual(h.library.hits.first?.note.text, "Seven violet")
        h.host.report(settled: "kites rise", provisional: "")
        TestSupport.expectEqual(h.library.liveText, live("Seven violet kites rise", "", ""))
    }

    @MainActor
    private static func testTheTailIsAskedForOnlyWhileTheOpenNoteRecordsUnlocked() {
        let h = Harness()
        let other = h.notes.record(["An older invented note"])
        h.unlock()
        TestSupport.expect(h.host.onNoteProvisional == nil, "the list asked for the tail")
        h.library.record()
        TestSupport.expect(h.host.onNoteProvisional != nil, "the recording note did not ask for its tail")
        h.library.close()
        TestSupport.expect(h.host.onNoteProvisional == nil, "a closed note still asks for the tail")
        h.library.open(other)
        TestSupport.expect(h.host.onNoteProvisional == nil, "another note asks for the tail")
        h.library.open(h.host.voiceNoteID!)
        TestSupport.expect(h.host.onNoteProvisional != nil, "reopening the recording note did not ask")
        h.library.lock()
        TestSupport.expect(h.host.onNoteProvisional == nil, "a locked vault asks for the tail")
        h.unlock()
        TestSupport.expect(h.host.onNoteProvisional != nil, "the unlock did not ask again")
        h.host.end(.stopped)
        TestSupport.expect(h.host.onNoteProvisional == nil, "an ended note asks for the tail")
    }

    @MainActor
    private static func testAnEndedNoteIsMergedAtOnce() {
        let h = Harness()
        h.unlock()
        h.library.record()
        let id = h.library.openNoteID!
        h.host.report(settled: "Copper bells", provisional: "ring")
        h.host.end(.reachedLimit)
        h.settle()
        TestSupport.expectEqual(try! h.notes.vault.note(id).pendingRuns, [])
        TestSupport.expectEqual(h.library.draft, "Copper bells")
        TestSupport.expectEqual(h.library.provisional, "")
        TestSupport.expectEqual(h.library.openNoteEnding, .reachedLimit)
        // Ended while locked, it is merged at the next unlock.
        h.library.resume(at: .end)
        h.library.lock()
        h.host.report(settled: "at noon", provisional: "")
        h.host.end(.stopped)
        h.unlock()
        TestSupport.expectEqual(try! h.notes.vault.note(id).pendingRuns, [])
        TestSupport.expectEqual(h.library.draft, "Copper bells at noon")
        TestSupport.expectEqual(h.library.openNoteEnding, nil)
    }

    @MainActor
    private static func testANewNoteWithoutWordsCloses() {
        let h = Harness()
        h.unlock()
        h.library.record()
        TestSupport.expect(h.library.openNoteID != nil, "the new note did not open")
        h.library.stop()
        h.settle()
        TestSupport.expectEqual(h.library.openNoteID, nil)
        TestSupport.expect(h.library.hits.isEmpty, "an empty note is listed")
    }

    // MARK: Editing

    @MainActor
    private static func testEditsSaveWithinTheDelay() {
        let h = Harness()
        let id = h.notes.record(["Invented draft"])
        h.unlock()
        h.library.open(id)
        TestSupport.expectEqual(h.library.draft, "Invented draft")
        h.library.edit("Invented draft, one")
        h.library.edit("Invented draft, one more")
        TestSupport.expectEqual(h.scheduled.count, 1)
        TestSupport.expectEqual(h.storedText(id), "Invented draft")
        h.runScheduled()
        TestSupport.expectEqual(h.storedText(id), "Invented draft, one more")
        TestSupport.expectEqual(h.library.hits.first?.note.text, "Invented draft, one more")
        h.library.edit("Invented draft, again")
        TestSupport.expectEqual(h.scheduled.count, 1)
    }

    @MainActor
    private static func testEditsSaveBeforeALockAndOnLeaving() {
        let h = Harness()
        let id = h.notes.record(["Invented paragraph"])
        h.unlock()
        h.library.open(id)
        h.library.edit("Invented paragraph, closed")
        h.library.close()
        TestSupport.expectEqual(h.storedText(id), "Invented paragraph, closed")
        h.library.open(id)
        h.library.edit("Invented paragraph, locked")
        h.library.lock()
        TestSupport.expectEqual(h.storedText(id), "Invented paragraph, locked")
        h.runScheduled()   // a save due after the lock writes nothing
        TestSupport.expectEqual(h.storedText(id), "Invented paragraph, locked")
    }

    @MainActor
    private static func testResumeSavesThenRecordsAtTheCursor() {
        let h = Harness()
        let id = h.notes.record(["Alpha omega"])
        h.unlock()
        h.library.open(id)
        h.library.edit("Alpha and omega")
        h.library.resume(at: .offset(9))
        TestSupport.expectEqual(h.host.targets, [.note(id, at: .offset(9))])
        TestSupport.expectEqual(try! h.notes.vault.note(id).body, "Alpha and omega")
        TestSupport.expectEqual(h.library.draft, nil)
        h.host.report(settled: "beta", provisional: "gamma")
        TestSupport.expectEqual(h.library.liveText, live("Alpha and beta", " gamma", " omega"))
        h.host.end(.stopped)
        h.settle()
        TestSupport.expectEqual(h.library.draft, "Alpha and beta omega")
    }

    @MainActor
    private static func testSearchFollowsTheQueryAndTheNotes() {
        let h = Harness()
        h.notes.record(["Orchard ladders lean"])
        h.notes.now += 60
        h.notes.record(["Harbour cranes"])
        h.unlock()
        TestSupport.expectEqual(h.library.hits.map(\.note.text), ["Harbour cranes", "Orchard ladders lean"])
        h.library.search("lad")
        TestSupport.expectEqual(h.library.hits.map(\.note.text), ["Orchard ladders lean"])
        TestSupport.expectEqual(h.library.hits.first?.matchedCharacters, [8 ..< 11])
        // A note that changes is searched as it now reads, and the query stays.
        h.notes.now += 60
        h.library.record()
        h.host.report(settled: "Ladders again", provisional: "")
        TestSupport.expectEqual(h.library.query, "lad")
        TestSupport.expectEqual(h.library.hits.map(\.note.text), ["Ladders again", "Orchard ladders lean"])
        h.library.search("")
        TestSupport.expectEqual(h.library.hits.count, 3)
    }

    @MainActor
    private static func testDeleteClosesTheNoteAndWaitsForARecording() {
        let h = Harness()
        let id = h.notes.record(["Invented note to delete"])
        h.unlock()
        h.library.record()
        h.host.report(settled: "Still recording", provisional: "")
        h.library.deleteOpenNote()
        TestSupport.expectEqual(h.library.message, NoteError.noteIsRecording.message)
        TestSupport.expect(h.library.openNoteID != nil, "a recording note was closed")
        h.library.dismissMessage()
        h.host.end(.stopped)
        h.settle()
        h.library.open(id)
        h.library.deleteOpenNote()
        TestSupport.expectEqual(h.library.openNoteID, nil)
        TestSupport.expectEqual(h.library.message, nil)
        TestSupport.expectEqual(h.library.hits.map(\.note.text), ["Still recording"])
    }

    @MainActor
    private static func testEraseLeavesNoVaultAndWaitsForARecording() {
        let h = Harness()
        h.notes.record(["Invented note to erase"])
        h.library.record()
        h.library.eraseAll()
        h.settle()
        TestSupport.expectEqual(h.library.message, NoteError.noteIsRecording.message)
        TestSupport.expectEqual(h.library.state, .locked)
        h.library.stop()
        h.library.eraseAll()
        h.settle()
        TestSupport.expectEqual(h.library.state, .noVault)
        TestSupport.expectEqual(h.library.screen, .firstUse)
    }

    /// The app becoming active while an erase runs reads nothing: the erase holds the vault, so a read would wait for
    /// it on the main thread. The erase's end reads the state, with whatever changed meanwhile.
    @MainActor
    private static func testBecomingActiveDuringAnEraseReadsNothingUntilItsEnd() {
        let h = Harness()
        h.notes.record(["Invented note erased as the app comes back"])
        let deleting = DispatchSemaphore(value: 0)
        let release = DispatchSemaphore(value: 0)
        // Whether the erase was let go by the test (true) or gave up waiting (false); nil while it holds the vault.
        // Bounded, so that a refresh which does wait for the erase fails the test instead of hanging it.
        let released = Locked<Bool?>(nil)
        h.notes.keyStore.whileDeleting = {
            deleting.signal()
            let outcome = release.wait(timeout: .now() + 10) == .success
            released.update { $0 = outcome }
        }
        h.library.eraseAll()
        var reached = false
        TestSupport.expect(TestSupport.waitUntil(timeout: 2) {
            reached = reached || deleting.wait(timeout: .now()) == .success
            return reached
        }, "the erase never reached the key store")
        // A passcode turned off in Settings meanwhile, which the erase's end must see.
        h.notes.keyStore.deviceHasPasscode = false
        h.notes.keyStore.resetChecks()
        var changes = 0
        h.library.onChange = { changes += 1 }
        h.library.refreshState()
        let heldThrough = released.current == nil
        let secretChecks = h.notes.keyStore.secretChecks, passcodeChecks = h.notes.keyStore.passcodeChecks
        release.signal()
        TestSupport.expect(heldThrough, "refreshState waited for the erase")
        TestSupport.expectEqual(secretChecks, 0)
        TestSupport.expectEqual(passcodeChecks, 0)
        TestSupport.expectEqual(changes, 0)
        TestSupport.expectEqual(h.library.state, .locked)
        TestSupport.expect(h.library.isErasing, "the erase ended before it was released")
        h.settle()
        TestSupport.expectEqual(released.current, true)
        TestSupport.expectEqual(h.library.state, .noVault)
        TestSupport.expectEqual(h.library.screen, .needsPasscode)
        TestSupport.expect(changes > 0, "the erase's end was not shown")
    }

    @MainActor
    private static func testTheRecoveryCodeRestoresAMissingSecret() {
        let h = Harness(vault: false)
        h.library.makeVault()
        h.library.makeRecoveryCode()
        let code = h.library.recoveryCode!
        let id = h.notes.record(["Invented note kept by the code"])
        h.notes.keyStore.secret = nil
        h.relaunch()
        TestSupport.expectEqual(h.library.screen, .secretMissing)
        h.library.restore(recoveryCode: "not a code")
        h.settle()
        TestSupport.expectEqual(h.library.message, NoteError.malformedRecoveryCode.message)
        h.library.restore(recoveryCode: String(repeating: "0", count: 32))
        h.settle()
        TestSupport.expectEqual(h.library.message, NoteError.wrongRecoveryCode.message)
        TestSupport.expectEqual(h.library.state, .secretMissing)
        h.library.restore(recoveryCode: code.lowercased())
        h.settle()
        TestSupport.expectEqual(h.library.state, .unlocked)
        TestSupport.expectEqual(h.library.hits.map(\.note.id), [id])
    }

    @MainActor
    private static func testUnreadableNotesAreCounted() {
        let h = Harness()
        let id = h.notes.record(["Invented note that will not open"])
        h.notes.record(["Invented note that opens"])
        h.unlock()
        h.library.lock()
        // Merged at the unlock, so the note has a body; spoil it.
        try! Data("spoiled".utf8).write(to: h.notes.noteDirectory(id).appendingPathComponent("body"))
        h.relaunch()
        h.unlock()
        TestSupport.expectEqual(h.library.unreadableCount, 1)
        TestSupport.expectEqual(h.library.hits.map(\.note.text), ["Invented note that opens"])
    }

    @MainActor
    private static func testRefusedStartsSaySo() {
        let h = Harness()
        h.host.refuse = .needsApp(.locked)
        h.library.record()
        TestSupport.expectEqual(h.library.message, NoteStartOutcome.needsApp(.locked).message)
        h.library.dismissMessage()
        TestSupport.expectEqual(h.library.message, nil)
    }

    /// A lock issued before the authentication even begins still wins.
    @MainActor
    private static func testALockRightAfterUnlockWins() {
        let h = Harness()
        h.notes.record(["Invented note behind the lock"])
        h.library.unlock()
        h.library.lock()
        TestSupport.expect(TestSupport.waitUntil(timeout: 2) { !h.library.isUnlocking }, "the unlock never ended")
        TestSupport.expectEqual(h.library.state, .locked)
        TestSupport.expect(h.library.hits.isEmpty, "a lock before the unlock began left notes listed")
        TestSupport.expectEqual(h.notes.vault.state, .locked)
    }

    @MainActor
    private static func testAPasscodeSetLaterIsSeen() {
        let h = Harness(vault: false)
        h.notes.keyStore.deviceHasPasscode = false
        h.relaunch()
        TestSupport.expectEqual(h.library.screen, .needsPasscode)
        h.notes.keyStore.deviceHasPasscode = true
        h.library.refreshState()
        TestSupport.expectEqual(h.library.screen, .firstUse)
    }

    @MainActor
    private static func testADraftThatCannotBeSavedStaysOpen() {
        let h = Harness()
        let id = h.notes.record(["Invented text that stays"])
        let other = h.notes.record(["Another invented note"])
        h.unlock()
        h.library.open(id)
        h.library.edit("Invented text that stays, edited")
        var changes = 0
        h.library.onChange = { changes += 1 }
        let directory = h.notes.noteDirectory(id)
        try! FileManager.default.setAttributes([.posixPermissions: 0o500], ofItemAtPath: directory.path)
        defer { try? FileManager.default.setAttributes([.posixPermissions: 0o700], ofItemAtPath: directory.path) }
        h.runScheduled()
        TestSupport.expectEqual(h.library.message, NoteError.storageFailed.message)
        TestSupport.expect(changes > 0, "a failed save was not reported")
        h.library.dismissMessage()
        h.library.close()
        h.library.open(other)
        TestSupport.expectEqual(h.library.openNoteID, id)
        TestSupport.expectEqual(h.library.draft, "Invented text that stays, edited")
        TestSupport.expectEqual(h.library.message, NoteError.storageFailed.message)
        try! FileManager.default.setAttributes([.posixPermissions: 0o700], ofItemAtPath: directory.path)
        h.library.close()
        TestSupport.expectEqual(h.library.openNoteID, nil)
        TestSupport.expectEqual(h.storedText(id), "Invented text that stays, edited")
    }

    @MainActor
    private static func testAnEndingNoEditorShowsIsSaid() {
        let h = Harness()
        // Recorded from the locked screen.
        h.library.record()
        h.host.report(settled: "Invented words", provisional: "")
        h.host.end(.interrupted)
        TestSupport.expectEqual(h.library.message, NoteEndReason.interrupted.message)
        h.library.dismissMessage()
        // Open, but it ends before any words, so the note goes and its editor with it.
        h.unlock()
        h.library.record()
        h.host.end(.captureFailed)
        h.settle()
        TestSupport.expectEqual(h.library.openNoteID, nil)
        TestSupport.expectEqual(h.library.message, NoteEndReason.captureFailed.message)
        h.library.dismissMessage()
        // The open editor says it itself; a stop says nothing.
        h.library.record()
        h.host.report(settled: "More invented words", provisional: "")
        h.host.end(.reachedLimit)
        h.settle()
        TestSupport.expectEqual(h.library.openNoteEnding, .reachedLimit)
        TestSupport.expectEqual(h.library.message, nil)
        h.library.resume(at: .end)
        h.host.end(.stopped)
        h.settle()
        TestSupport.expectEqual(h.library.message, nil)
        // Open, locked, and ended before any words: the unlock finds it gone, and Notes says why.
        h.library.close()
        h.library.record()
        h.library.lock()
        h.host.end(.interrupted)
        h.unlock()
        TestSupport.expectEqual(h.library.openNoteID, nil)
        TestSupport.expectEqual(h.library.message, NoteEndReason.interrupted.message)
    }

    /// The passcode turned off while a note is open: no Unlock can open it, so Notes shows the way back instead.
    @MainActor
    private static func testALostSecretClosesTheOpenNote() {
        let h = Harness()
        let id = h.notes.record(["Invented note whose key goes"])
        h.unlock()
        h.library.open(id)
        h.library.lock()
        TestSupport.expectEqual(h.library.openNoteID, id)
        h.notes.keyStore.secret = nil
        h.library.refreshState()
        TestSupport.expectEqual(h.library.screen, .secretMissing)
        TestSupport.expectEqual(h.library.openNoteID, nil)
    }

    // MARK: Pin and delete from the list

    @MainActor
    private static func testTheListPutsPinnedNotesFirst() {
        let h = Harness()
        let oldest = h.notes.record(["Oldest invented lighthouse"])
        h.notes.now += 60
        let middle = h.notes.record(["Middle invented lighthouse"])
        h.notes.now += 60
        let newest = h.notes.record(["Newest invented lighthouse"])
        h.unlock()
        TestSupport.expectEqual(h.library.hits.map(\.note.id), [newest, middle, oldest])
        h.library.setPinned(true, of: oldest)
        TestSupport.expectEqual(h.library.hits.map(\.note.id), [oldest, newest, middle])
        h.library.setPinned(true, of: middle)
        TestSupport.expectEqual(h.library.hits.map(\.note.id), [middle, oldest, newest])
        TestSupport.expectEqual(h.library.hits.map(\.note.isPinned), [true, true, false])
        // A search is newest first, pins or not, and still says which are pinned.
        h.library.search("lighthouse")
        TestSupport.expectEqual(h.library.hits.map(\.note.id), [newest, middle, oldest])
        TestSupport.expectEqual(h.library.hits.map(\.note.isPinned), [false, true, true])
        h.library.search("")
        // The pins outlive a lock, and an unpin puts the note back by its date.
        h.library.lock()
        h.unlock()
        TestSupport.expectEqual(h.library.hits.map(\.note.id), [middle, oldest, newest])
        h.library.setPinned(false, of: middle)
        TestSupport.expectEqual(h.library.hits.map(\.note.id), [oldest, newest, middle])
        TestSupport.expectEqual(h.library.message, nil)
    }

    @MainActor
    private static func testARowIsDeletedOrPinnedButNotWhileItRecords() {
        let h = Harness()
        let kept = h.notes.record(["Kept invented note"])
        h.notes.now += 60
        let gone = h.notes.record(["Invented note to delete"])
        h.unlock()
        h.library.delete(gone)
        TestSupport.expectEqual(h.library.hits.map(\.note.id), [kept])
        TestSupport.expectEqual(h.library.message, nil)
        // A note that records is neither deleted nor pinned.
        h.library.record()
        let recording = h.library.openNoteID!
        h.host.report(settled: "Still recording", provisional: "")
        h.library.close()
        h.library.delete(recording)
        TestSupport.expectEqual(h.library.message, NoteError.noteIsRecording.message)
        h.library.dismissMessage()
        h.library.setPinned(true, of: recording)
        TestSupport.expectEqual(h.library.message, NoteError.noteIsRecording.message)
        h.library.dismissMessage()
        TestSupport.expectEqual(Set(h.library.hits.map(\.note.id)), [kept, recording])
        TestSupport.expect(!h.library.hits.contains { $0.note.isPinned }, "a recording note was pinned")
        // Once it ends, both work.
        h.host.end(.stopped)
        h.settle()
        h.library.setPinned(true, of: recording)
        TestSupport.expectEqual(h.library.hits.map(\.note.id), [recording, kept])
        TestSupport.expectEqual(h.library.hits.map(\.note.isPinned), [true, false])
        h.library.delete(recording)
        TestSupport.expectEqual(h.library.hits.map(\.note.id), [kept])
        TestSupport.expectEqual(h.library.message, nil)
    }

    // MARK: Unlock on entry

    @MainActor
    private static func testEnteringNotesAsksForTheUnlockOncePerEntry() {
        let h = Harness()
        let id = h.notes.record(["Invented note behind the lock"])
        let entry = UUID()
        h.appear(entry)
        TestSupport.expectEqual(h.notes.keyStore.prompts.count, 1)
        TestSupport.expectEqual(h.library.screen, .unlocked)
        // Back from a note, or from Notes settings after Lock now: the same entry asks for nothing.
        h.library.open(id)
        h.library.close()
        h.appear(entry)
        h.library.lock()
        h.appear(entry)
        TestSupport.expectEqual(h.library.screen, .locked)
        // The app back from the background with Notes showing: the same entry again.
        h.appear(entry)
        TestSupport.expectEqual(h.library.screen, .locked)
        TestSupport.expectEqual(h.notes.keyStore.prompts.count, 1)
        // Unlock is the way in meanwhile.
        h.unlock()
        TestSupport.expectEqual(h.library.screen, .unlocked)
        TestSupport.expectEqual(h.notes.keyStore.prompts.count, 2)
        // Entered from Home again: it asks once more.
        h.library.lock()
        let next = UUID()
        h.appear(next)
        TestSupport.expectEqual(h.library.screen, .unlocked)
        TestSupport.expectEqual(h.notes.keyStore.prompts.count, 3)
        h.library.lock()
        h.appear(next)
        TestSupport.expectEqual(h.notes.keyStore.prompts.count, 3)
        // An entry first shown unlocked asks for nothing later either.
        h.unlock()
        let unlockedEntry = UUID()
        h.appear(unlockedEntry)
        h.library.lock()
        h.appear(unlockedEntry)
        TestSupport.expectEqual(h.library.screen, .locked)
        TestSupport.expectEqual(h.notes.keyStore.prompts.count, 4)
    }

    @MainActor
    private static func testACancelledUnlockOnEntryIsNotAskedAgain() {
        let h = Harness()
        h.notes.keyStore.userCancels = true
        let entry = UUID()
        h.appear(entry)
        TestSupport.expectEqual(h.library.screen, .locked)
        TestSupport.expectEqual(h.library.message, nil)
        h.appear(entry)
        TestSupport.expectEqual(h.notes.keyStore.prompts.count, 1)
        TestSupport.expectEqual(h.library.screen, .locked)
        h.notes.keyStore.userCancels = false
        h.unlock()
        TestSupport.expectEqual(h.library.screen, .unlocked)
    }

    @MainActor
    private static func testEnteringWithoutALockedVaultAsksForNothing() {
        let first = Harness(vault: false)
        first.appear(UUID())
        TestSupport.expectEqual(first.library.screen, .firstUse)
        let noPasscode = Harness(vault: false)
        noPasscode.notes.keyStore.deviceHasPasscode = false
        noPasscode.relaunch()
        noPasscode.appear(UUID())
        TestSupport.expectEqual(noPasscode.library.screen, .needsPasscode)
        let missing = Harness()
        missing.notes.record(["Invented note without its key"])
        missing.notes.keyStore.secret = nil
        missing.relaunch()
        missing.appear(UUID())
        TestSupport.expectEqual(missing.library.screen, .secretMissing)
        for h in [first, noPasscode, missing] {
            TestSupport.expectEqual(h.notes.keyStore.prompts, [])
            TestSupport.expectEqual(h.library.message, nil)
        }
    }

    @MainActor
    private static func testEditDuringAutosaveSavesLatestText() {
        let h = Harness()
        let id = h.notes.record(["Invented draft base"])
        h.unlock()
        h.library.open(id)
        h.library.edit("Invented draft v1")
        // Fire autosave without waiting for it to finish, then edit again before it completes.
        h.runScheduled(settle: false)
        h.library.edit("Invented draft v2")
        h.settle()
        // Autosave noticed the newer revision and scheduled a follow-up save.
        TestSupport.expectEqual(h.scheduled.count, 1)
        h.runScheduled()
        TestSupport.expectEqual(h.storedText(id), "Invented draft v2")
        // Now race an in-flight autosave against an immediate synchronous close().
        h.library.edit("Invented draft v3")
        h.runScheduled(settle: false)
        h.library.edit("Invented draft v4")
        h.library.close()
        h.settle()
        TestSupport.expectEqual(h.storedText(id), "Invented draft v4")
    }

    @MainActor
    private static func testRefreshStateWhileUnlockedUpdatesMetadataWithoutDroppingNotes() {
        let h = Harness()
        let id = h.notes.record(["Invented steady note"])
        h.unlock()
        TestSupport.expect(!h.library.hasRecoveryCode, "no recovery code yet")
        _ = try! h.notes.vault.makeRecoveryCode()
        var changes = 0
        h.library.onChange = { changes += 1 }
        h.library.refreshState()
        TestSupport.expect(h.library.hasRecoveryCode, "refreshState did not pick up recovery code")
        TestSupport.expectEqual(h.library.hits.map(\.note.id), [id])
        TestSupport.expectEqual(changes, 1)
        // A second refreshState with nothing changed fires no redundant onChange.
        h.library.refreshState()
        TestSupport.expectEqual(changes, 1)
    }

    @MainActor
    private static func testProvisionalTailReusesFormattedLiveSplit() {
        let notes = NoteFixture()
        try! notes.vault.makeVault()
        let host = FakeNoteHost(notes)
        var formatCalls = 0
        let library = NotesLibrary(vault: notes.vault, host: host, format: { pieces, before, after in
            formatCalls += 1
            return NoteFixture.format(pieces, before, after)
        })
        library.record()
        host.report(settled: "Invented opening words", provisional: "one")
        _ = library.liveText
        let callsAfterFirst = formatCalls
        for tail in ["one two", "one two three", "one two three four"] {
            host.report(settled: "", provisional: tail)
            let live = library.liveText
            TestSupport.expectEqual(live?.before, "Invented opening words")
            TestSupport.expectEqual(live?.provisional, " " + tail)
        }
        TestSupport.expectEqual(formatCalls, callsAfterFirst)
        host.end(.stopped)
        TestSupport.expect(TestSupport.waitUntil(timeout: 2) { !library.hasPendingBackgroundWork }, "merge never settled")
    }

    @MainActor
    private static func testEndedOpenNotePopulatesDraftBeforeMergeSettles() {
        let h = Harness()
        h.unlock()
        h.library.record()
        let id = h.library.openNoteID!
        h.host.report(settled: "Invented words to keep", provisional: "tail")
        h.host.end(.stopped)
        // Before background merge settles, the editor already has the note's text (no empty-editor flash).
        TestSupport.expectEqual(h.library.draft, "Invented words to keep")
        TestSupport.expectEqual(h.library.openNote?.isRecording, false)
        // Edits typed before the background merge finishes are preserved.
        h.library.edit("Invented words to keep, edited at once")
        h.settle()
        TestSupport.expectEqual(h.library.draft, "Invented words to keep, edited at once")
        h.library.close()
        TestSupport.expectEqual(h.storedText(id), "Invented words to keep, edited at once")
    }

    @MainActor
    private static func testNoteEndingDuringUnlockIsNotClobberedByStaleSnapshot() {
        let h = Harness()
        h.unlock()
        h.library.record()
        let id = h.library.openNoteID!
        h.host.report(settled: "Invented first words", provisional: "")
        h.library.lock()
        // While unlock authenticates off-main-actor, the recording ends on the main actor.
        let host = h.host
        h.notes.keyStore.whileAsking = {
            let done = DispatchSemaphore(value: 0)
            DispatchQueue.main.async {
                MainActor.assumeIsolated {
                    host.end(.stopped)
                    done.signal()
                }
            }
            done.wait()
        }
        h.unlock()
        TestSupport.expectEqual(h.library.state, .unlocked)
        TestSupport.expectEqual(h.library.openNoteID, id)
        TestSupport.expectEqual(h.library.openNote?.isRecording, false)
        TestSupport.expectEqual(h.library.draft, "Invented first words")
        TestSupport.expectEqual(h.library.hits.first?.note.isRecording, false)
    }

    private static func live(_ before: String, _ provisional: String, _ after: String) -> NoteLiveText {
        var text = NoteLiveText(note: Note(id: UUID(), text: "", body: "", created: Fixture.now, modified: Fixture.now,
                                           pendingRuns: []), provisional: "", format: NoteFixture.format)
        text.before = before
        text.provisional = provisional
        text.after = after
        return text
    }
}
