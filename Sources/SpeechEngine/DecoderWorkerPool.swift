import Accelerate
import Darwin
import os
import Synchronization

/// Read-only lifecycle counters for a worker pool instance so teardown tests can prove workers started and exited.
final class DecoderWorkerStats: Sendable {
    private let startedCount = Atomic<Int>(0)
    private let exitedCount = Atomic<Int>(0)

    var started: Int { startedCount.load(ordering: .acquiring) }
    var exited: Int { exitedCount.load(ordering: .acquiring) }

    func recordStart() { startedCount.add(1, ordering: .releasing) }
    func recordExit() { exitedCount.add(1, ordering: .releasing) }
}

/// Shared worker synchronization state, held separately from `DecoderWorkerPool` so worker threads never retain their
/// owning pool and `DecoderWorkerPool.deinit` always runs and joins every thread before `PoolState` deinitializes.
/// Safe: `jobState` is guarded by `OSAllocatedUnfairLock`; condition-variable waits and lifecycle transitions are
/// guarded by `waitLock`; `epoch`/`waitingWorkers` and `doneChunks`/`callerWaiting` use sequentially consistent Dekker
/// pairs so fast-path dispatches avoid taking `waitLock` while stalled callers/workers block without lost wakeups.
private final class PoolState: @unchecked Sendable {
    typealias Job = DecoderWorkerPool.Job

    struct JobState {
        var job = Job()
        var nextChunk = 0
        var totalChunks = 0
    }

    let jobState = OSAllocatedUnfairLock(uncheckedState: JobState())
    let waitLock: UnsafeMutablePointer<pthread_mutex_t>
    let workCond: UnsafeMutablePointer<pthread_cond_t>
    let doneCond: UnsafeMutablePointer<pthread_cond_t>
    // 0 = parked, 1 = active, 2 = stopping
    let lifecycle = Atomic<UInt32>(0)
    let epoch = Atomic<UInt64>(0)
    let waitingWorkers = Atomic<Int>(0)
    let doneChunks = Atomic<Int>(0)
    let callerWaiting = Atomic<Bool>(false)
    let stats = DecoderWorkerStats()

    init() {
        waitLock = .allocate(capacity: 1)
        workCond = .allocate(capacity: 1)
        doneCond = .allocate(capacity: 1)
        waitLock.initialize(to: pthread_mutex_t())
        workCond.initialize(to: pthread_cond_t())
        doneCond.initialize(to: pthread_cond_t())
        pthread_mutex_init(waitLock, nil)
        pthread_cond_init(workCond, nil)
        pthread_cond_init(doneCond, nil)
    }

    deinit {
        pthread_cond_destroy(doneCond)
        pthread_cond_destroy(workCond)
        pthread_mutex_destroy(waitLock)
        doneCond.deallocate()
        workCond.deallocate()
        waitLock.deallocate()
    }

    func wake() {
        pthread_mutex_lock(waitLock)
        lifecycle.store(1, ordering: .releasing)
        pthread_cond_broadcast(workCond)
        pthread_mutex_unlock(waitLock)
    }

    func park() {
        jobState.withLockUnchecked { state in
            state.job = Job()
            state.nextChunk = 0
            state.totalChunks = 0
        }
        pthread_mutex_lock(waitLock)
        lifecycle.store(0, ordering: .releasing)
        pthread_cond_broadcast(workCond)
        pthread_mutex_unlock(waitLock)
    }

    func stop() {
        jobState.withLockUnchecked { state in
            state.job = Job()
            state.nextChunk = 0
            state.totalChunks = 0
        }
        pthread_mutex_lock(waitLock)
        lifecycle.store(2, ordering: .releasing)
        pthread_cond_broadcast(workCond)
        pthread_mutex_unlock(waitLock)
    }

