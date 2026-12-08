import Foundation

/// The keyboard's polled reads (ARCHITECTURE.md, "Keyboard extension"): `KeyboardStoreReader` decodes a record only
/// when its file changed, and `CoalescedReads` keeps the background reads from piling up.
enum KeyboardStoreReaderTests {
    static var tests: [TestCase] {
        [
            ("readsEveryPolledRecord", testReadsEveryPolledRecord),
            ("missingFilesReadAsAbsent", testMissingFilesReadAsAbsent),
            ("anUnchangedFileIsNotReadAgain", testAnUnchangedFileIsNotReadAgain),
            ("aRewriteIsReadEvenAtTheSameSizeAndDate", testARewriteIsReadEvenAtTheSameSizeAndDate),
            ("anUnreadableFileIsReadAgain", testAnUnreadableFileIsReadAgain),
            ("aRemovedFileReadsAsAbsent", testARemovedFileReadsAsAbsent),
            ("anIncompatibleRecordStaysIncompatible", testAnIncompatibleRecordStaysIncompatible),
            ("oneReadRunsAtATime", testOneReadRunsAtATime),
            ("requestsDuringAReadRunOneMore", testRequestsDuringAReadRunOneMore),
            ("aNewerReadDropsTheReadInFlight", testANewerReadDropsTheReadInFlight),
            ("supersedingWithNoReadInFlightChangesNothing", testSupersedingWithNoReadInFlightChangesNothing),
            ("aSupersededReadIsFollowedByOneRead", testASupersededReadIsFollowedByOneRead),
        ]
    }

    private static func withStore(_ body: (SharedDictationStore) -> Void) {
        let root = TestSupport.makeTemporaryDirectory()
        defer { try? FileManager.default.removeItem(at: root) }
        body(SharedDictationStore(directory: SharedDictationStore.directory(inContainer: root)))
    }

    private static func modificationTime(of url: URL) -> timespec {
        var info = stat()
        precondition(stat(url.path, &info) == 0)
        return info.st_mtimespec
    }

    private static func setModificationTime(_ time: timespec, of url: URL) {
        var times = [time, time]
        precondition(utimensat(AT_FDCWD, url.path, &times, 0) == 0)
    }

    /// Rewrites the file's bytes in place, keeping its inode, size and modification time.
    private static func overwriteInPlace(_ url: URL, with data: Data) {
        let time = modificationTime(of: url)
        let handle = try! FileHandle(forWritingTo: url)
        try! handle.write(contentsOf: data)
        try! handle.close()
        setModificationTime(time, of: url)
    }

    private static func testReadsEveryPolledRecord() {
        withStore { store in
            let status = Fixture.status(dictation: Fixture.dictation(.recording))
            try! store.writeStatus(status)
            try! store.writeIntent(Fixture.intent(.record))
            let record = KeyboardDictationRecord(attemptID: Fixture.requestID, processID: Fixture.instanceID,
                                                 tappedAt: Fixture.now, iosVersion: "27.0", warm: false)
            try! store.writeKeyboardDictation(record)
            var reader = KeyboardStoreReader(store: store)
            let snapshot = reader.read()
            TestSupport.expectEqual(snapshot.status, .value(status))
            TestSupport.expectEqual(snapshot.intent, .value(Fixture.intent(.record)))
            TestSupport.expectEqual(snapshot.keyboardDictation, store.readKeyboardDictation())
            TestSupport.expect(snapshot.keyboardDictation.value != nil, "record not read")
        }
    }

    private static func testMissingFilesReadAsAbsent() {
        withStore { store in
            var reader = KeyboardStoreReader(store: store)
            TestSupport.expectEqual(reader.read(), KeyboardStoreSnapshot())
            TestSupport.expectEqual(reader.read(), KeyboardStoreSnapshot())
            TestSupport.expect(!FileManager.default.fileExists(atPath: store.directory.path), "reader created directory")
        }
    }

    /// The stamp is the file's device, inode, size and modification time: bytes changed under all four are not seen.
    private static func testAnUnchangedFileIsNotReadAgain() {
        withStore { store in
            try! store.writeIntent(Fixture.intent(.record))
            var reader = KeyboardStoreReader(store: store)
            TestSupport.expectEqual(reader.read().intent, .value(Fixture.intent(.record)))
            let original = try! Data(contentsOf: store.intentURL)
            overwriteInPlace(store.intentURL, with: Data(repeating: UInt8(ascii: " "), count: original.count))
            TestSupport.expectEqual(store.readIntent(), .unreadable)
            TestSupport.expectEqual(reader.read().intent, .value(Fixture.intent(.record)))
            // Any write through the store is an atomic rename, which the reader sees.
            try! store.writeIntent(Fixture.intent(.finish))
            TestSupport.expectEqual(reader.read().intent, .value(Fixture.intent(.finish)))
        }
    }

