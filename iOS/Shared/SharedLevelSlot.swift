import Foundation
import Synchronization

/// One live recording audio-level sample carried by the shared-memory level slot (ARCHITECTURE.md, "Files").
/// Content-free: holds only seqlock sequence, host run and request identity, clamped level (0...1), and timestamp.
struct SharedLevelSample: Equatable, Sendable {
    var sequence: UInt64
    var hostRunID: UUID
    var requestID: UUID
    var level: Float
    var updatedAt: Date
}

/// Binary layout and helpers for `level.shm` (64 bytes = 8 × `UInt64`, one ARM64 cache line).
enum SharedLevelSlotLayout {
    static let fileName = "level.shm"
    static let byteCount = 64
    /// ASCII "SRLV" + format version 1.
    static let header: UInt64 = 0x5352_4C56_0000_0001
    static let activeFlag: UInt64 = 1 << 32
    static let maxReadAttempts = 4

    static func split(_ id: UUID) -> (UInt64, UInt64) {
        withUnsafeBytes(of: id.uuid) { raw in
            var hi: UInt64 = 0
            var lo: UInt64 = 0
            for i in 0 ..< 8 { hi = (hi << 8) | UInt64(raw[i]) }
            for i in 8 ..< 16 { lo = (lo << 8) | UInt64(raw[i]) }
            return (hi, lo)
        }
    }

    static func combine(_ hi: UInt64, _ lo: UInt64) -> UUID {
        var bytes: uuid_t = (0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0)
        withUnsafeMutableBytes(of: &bytes) { raw in
            for i in 0 ..< 8 { raw[i] = UInt8(truncatingIfNeeded: hi >> ((7 - i) * 8)) }
            for i in 0 ..< 8 { raw[8 + i] = UInt8(truncatingIfNeeded: lo >> ((7 - i) * 8)) }
        }
        return UUID(uuid: bytes)
    }

    static func sanitize(_ level: Float) -> Float {
        level.isFinite ? min(max(level, 0), 1) : 0
    }

    @inline(__always)
    static func word(_ base: UnsafeMutableRawPointer, _ index: Int) -> UnsafeMutablePointer<Atomic<UInt64>> {
        base.advanced(by: index * MemoryLayout<UInt64>.stride).assumingMemoryBound(to: Atomic<UInt64>.self)
    }
}

/// Host-side writer for the `mmap` shared-memory audio level slot (`level.shm`).
/// Single writer process; writes are lock-free seqlock updates directly into shared memory with zero disk rewrites
/// or Darwin notifications per 10 Hz sample.
final class SharedLevelWriter: @unchecked Sendable {
    let url: URL
    private let files: AtomicRecordFiles
    private let lock = NSLock()
    private var mapping: UnsafeMutableRawPointer?

    init(directory: URL, stagingSuffix: String = SharedDictationStore.stagingSuffix) {
        self.url = directory.appendingPathComponent(SharedLevelSlotLayout.fileName, isDirectory: false)
        self.files = AtomicRecordFiles(directory: directory, stagingSuffix: stagingSuffix)
    }

    deinit {
        if let mapping {
            munmap(mapping, SharedLevelSlotLayout.byteCount)
        }
    }

    /// Publishes one live recording level sample into shared memory. Returns false if the slot could not be mapped.
    @discardableResult
    func write(hostRunID: UUID, requestID: UUID, level: Float, at now: Date) -> Bool {
        lock.withLock {
            guard let base = ensureMapped() else { return false }
            let (runHi, runLo) = SharedLevelSlotLayout.split(hostRunID)
            let (reqHi, reqLo) = SharedLevelSlotLayout.split(requestID)
            let sanitized = SharedLevelSlotLayout.sanitize(level)
            let payload = UInt64(sanitized.bitPattern) | SharedLevelSlotLayout.activeFlag
            seqlockStore(base: base, runHi: runHi, runLo: runLo, reqHi: reqHi, reqLo: reqLo,
                         timestampBits: now.timeIntervalSinceReferenceDate.bitPattern, levelAndFlags: payload)
            return true
        }
    }