    @inline(__always)
    func runChunks() {
        while true {
            let claimed: (idx: Int, total: Int, job: Job)? = jobState.withLockUnchecked { state in
                guard state.nextChunk < state.totalChunks else { return nil }
                let idx = state.nextChunk
                state.nextChunk = idx + 1
                return (idx, state.totalChunks, state.job)
            }
            guard let (idx, total, j) = claimed else { return }
            let rows = Int(j.rows), cols = Int(j.cols)
            let chunk = rows / total, rem = rows % total
            let r0 = idx * chunk + min(idx, rem)
            let cnt = chunk + (idx < rem ? 1 : 0)
            if cnt > 0, let out = j.out {
                if let matA = j.matA, let vecA = j.vecA {
                    cblas_sgemv(CblasRowMajor, CblasNoTrans, Int32(cnt), Int32(cols),
                                1.0, matA + r0 * cols, Int32(cols), vecA, 1, 1.0, out + r0, 1)
                }
                if let matB = j.matB, let vecB = j.vecB {
                    cblas_sgemv(CblasRowMajor, CblasNoTrans, Int32(cnt), Int32(cols),
                                1.0, matB + r0 * cols, Int32(cols), vecB, 1, 1.0, out + r0, 1)
                }
            }
            let finished = doneChunks.add(1, ordering: .sequentiallyConsistent).newValue
            if finished == total && callerWaiting.load(ordering: .sequentiallyConsistent) {
                pthread_mutex_lock(waitLock)
                pthread_cond_signal(doneCond)
                pthread_mutex_unlock(waitLock)
            }
        }
    }

    func workerLoop() {
        stats.recordStart()
        defer { stats.recordExit() }
        var seenEpoch: UInt64 = 0
        while true {
            let lc = lifecycle.load(ordering: .acquiring)
            if lc == 2 { return }
            if lc == 0 {
                pthread_mutex_lock(waitLock)
                while lifecycle.load(ordering: .acquiring) == 0 {
                    pthread_cond_wait(workCond, waitLock)
                }
                let stopping = lifecycle.load(ordering: .acquiring) == 2
                pthread_mutex_unlock(waitLock)
                if stopping { return }
            }
            // Brief bounded spin (100 µs) covers the ~10–20 µs serial cell/joint gap between dispatches;
            // if the caller stalls or is preempted, fall back to blocking on `workCond`.
            var gotWork = false
            let spinStart = clock_gettime_nsec_np(CLOCK_UPTIME_RAW)
            spinLoop: while true {
                for _ in 0..<512 {
                    let current = epoch.load(ordering: .acquiring)
                    if current != seenEpoch {
                        seenEpoch = current
                        gotWork = true
                        break spinLoop
                    }
                    if lifecycle.load(ordering: .acquiring) != 1 { break spinLoop }
                }
                if clock_gettime_nsec_np(CLOCK_UPTIME_RAW) &- spinStart >= 100_000 { break }
            }
            if gotWork {
                runChunks()
                continue
            }
            if lifecycle.load(ordering: .acquiring) != 1 { continue }

            pthread_mutex_lock(waitLock)
            waitingWorkers.add(1, ordering: .sequentiallyConsistent)
            while epoch.load(ordering: .sequentiallyConsistent) == seenEpoch
                    && lifecycle.load(ordering: .acquiring) == 1 {
                pthread_cond_wait(workCond, waitLock)
            }
            waitingWorkers.subtract(1, ordering: .relaxed)
            let current = epoch.load(ordering: .acquiring)
            let stopping = lifecycle.load(ordering: .acquiring) == 2
            pthread_mutex_unlock(waitLock)
            if stopping { return }
            if current != seenEpoch {
                seenEpoch = current
                runChunks()
            }
        }
    }

