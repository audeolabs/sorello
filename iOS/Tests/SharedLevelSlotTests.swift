import Foundation

/// Shared-memory `mmap` level slot (`level.shm`; ARCHITECTURE.md, "Files"): content-free 64-byte seqlock
/// for 10 Hz recording audio levels between host and keyboard without disk rewrites or Darwin wakeups.
enum SharedLevelSlotTests {
    static var tests: [TestCase] {
        [
            ("missingSlotReadsNilWithoutCreatingDirectory", testMissingSlotReadsNilWithoutCreatingDirectory),
            ("writesAndReadsSanitizedLevelSamples", testWritesAndReadsSanitizedLevelSamples),
            ("clearMarksSlotInactiveWithoutCreatingMissingFile", testClearMarksSlotInactiveWithoutCreatingMissingFile),
            ("readerRemapsWhenFileIsRecreated", testReaderRemapsWhenFileIsRecreated),
            ("concurrentWriterAndReaderNeverSeeTornSample", testConcurrentWriterAndReaderNeverSeeTornSample),
        ]
    }

    private static func withDirectory(_ body: (URL) -> Void) {
        let root = TestSupport.makeTemporaryDirectory()
        defer { try? FileManager.default.removeItem(at: root) }
        body(root.appendingPathComponent("SorelloDictation", isDirectory: true))
    }

    private static func testMissingSlotReadsNilWithoutCreatingDirectory() {
        withDirectory { directory in
            let store = SharedDictationStore(directory: directory)
            let reader = store.makeLevelReader()
            TestSupport.expectEqual(reader.read(), nil)
            TestSupport.expectEqual(reader.read(expectedHostRunID: Fixture.hostRunID), nil)
            TestSupport.expect(!FileManager.default.fileExists(atPath: directory.path), "reader created directory")
        }
    }

    private static func testWritesAndReadsSanitizedLevelSamples() {
        withDirectory { directory in
            let store = SharedDictationStore(directory: directory)
            let writer = store.makeLevelWriter()
            let reader = store.makeLevelReader()

            var lastSeq: UInt64 = 0
            for (index, pair) in [(Float.nan, Float(0)), (.infinity, 0), (-0.4, 0), (1.8, 1), (0.37, 0.37)].enumerated() {
                let ts = Fixture.now.addingTimeInterval(Double(index) * 0.1)
                TestSupport.expect(writer.write(hostRunID: Fixture.hostRunID, requestID: Fixture.requestID,
                                                level: pair.0, at: ts), "write failed")
                let sample = reader.read(expectedHostRunID: Fixture.hostRunID)
                TestSupport.expect(sample != nil, "missing sample at \(index)")
                if let sample {
                    TestSupport.expect(sample.sequence > lastSeq, "sequence did not advance")
                    TestSupport.expectEqual(sample.sequence & 1, 0)
                    lastSeq = sample.sequence
                    TestSupport.expectEqual(sample.hostRunID, Fixture.hostRunID)
                    TestSupport.expectEqual(sample.requestID, Fixture.requestID)
                    TestSupport.expectEqual(sample.level, pair.1)
                    TestSupport.expectEqual(sample.updatedAt, ts)
                }
            }

            let values = try! store.levelURL.resourceValues(forKeys: [.isExcludedFromBackupKey, .fileSizeKey])
            TestSupport.expectEqual(values.isExcludedFromBackup, true)
            TestSupport.expectEqual(values.fileSize, SharedLevelSlotLayout.byteCount)
        }
    }

    private static func testClearMarksSlotInactiveWithoutCreatingMissingFile() {
        withDirectory { directory in
            let store = SharedDictationStore(directory: directory)
            let writer = store.makeLevelWriter()
            let reader = store.makeLevelReader()

            writer.clear()
            TestSupport.expect(!FileManager.default.fileExists(atPath: store.levelURL.path), "clear created level.shm")

            writer.write(hostRunID: Fixture.hostRunID, requestID: Fixture.requestID, level: 0.6, at: Fixture.now)
            TestSupport.expectEqual(reader.read()?.level, 0.6)
            writer.clear()
            TestSupport.expectEqual(reader.read(), nil)
        }
    }