    /// Marks the slot inactive (level 0) without creating `level.shm` if it does not already exist on disk.
    func clear() {
        lock.withLock {
            guard mapping != nil || FileManager.default.fileExists(atPath: url.path),
                  let base = ensureMapped() else { return }
            seqlockStore(base: base, runHi: 0, runLo: 0, reqHi: 0, reqLo: 0, timestampBits: 0, levelAndFlags: 0)
        }
    }

    private func seqlockStore(base: UnsafeMutableRawPointer, runHi: UInt64, runLo: UInt64,
                              reqHi: UInt64, reqLo: UInt64, timestampBits: UInt64, levelAndFlags: UInt64) {
        let seq = SharedLevelSlotLayout.word(base, 1)
        let current = seq.pointee.load(ordering: .relaxed)
        // Odd sequence marks a write in progress; recover cleanly if an earlier process crashed on an odd count.
        let odd = (current & 1) == 0 ? (current &+ 1) : current
        seq.pointee.store(odd, ordering: .relaxed)
        atomicMemoryFence(ordering: .releasing)
        SharedLevelSlotLayout.word(base, 0).pointee.store(SharedLevelSlotLayout.header, ordering: .relaxed)
        SharedLevelSlotLayout.word(base, 2).pointee.store(runHi, ordering: .relaxed)
        SharedLevelSlotLayout.word(base, 3).pointee.store(runLo, ordering: .relaxed)
        SharedLevelSlotLayout.word(base, 4).pointee.store(reqHi, ordering: .relaxed)
        SharedLevelSlotLayout.word(base, 5).pointee.store(reqLo, ordering: .relaxed)
        SharedLevelSlotLayout.word(base, 6).pointee.store(timestampBits, ordering: .relaxed)
        SharedLevelSlotLayout.word(base, 7).pointee.store(levelAndFlags, ordering: .relaxed)
        let nextEven = odd &+ 1
        seq.pointee.store(nextEven == 0 ? 2 : nextEven, ordering: .releasing)
    }

    private func ensureMapped() -> UnsafeMutableRawPointer? {
        if let mapping { return mapping }
        var st = stat()
        let needsCreate = lstat(url.path, &st) != 0
            || (st.st_mode & S_IFMT) != S_IFREG
            || st.st_size != SharedLevelSlotLayout.byteCount
        if needsCreate {
            // Stage 64 zero bytes with Class C protection and rename atomically so no partial/0-byte file can exist.
            let zero = Data(count: SharedLevelSlotLayout.byteCount)
            do {
                try files.write(zero, to: url, protection: .completeFileProtectionUntilFirstUserAuthentication)
            } catch {
                return nil
            }
            var values = URLResourceValues()
            values.isExcludedFromBackup = true
            var fileURL = url
            try? fileURL.setResourceValues(values)
        }
        let fd = open(url.path, O_RDWR | O_NOFOLLOW)
        guard fd >= 0 else { return nil }
        defer { close(fd) }
        var opened = stat()
        guard fstat(fd, &opened) == 0,
              (opened.st_mode & S_IFMT) == S_IFREG,
              opened.st_size == SharedLevelSlotLayout.byteCount else { return nil }
        let ptr = mmap(nil, SharedLevelSlotLayout.byteCount, PROT_READ | PROT_WRITE, MAP_SHARED, fd, 0)
        guard let ptr, ptr != MAP_FAILED else { return nil }
        mapping = ptr
        return ptr
    }
}

/// Keyboard-side read-only reader for the `mmap` shared-memory audio level slot (`level.shm`).
/// Never creates files or directories. Reads are lock-free seqlock loads from mapped memory with zero syscalls in
/// steady state; remaps automatically if the host recreates `level.shm`.
final class SharedLevelReader: @unchecked Sendable {
    let url: URL
    private let lock = NSLock()
    private var mapping: UnsafeMutableRawPointer?
    private var mappedDevice: dev_t = 0
    private var mappedInode: ino_t = 0

    init(directory: URL) {
        self.url = directory.appendingPathComponent(SharedLevelSlotLayout.fileName, isDirectory: false)
    }

    deinit {
        if let mapping {
            munmap(mapping, SharedLevelSlotLayout.byteCount)
        }
    }