    func dispatch(_ newJob: Job, maxThreads: Int) {
        let rows = Int(newJob.rows)
        guard rows > 0, newJob.out != nil else { return }
        let total = min(maxThreads, rows)
        // Reset doneChunks inside the lock before exposing nextChunk = 0 so a worker claiming a chunk
        // immediately after unlock can never race with doneChunks initialization.
        jobState.withLockUnchecked { state in
            doneChunks.store(0, ordering: .relaxed)
            state.job = newJob
            state.nextChunk = 0
            state.totalChunks = total
        }
        epoch.add(1, ordering: .sequentiallyConsistent)
        if waitingWorkers.load(ordering: .sequentiallyConsistent) > 0 {
            pthread_mutex_lock(waitLock)
            pthread_cond_broadcast(workCond)
            pthread_mutex_unlock(waitLock)
        }
        runChunks()
        var done = false
        let doneStart = clock_gettime_nsec_np(CLOCK_UPTIME_RAW)
        doneSpin: while true {
            for _ in 0..<256 {
                if doneChunks.load(ordering: .acquiring) >= total {
                    done = true
                    break doneSpin
                }
            }
            if clock_gettime_nsec_np(CLOCK_UPTIME_RAW) &- doneStart >= 100_000 { break }
        }
        if !done {
            pthread_mutex_lock(waitLock)
            callerWaiting.store(true, ordering: .sequentiallyConsistent)
            while doneChunks.load(ordering: .sequentiallyConsistent) < total {
                pthread_cond_wait(doneCond, waitLock)
            }
            callerWaiting.store(false, ordering: .relaxed)
            pthread_mutex_unlock(waitLock)
        }
    }
}

/// Work-stealing row-sharded BLAS worker pool, active only during a decode call and parked on a condition variable
/// between calls (0% idle CPU). Inherits the QoS of the decoding executor that creates it.
final class DecoderWorkerPool {
    struct Job {
        var rows: Int32 = 0
        var cols: Int32 = 0
        var matA: UnsafePointer<Float>? = nil
        var vecA: UnsafePointer<Float>? = nil
        var matB: UnsafePointer<Float>? = nil
        var vecB: UnsafePointer<Float>? = nil
        var out: UnsafeMutablePointer<Float>? = nil
    }

    private var maxThreads: Int { threads.count + 1 }
    var stats: DecoderWorkerStats { state.stats }
    private let state = PoolState()
    private var threads: [pthread_t] = []

    init(workers: Int) {
        let callerQoS = qos_class_self()
        threads.reserveCapacity(max(workers, 0))
        for _ in 0..<max(workers, 0) {
            let retained = Unmanaged.passRetained(state)
            var attr = pthread_attr_t()
            pthread_attr_init(&attr)
            pthread_attr_set_qos_class_np(&attr, callerQoS, 0)
            var thread: pthread_t?
            let rc = pthread_create(&thread, &attr, { raw in
                let state = Unmanaged<PoolState>.fromOpaque(raw).takeRetainedValue()
                state.workerLoop()
                return nil
            }, retained.toOpaque())
            pthread_attr_destroy(&attr)
            if rc == 0, let thread {
                threads.append(thread)
            } else {
                retained.release()
            }
        }
    }

    deinit {
        state.stop()
        for thread in threads { pthread_join(thread, nil) }
    }

    func wake() {
        guard !threads.isEmpty else { return }
        state.wake()
    }

    func park() {
        guard !threads.isEmpty else { return }
        state.park()
    }

    /// All rows finish before this returns. The caller keeps the buffers alive until then.
    func dispatch(_ newJob: Job) {
        guard !threads.isEmpty else {
            guard newJob.rows > 0, let out = newJob.out else { return }
            if let matA = newJob.matA, let vecA = newJob.vecA {
                cblas_sgemv(CblasRowMajor, CblasNoTrans, newJob.rows, newJob.cols,
                            1.0, matA, newJob.cols, vecA, 1, 1.0, out, 1)
            }
            if let matB = newJob.matB, let vecB = newJob.vecB {
                cblas_sgemv(CblasRowMajor, CblasNoTrans, newJob.rows, newJob.cols,
                            1.0, matB, newJob.cols, vecB, 1, 1.0, out, 1)
            }
            return
        }
        state.dispatch(newJob, maxThreads: maxThreads)
    }
}