    private static func testReaderRemapsWhenFileIsRecreated() {
        withDirectory { directory in
            let store = SharedDictationStore(directory: directory)
            let writer1 = store.makeLevelWriter()
            let reader = store.makeLevelReader()

            writer1.write(hostRunID: Fixture.hostRunID, requestID: Fixture.requestID, level: 0.2, at: Fixture.now)
            TestSupport.expectEqual(reader.read(expectedHostRunID: Fixture.hostRunID)?.level, 0.2)

            // Recreate level.shm with a fresh inode (for example after cleanup or a corrupt/short file).
            try! FileManager.default.removeItem(at: store.levelURL)
            let writer2 = store.makeLevelWriter()
            writer2.write(hostRunID: Fixture.otherHostRunID, requestID: Fixture.otherRequestID, level: 0.85,
                          at: Fixture.now + 1)

            let refreshed = reader.read(expectedHostRunID: Fixture.otherHostRunID)
            TestSupport.expectEqual(refreshed?.hostRunID, Fixture.otherHostRunID)
            TestSupport.expectEqual(refreshed?.requestID, Fixture.otherRequestID)
            TestSupport.expectEqual(refreshed?.level, 0.85)
        }
    }

    /// A writer rapidly updating `(requestID, level, timestamp)` across 2,000 samples while a reader spins on
    /// another thread must never observe a torn combination from two different writes.
    private static func testConcurrentWriterAndReaderNeverSeeTornSample() {
        withDirectory { directory in
            let store = SharedDictationStore(directory: directory)
            let writer = store.makeLevelWriter()
            let reader = store.makeLevelReader()
            let count = 2_000
            let pairs: [(id: UUID, level: Float, at: Date)] = (0 ..< count).map { i in
                (UUID(uuidString: String(format: "00000000-0000-4000-8000-%012d", i + 1))!,
                 Float(i % 100) / 100.0,
                 Fixture.now.addingTimeInterval(Double(i)))
            }
            writer.write(hostRunID: Fixture.hostRunID, requestID: pairs[0].id, level: pairs[0].level, at: pairs[0].at)

            let finished = Locked(false)
            let reads = Locked(0)
            let failures = Locked<[String]>([])
            let lookup = Dictionary(uniqueKeysWithValues: pairs.enumerated().map { ($0.element.id, $0.offset) })

            Concurrently.run(2) { thread in
                if thread == 0 {
                    for item in pairs {
                        writer.write(hostRunID: Fixture.hostRunID, requestID: item.id, level: item.level, at: item.at)
                    }
                    finished.update { $0 = true }
                } else {
                    var lastSequence: UInt64 = 0
                    while !finished.current {
                        guard let sample = reader.read(expectedHostRunID: Fixture.hostRunID) else { continue }
                        reads.update { $0 += 1 }
                        if sample.sequence < lastSequence {
                            failures.update { $0.append("sequence regressed \(sample.sequence) < \(lastSequence)") }
                        }
                        lastSequence = sample.sequence
                        guard let index = lookup[sample.requestID] else {
                            failures.update { $0.append("unknown requestID \(sample.requestID)") }
                            continue
                        }
                        let expected = pairs[index]
                        if sample.level != expected.level || sample.updatedAt != expected.at {
                            failures.update { $0.append("torn read at index \(index): got \(sample.level)/\(sample.updatedAt)") }
                        }
                    }
                }
            }

            TestSupport.expectEqual(failures.current, [])
            TestSupport.expect(reads.current > 0, "reader never overlapped writer")
            let final = reader.read(expectedHostRunID: Fixture.hostRunID)
            TestSupport.expectEqual(final?.requestID, pairs.last?.id)
            TestSupport.expectEqual(final?.level, pairs.last?.level)
        }
    }
}