    /// Reads the latest consistent active level sample, or nil when absent, inactive, or mid-write.
    /// When `expectedHostRunID` is given and the mapped slot carries a different run (or is inactive), checks once
    /// whether `level.shm` was recreated under a new inode and remaps if so.
    func read(expectedHostRunID: UUID? = nil) -> SharedLevelSample? {
        lock.withLock {
            if mapping == nil { openAndMap() }
            guard let base = mapping else { return nil }
            let sample = seqlockLoad(base: base)
            if let expectedHostRunID, sample?.hostRunID != expectedHostRunID {
                if remapIfInodeChanged(), let refreshed = mapping {
                    return seqlockLoad(base: refreshed)
                }
            }
            return sample
        }
    }

    /// Unmaps the shared memory (called when the keyboard hides).
    func close() {
        lock.withLock { unmap() }
    }

    private func seqlockLoad(base: UnsafeMutableRawPointer) -> SharedLevelSample? {
        let seq = SharedLevelSlotLayout.word(base, 1)
        for _ in 0 ..< SharedLevelSlotLayout.maxReadAttempts {
            let s1 = seq.pointee.load(ordering: .acquiring)
            guard s1 != 0, (s1 & 1) == 0 else { continue }
            let header = SharedLevelSlotLayout.word(base, 0).pointee.load(ordering: .relaxed)
            guard header == SharedLevelSlotLayout.header else { return nil }
            let runHi = SharedLevelSlotLayout.word(base, 2).pointee.load(ordering: .relaxed)
            let runLo = SharedLevelSlotLayout.word(base, 3).pointee.load(ordering: .relaxed)
            let reqHi = SharedLevelSlotLayout.word(base, 4).pointee.load(ordering: .relaxed)
            let reqLo = SharedLevelSlotLayout.word(base, 5).pointee.load(ordering: .relaxed)
            let timestampBits = SharedLevelSlotLayout.word(base, 6).pointee.load(ordering: .relaxed)
            let levelAndFlags = SharedLevelSlotLayout.word(base, 7).pointee.load(ordering: .relaxed)
            atomicMemoryFence(ordering: .acquiring)
            let s2 = seq.pointee.load(ordering: .relaxed)
            if s1 == s2 {
                guard (levelAndFlags & SharedLevelSlotLayout.activeFlag) != 0 else { return nil }
                let seconds = Double(bitPattern: timestampBits)
                guard seconds.isFinite else { return nil }
                let rawLevel = Float(bitPattern: UInt32(truncatingIfNeeded: levelAndFlags))
                let timestamp = Date(timeIntervalSinceReferenceDate: seconds)
                return SharedLevelSample(sequence: s1,
                                         hostRunID: SharedLevelSlotLayout.combine(runHi, runLo),
                                         requestID: SharedLevelSlotLayout.combine(reqHi, reqLo),
                                         level: SharedLevelSlotLayout.sanitize(rawLevel),
                                         updatedAt: timestamp)
            }
        }
        return nil
    }

    @discardableResult
    private func openAndMap() -> Bool {
        let fd = open(url.path, O_RDONLY | O_NOFOLLOW)
        guard fd >= 0 else { return false }
        defer { Darwin.close(fd) }
        var st = stat()
        guard fstat(fd, &st) == 0,
              (st.st_mode & S_IFMT) == S_IFREG,
              st.st_size >= SharedLevelSlotLayout.byteCount else { return false }
        let ptr = mmap(nil, SharedLevelSlotLayout.byteCount, PROT_READ, MAP_SHARED, fd, 0)
        guard let ptr, ptr != MAP_FAILED else { return false }
        mapping = ptr
        mappedDevice = st.st_dev
        mappedInode = st.st_ino
        return true
    }

    private func remapIfInodeChanged() -> Bool {
        var st = stat()
        guard stat(url.path, &st) == 0 else { return false }
        guard st.st_dev != mappedDevice || st.st_ino != mappedInode else { return false }
        unmap()
        return openAndMap()
    }

    private func unmap() {
        if let mapping {
            munmap(mapping, SharedLevelSlotLayout.byteCount)
            self.mapping = nil
            mappedDevice = 0
            mappedInode = 0
        }
    }
}
