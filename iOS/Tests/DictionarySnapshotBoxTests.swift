import DictionaryKit
import Foundation

/// The snapshot a transcription decodes with (ARCHITECTURE.md, "Custom dictionary", Decoding): before the first set it
/// waits for the library's load, and a snapshot set meanwhile is neither delayed nor overwritten. Words are invented.
enum DictionarySnapshotBoxTests {
    static var tests: [TestCase] {
        [
            ("withNothingItIsEmpty", testWithNothingItIsEmpty),
            ("aReadBeforeTheFirstSetWaitsForTheLoad", testAReadBeforeTheFirstSetWaitsForTheLoad),
            ("aSetBeforeTheFirstReadNeverWaits", testASetBeforeTheFirstReadNeverWaits),
            ("aSetDuringAWaitingReadIsKept", testASetDuringAWaitingReadIsKept),
        ]
    }

    private static let loaded = DictionarySnapshot(revision: 1, entries: [DictionaryEntry(text: "Zorblax", strength: 2)])
    private static let edited = DictionarySnapshot(revision: 2, entries: [DictionaryEntry(text: "Quint", strength: 1)])

    /// A load that waits for `gate`, counting how often it runs.
    private final class Load: Sendable {
        let gate = DispatchSemaphore(value: 0)
        let runs = Locked(0)

        func snapshot() -> DictionarySnapshot {
            runs.update { $0 += 1 }
            gate.wait()
            return DictionarySnapshotBoxTests.loaded
        }
    }

    private static func testWithNothingItIsEmpty() {
        TestSupport.expectEqual(DictionarySnapshotBox().current, .empty)
    }

    private static func testAReadBeforeTheFirstSetWaitsForTheLoad() {
        let box = DictionarySnapshotBox()
        let load = Load()
        box.useLoaded { load.snapshot() }
        DispatchQueue.global().asyncAfter(deadline: .now() + 0.05) { load.gate.signal() }
        let read = Locked<DictionarySnapshot?>(nil)
        Concurrently.withTimeout(5, "the read never returned") { read.update { $0 = box.current } }
        TestSupport.expectEqual(read.current, loaded)
        TestSupport.expectEqual(box.current, loaded)
        TestSupport.expectEqual(load.runs.current, 1)
    }

    private static func testASetBeforeTheFirstReadNeverWaits() {
        let box = DictionarySnapshotBox()
        let load = Load()
        box.useLoaded { load.snapshot() }
        box.set(edited)
        TestSupport.expectEqual(box.current, edited)
        // A load handed over after a snapshot is set changes nothing.
        box.useLoaded { load.snapshot() }
        TestSupport.expectEqual(box.current, edited)
        TestSupport.expectEqual(load.runs.current, 0)
    }

    /// An edit's snapshot, set while a transcription's read waits for the load, is not held up by it and is what the
    /// box keeps: the as-loaded copy the read made never replaces it.
    private static func testASetDuringAWaitingReadIsKept() {
        let box = DictionarySnapshotBox()
        let load = Load()
        box.useLoaded { load.snapshot() }
        let read = Locked<DictionarySnapshot?>(nil)
        let readDone = DispatchSemaphore(value: 0)
        Thread {
            read.update { $0 = box.current }
            readDone.signal()
        }.start()
        TestSupport.expect(TestSupport.waitUntil(timeout: 2) { load.runs.current == 1 }, "the read never began the load")
        // Released later from another thread, so a set that waited for the load would show as a delay, not a hang.
        DispatchQueue.global().asyncAfter(deadline: .now() + 1) { load.gate.signal() }
        let start = Date()
        box.set(edited)
        TestSupport.expect(Date().timeIntervalSince(start) < 0.5, "the set waited for the load")
        TestSupport.expect(readDone.wait(timeout: .now() + 5) == .success, "the read never returned")
        TestSupport.expectEqual(read.current, edited)
        TestSupport.expectEqual(box.current, edited)
    }
}