    /// Every write renames a new file over the old one, so even a record of the same size, dated the same to the
    /// nanosecond, has another inode and is read.
    private static func testARewriteIsReadEvenAtTheSameSizeAndDate() {
        withStore { store in
            try! store.writeIntent(Fixture.intent(.record, Fixture.requestID))
            var reader = KeyboardStoreReader(store: store)
            _ = reader.read()
            let time = modificationTime(of: store.intentURL)
            let size = try! Data(contentsOf: store.intentURL).count
            try! store.writeIntent(Fixture.intent(.record, Fixture.otherRequestID))
            setModificationTime(time, of: store.intentURL)
            TestSupport.expectEqual(try! Data(contentsOf: store.intentURL).count, size)
            TestSupport.expectEqual(reader.read().intent, .value(Fixture.intent(.record, Fixture.otherRequestID)))
        }
    }

    /// An unreadable read is never kept: a record protected while the device is locked reads once it unlocks, though
    /// its stamp has not changed.
    private static func testAnUnreadableFileIsReadAgain() {
        withStore { store in
            try! store.writeIntent(Fixture.intent(.record))
            var reader = KeyboardStoreReader(store: store)
            try! FileManager.default.setAttributes([.posixPermissions: 0o000], ofItemAtPath: store.intentURL.path)
            TestSupport.expectEqual(reader.read().intent, .unreadable)
            try! FileManager.default.setAttributes([.posixPermissions: 0o644], ofItemAtPath: store.intentURL.path)
            TestSupport.expectEqual(reader.read().intent, .value(Fixture.intent(.record)))
        }
    }

    private static func testARemovedFileReadsAsAbsent() {
        withStore { store in
            try! store.writeStatus(Fixture.status())
            var reader = KeyboardStoreReader(store: store)
            TestSupport.expectEqual(reader.read().status, .value(Fixture.status()))
            try! FileManager.default.removeItem(at: store.statusURL)
            TestSupport.expectEqual(reader.read().status, .absent)
            try! store.writeStatus(Fixture.status(.inactive))
            TestSupport.expectEqual(reader.read().status, .value(Fixture.status(.inactive)))
        }
    }

    private static func testAnIncompatibleRecordStaysIncompatible() {
        withStore { store in
            try! FileManager.default.createDirectory(at: store.directory, withIntermediateDirectories: true)
            try! Data(#"{"schema":999}"#.utf8).write(to: store.statusURL)
            var reader = KeyboardStoreReader(store: store)
            TestSupport.expectEqual(reader.read().status, .incompatible)
            TestSupport.expectEqual(reader.read().status, .incompatible)
        }
    }

    private static func testOneReadRunsAtATime() {
        var reads = CoalescedReads()
        TestSupport.expect(reads.request(), "the first request starts a read")
        TestSupport.expect(!reads.request(), "a second read started while one runs")
        TestSupport.expectEqual(reads.finish(), CoalescedReads.Finish(useResult: true, startAnother: true))
        TestSupport.expectEqual(reads.finish(), CoalescedReads.Finish(useResult: true, startAnother: false))
        TestSupport.expect(reads.request(), "a request after the last read finished starts one")
    }

    private static func testRequestsDuringAReadRunOneMore() {
        var reads = CoalescedReads()
        _ = reads.request()
        for _ in 0..<50 { TestSupport.expect(!reads.request(), "a read started while one runs") }
        TestSupport.expectEqual(reads.finish(), CoalescedReads.Finish(useResult: true, startAnother: true))
        TestSupport.expect(!reads.request(), "a read started while the follow-up runs")
        TestSupport.expectEqual(reads.finish(), CoalescedReads.Finish(useResult: true, startAnother: true))
        TestSupport.expectEqual(reads.finish(), CoalescedReads.Finish(useResult: true, startAnother: false))
    }

    /// A newer read ran on another path (a tap reads right after its write): the read in flight may have read the files
    /// before that write, so its result is dropped and another read follows.
    private static func testANewerReadDropsTheReadInFlight() {
        var reads = CoalescedReads()
        _ = reads.request()
        reads.supersede()
        TestSupport.expectEqual(reads.finish(), CoalescedReads.Finish(useResult: false, startAnother: true))
        TestSupport.expectEqual(reads.finish(), CoalescedReads.Finish(useResult: true, startAnother: false))
    }

    private static func testSupersedingWithNoReadInFlightChangesNothing() {
        var reads = CoalescedReads()
        reads.supersede()
        TestSupport.expect(reads.request(), "a write blocked the next read")
        TestSupport.expectEqual(reads.finish(), CoalescedReads.Finish(useResult: true, startAnother: false))
    }

    /// However many newer reads and requests come while one runs, exactly one read follows it, and that one is used.
    private static func testASupersededReadIsFollowedByOneRead() {
        var reads = CoalescedReads()
        _ = reads.request()
        reads.supersede()
        TestSupport.expect(!reads.request(), "a read started while one runs")
        reads.supersede()
        TestSupport.expectEqual(reads.finish(), CoalescedReads.Finish(useResult: false, startAnother: true))
        TestSupport.expectEqual(reads.finish(), CoalescedReads.Finish(useResult: true, startAnother: false))
        TestSupport.expect(reads.request(), "reads stopped starting")
    }
}
