import Foundation

/// The records the keyboard's pass decides from, as last read (ARCHITECTURE.md, "Keyboard extension").
struct KeyboardStoreSnapshot: Equatable, Sendable {
    var status = StoreRead<HostStatus>.absent
    var intent = StoreRead<KeyboardIntent>.absent
    #if SORELLO_KEYBOARD_DICTATION
    var keyboardDictation = StoreRead<KeyboardDictationRecord>.absent
    #endif
}

/// The keyboard's polled reads of `status.json`, `intent.json` and, in an experiment build, `keyboard-dictation.json`.
/// Each file is `stat`ed first, and read and decoded again only when its device, inode, size or modification time has
/// changed. Every store write renames a new file into place, so a new record always has a new inode. An unreadable
/// read is never kept (a record protected while the device is locked reads once it unlocks). Not thread-safe: the
/// keyboard keeps one on its I/O queue.
struct KeyboardStoreReader {
    let store: SharedDictationStore
    private var status = CachedRead<HostStatus>()
    private var intent = CachedRead<KeyboardIntent>()
    #if SORELLO_KEYBOARD_DICTATION
    private var keyboardDictation = CachedRead<KeyboardDictationRecord>()
    #endif

    init(store: SharedDictationStore) {
        self.store = store
    }

    mutating func read() -> KeyboardStoreSnapshot {
        let store = self.store
        var snapshot = KeyboardStoreSnapshot()
        snapshot.status = status.read(at: store.statusURL, store.readStatus)
        snapshot.intent = intent.read(at: store.intentURL, store.readIntent)
        #if SORELLO_KEYBOARD_DICTATION
        snapshot.keyboardDictation = keyboardDictation.read(at: store.keyboardDictationURL, store.readKeyboardDictation)
        #endif
        return snapshot
    }
}

/// A file's identity and version as `stat` reports them.
private struct FileStamp: Equatable {
    var device: dev_t
    var inode: ino_t
    var size: off_t
    var seconds: Int
    var nanoseconds: Int

    init(_ info: stat) {
        device = info.st_dev
        inode = info.st_ino
        size = info.st_size
        seconds = info.st_mtimespec.tv_sec
        nanoseconds = info.st_mtimespec.tv_nsec
    }
}

private struct CachedRead<Value> {
    private var stamp: FileStamp?
    private var last = StoreRead<Value>.absent

    mutating func read(at url: URL, _ reading: () -> StoreRead<Value>) -> StoreRead<Value> {
        var info = stat()
        guard stat(url.path, &info) == 0 else {
            stamp = nil
            last = errno == ENOENT ? .absent : reading()
            return last
        }
        let current = FileStamp(info)
        if current == stamp { return last }
        last = reading()
        switch last {
        case .value, .incompatible: stamp = current
        // Gone between the stat and the read, or not readable now: read again next time.
        case .absent, .unreadable: stamp = nil
        }
        return last
    }
}

/// Keeps the keyboard's background reads from piling up: one runs at a time, and any number of requests made while it
/// runs become one more read after it. A read that a newer one superseded (a tap's own read, right after its write)
/// is dropped, so an older snapshot never replaces a newer one. Pure; the keyboard keeps one on the main thread.
struct CoalescedReads: Equatable, Sendable {
    struct Finish: Equatable, Sendable {
        /// The finished read is the newest: apply it.
        var useResult: Bool
        /// Start another read now; the caller must, or requests stop starting reads.
        var startAnother: Bool
    }

    private var running = false
    private var pending = false
    private var superseded = false

    /// A read is wanted. True: start one now; false: one runs, and another follows it.
    mutating func request() -> Bool {
        guard !running else {
            pending = true
            return false
        }
        running = true
        return true
    }

    /// A newer read ran on another path: the one in flight, if any, is dropped, and another follows it.
    mutating func supersede() {
        guard running else { return }
        superseded = true
        pending = true
    }

    /// The read started last has finished.
    mutating func finish() -> Finish {
        let finish = Finish(useResult: !superseded, startAnother: pending)
        running = pending
        pending = false
        superseded = false
        return finish
    }
}
