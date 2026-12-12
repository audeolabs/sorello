import Accelerate
import DictationCore
import Foundation
import Synchronization

/// What became of one chunk.
enum ChunkOutcome: Sendable, Equatable {
    /// No speech: contributes nothing and removes nothing.
    case silent
    /// The chunk's own samples are kept.
    case raw
    /// Only these turn spans of the raw chunk are kept; masked on demand from `raw` when accumulated.
    case masked([SpeechSpan])
    /// A separated stem (optionally masked) is kept instead.
    case modified([Float])
    /// Nothing of the chunk is kept.
    case rejected
}

/// One dictation's streaming voice isolation.
///
/// Audio is cut into 2.05 s chunks every 1.54 s, and each full chunk is judged as soon as it has arrived, so the
/// work is done during capture. A chunk without overlap is checked turn by turn against the profile; a chunk with
/// overlapping voices is separated in the background, one chunk at a time, and the user's stem replaces it only when
/// there is evidence of a real interferer. At most three separations wait at once; an overlapping chunk beyond them is
/// judged turn by turn instead. Kept chunks are joined by Hann overlap-add in a bounded sliding window: settled chunk
/// outcomes and drained or silent/rejected overlap-add regions are retired once settled, while the raw recording is
/// preserved in fixed-size pages for recovery and deferred adaptation reports. A kept sample no other chunk covers
/// comes through unchanged, and a rejected chunk fades its neighbours out rather than cutting them off. What no later
/// chunk can change drains to speech recognition while the user is still talking. `finish` judges only the trailing
/// partial chunk and leaves the whole-recording report until after the paste. Model failures fail open: the chunk,
/// or the turn, is kept. So is speech too short for the segmenter to give a speaker (a 0.2 s "no").
public actor StreamingVoiceIsolator: VoiceIsolationChunkSession {
    static let chunkSamples = 32_776
    static let hopSamples = 24_582
    /// A chunk with less speech than this, in seconds, is silence.
    static let minimumSpeechSeconds = 0.12
    /// Separations waiting or running at once; an overlapping chunk beyond them is gated by turns.
    static let maximumPendingSeparations = 3
    static let overlapTriggerSeconds = 0.20
    /// A trailing fragment shorter than this (0.40 s) is gated by turns rather than waiting on a separation.
    static let minimumOverlapTailSamples = 6_400
    /// A buffer whose active level is at or below this is silent.
    static let silentRMS: Float = 0.003

    /// Observable working-storage footprint of the active sliding window (excluding the raw recording kept for recovery).
    struct WorkingStorageMetrics: Sendable, Equatable {
        var bufferedChunkCount: Int
        var pendingSeparationCount: Int
        var retainedModifiedSampleCount: Int
        var overlapWindowSampleCount: Int
        var overlapWindowCapacity: Int
    }

    var workingStorageMetrics: WorkingStorageMetrics {
        WorkingStorageMetrics(
            bufferedChunkCount: chunks.count,
            pendingSeparationCount: pendingSeparations.count,
            retainedModifiedSampleCount: chunks.retainedModifiedSampleCount,
            overlapWindowSampleCount: ola.liveSampleCount,
            overlapWindowCapacity: ola.allocatedSlotCount
        )
    }

    private struct PendingSeparation {
        let chunkID: Int
        let task: Task<ChunkOutcome, Never>
    }

    private let separator: (any OverlapSeparating)?
    private let judge: Judge
    /// The overlap-add window. A kept chunk weighs at least `minimumKeptWeight`, so a sample only it covers is
    /// its own.
    private static let hann: [Float] = (0..<chunkSamples).map {
        0.5 - 0.5 * cos(2 * Float.pi * Float($0) / Float(chunkSamples - 1))
    }
    private static let minimumKeptWeight: Float = 1e-3
    private var raw = RawAudioBuffer()
    private var nextStart = 0
    private var lastChunkUpperBound = 0
    private var chunks = ChunkQueue()
    /// Pending separation tasks in strictly ascending `chunkID` order (`count <= maximumPendingSeparations`).
    private var pendingSeparations: [PendingSeparation] = []
    /// Bounded sliding overlap-add window covering the live overlap frontier.
    private var ola = SlidingOverlapAdd()
    private var drained = 0
    private var keptAny = false
    private var changed = false
    private var finished = false
    private var cancelled = false

    public init(micID: String, separateOverlaps: Bool, profile: VoiceProfile, segmenter: any VoiceSegmenting,
                embedder: any SpeakerEmbedding, separator: (any OverlapSeparating)?,
                clock: @escaping @Sendable () -> Date = { Date() }) {
        assert(Self.chunkSamples < 2 * Self.hopSamples, "Chunks may overlap only their immediate neighbours")
        self.separator = separateOverlaps ? separator : nil
        judge = Judge(profile: profile, segmenter: segmenter, embedder: embedder, micID: micID, clock: clock)
    }

    deinit {
        for pending in pendingSeparations { pending.task.cancel() }
    }

    /// Takes captured samples, judges every chunk they complete, and returns the isolated audio no later chunk can
    /// change: nothing until a chunk of the user's has been kept, so a TV alone streams nothing.
    public func appendAndDrain(_ samples: [Float]) async -> [Float] {
        guard !cancelled, !finished else { return [] }
        raw.append(samples)
        while nextStart + Self.chunkSamples <= raw.count {
            judgeChunk(end: nextStart + Self.chunkSamples, isLast: false)
            nextStart += Self.hopSamples
        }
        return drain()
    }

    public func finish() async -> VoiceIsolationFinish {
        guard !cancelled, !finished else { return VoiceIsolationFinish(decision: .passRaw, tailSamples: []) }
        finished = true
        if raw.count > lastChunkUpperBound { judgeChunk(end: raw.count, isLast: true) }
        while !cancelled, let pending = pendingSeparations.first {
            let outcome = await pending.task.value
            settle(pending.chunkID, outcome)
        }
        guard !cancelled else { return VoiceIsolationFinish(decision: .passRaw, tailSamples: []) }
        let tail = consumeChunks(upTo: chunks.nextID, finalUpperBound: raw.count, isFinishing: true)
        let rawCount = raw.count
        var rawBuffer = raw
        raw.reset()
        ola.reset()
        chunks.reset()
        let judge = judge
        guard keptAny, drained > 0 || VoiceMath.activeRMS(tail) >= Self.silentRMS else {
            // Speech recognition is skipped, so the report is ready at once for "That Was Me".
            let report = judge.report(raw: rawBuffer.takeFlattened(), decision: nil)
            return VoiceIsolationFinish(decision: report.decision, tailSamples: [], report: .immediate(report))
        }
        drained = rawCount
        let decision: VoiceIsolationDecision = changed ? .filtered : .passRaw
        let rawBox = Mutex<RawAudioBuffer?>(rawBuffer)
        return VoiceIsolationFinish(decision: decision, tailSamples: tail, report: .deferred {
            var owned = rawBox.withLock { box in
                let taken = box
                box = nil
                return taken
            }
            return judge.report(raw: owned?.takeFlattened() ?? [], decision: decision)
        })
    }

    /// Stops any separation in progress and waits for it to end. Later appends are ignored and `finish` passes
    /// nothing on.
    public func cancel() async {
        guard !cancelled else { return }
        cancelled = true
        let tasks = pendingSeparations.map(\.task)
        pendingSeparations.removeAll()
        chunks.reset()
        ola.reset()
        raw.reset()
        for task in tasks { task.cancel() }
        for task in tasks { _ = await task.value }
    }

    private func judgeChunk(end: Int, isLast: Bool) {
        let start = nextStart
        let isFirstChunk = chunks.nextID == 0
        let samples = raw.copySamples(in: start..<end)
        let newSamples = end - (isFirstChunk ? start : lastChunkUpperBound)
        var outcome: ChunkOutcome?
        var separationTask: Task<ChunkOutcome, Never>?
        let chunkID = chunks.nextID

        if let segmentation = try? judge.segmenter.segment(samples) {
            if segmentation.speechSeconds < Self.minimumSpeechSeconds {
                outcome = .silent
            } else if segmentation.speakers.isEmpty {
                // Speech, but no speaker held it for a quarter second: too short to judge, so it passes.
                outcome = .raw
            } else if let separator, segmentation.overlapSeconds >= Self.overlapTriggerSeconds,
                      !isLast || newSamples >= Self.minimumOverlapTailSamples,
                      pendingSeparations.count < Self.maximumPendingSeparations {
                // Separations run one at a time, in order, off the actor.
                let judge = judge, previous = pendingSeparations.last?.task
                separationTask = Task.detached(priority: .userInitiated) { [weak self] in
                    _ = await previous?.value
                    guard !Task.isCancelled else { return ChunkOutcome.raw }
                    let result = await judge.separate(samples, segmentation: segmentation, separator: separator)
                    await self?.settle(chunkID, result)
                    return result
                }
            } else {
                outcome = judge.gate(samples, segmentation: segmentation, isOnlyChunk: isFirstChunk && isLast)
            }
        } else {
            outcome = .raw
        }

        _ = chunks.append(range: start..<end, outcome: outcome)
        lastChunkUpperBound = end
        if let separationTask {
            pendingSeparations.append(PendingSeparation(chunkID: chunkID, task: separationTask))
        }
    }

    private func settle(_ chunkID: Int, _ outcome: ChunkOutcome) {
        guard !cancelled else { return }
        guard let pendingIndex = pendingSeparations.firstIndex(where: { $0.chunkID == chunkID }) else { return }
        pendingSeparations.remove(at: pendingIndex)
        chunks.setOutcome(outcome, for: chunkID)
    }

    /// The overlap-added samples before the last settled chunk, which its successors cannot change.
    private func drain() -> [Float] {
        let settledLimit = pendingSeparations.first?.chunkID ?? chunks.nextID
        guard settledLimit >= 2 else { return [] }
        let targetLimit = settledLimit - 1
        let frontier = targetLimit * Self.hopSamples
        return consumeChunks(upTo: targetLimit, finalUpperBound: frontier, isFinishing: false)
    }

    /// Accumulates and retires every settled chunk before `targetLimit`, keeping the overlap-add window bounded to
    /// `chunkSamples`, and returns the newly finalized samples in `drained..<finalUpperBound` once any speech has
    /// been kept.
    private func consumeChunks(upTo targetLimit: Int, finalUpperBound: Int, isFinishing: Bool) -> [Float] {
        if !changed && chunks.hasModification(upTo: targetLimit) { changed = true }

        if !changed {
            while chunks.firstID < targetLimit, let popped = chunks.popFirst() {
                accumulateChunk(popped.entry)
                let retireTo = isFinishing && popped.id + 1 == targetLimit
                    ? finalUpperBound
                    : min(finalUpperBound, (popped.id + 1) * Self.hopSamples)
                ola.retire(upTo: retireTo)
            }
            guard keptAny, finalUpperBound > drained else { return [] }
            let start = drained
            if !isFinishing { drained = finalUpperBound }
            return raw.copySamples(in: start..<finalUpperBound)
        }

        var output: [Float] = []
        var emittedUpTo = drained
        while chunks.firstID < targetLimit, let popped = chunks.popFirst() {
            accumulateChunk(popped.entry)
            let safeEnd = isFinishing && popped.id + 1 == targetLimit
                ? finalUpperBound
                : min(finalUpperBound, (popped.id + 1) * Self.hopSamples)
            if keptAny {
                if output.isEmpty && finalUpperBound > emittedUpTo {
                    output.reserveCapacity(finalUpperBound - emittedUpTo)
                }
                if safeEnd > emittedUpTo {
                    ola.appendFinalized(in: emittedUpTo..<safeEnd, into: &output)
                    emittedUpTo = safeEnd
                }
            }
            ola.retire(upTo: safeEnd)
        }
        if keptAny && finalUpperBound > emittedUpTo {
            if output.isEmpty { output.reserveCapacity(finalUpperBound - emittedUpTo) }
            ola.appendFinalized(in: emittedUpTo..<finalUpperBound, into: &output)
            emittedUpTo = finalUpperBound
            ola.retire(upTo: finalUpperBound)
        }
        guard keptAny, finalUpperBound > drained else { return [] }
        if !isFinishing { drained = finalUpperBound }
        return output
    }

    /// Adds one chunk to the sliding overlap-add window. A kept chunk adds its samples at its Hann weight, never
    /// under `minimumKeptWeight`; a rejected one adds silence at its Hann weight, which fades out what overlaps it.
    private func accumulateChunk(_ chunk: ChunkQueue.Entry) {
        guard let outcome = chunk.outcome else { return }
        let start = chunk.range.lowerBound, length = chunk.range.count
        switch outcome {
        case .silent:
            return
        case .rejected:
            changed = true
            ola.addRejected(at: start, length: length, hann: Self.hann)
        case .raw:
            let samples = raw.copySamples(in: chunk.range)
            guard VoiceMath.activeRMS(samples) > Self.silentRMS else { return }
            keptAny = true
            ola.addKept(samples, count: samples.count, at: start, hann: Self.hann,
                        minimumWeight: Self.minimumKeptWeight)
        case .masked(let keptSpans):
            changed = true
            let rawSamples = raw.copySamples(in: chunk.range)
            let masked = vDSP.multiply(rawSamples, VoiceMath.mask(sampleCount: length, spans: keptSpans,
                                                                  pad: Judge.turnPadSeconds,
                                                                  fade: Judge.turnFadeSeconds))
            guard VoiceMath.activeRMS(masked) > Self.silentRMS else { return }
            keptAny = true
            ola.addKept(masked, count: masked.count, at: start, hann: Self.hann,
                        minimumWeight: Self.minimumKeptWeight)
        case .modified(let samples):
            changed = true
            let count = min(samples.count, length)
            let activeSamples = count == samples.count ? samples : Array(samples.prefix(count))
            guard VoiceMath.activeRMS(activeSamples) > Self.silentRMS else { return }
            keptAny = true
            ola.addKept(activeSamples, count: count, at: start, hann: Self.hann,
                        minimumWeight: Self.minimumKeptWeight)
        }
    }
}

/// Paged raw-audio storage that preserves the full recording for recovery and deferred reports without geometric
/// reallocation spikes.
private struct RawAudioBuffer: Sendable {
    /// 262,144 Floats = 1 MiB per page (power of two for shift/mask indexing).
    private static let pageShift = 18
    private static let pageCapacity = 1 << pageShift
    private static let pageMask = pageCapacity - 1

    private var pages: [[Float]] = []
    private(set) var count = 0

    mutating func append(_ samples: [Float]) {
        guard !samples.isEmpty else { return }
        var offset = 0
        while offset < samples.count {
            if pages.isEmpty || pages[pages.count - 1].count == Self.pageCapacity {
                var page: [Float] = []
                if !pages.isEmpty { page.reserveCapacity(Self.pageCapacity) }
                pages.append(page)
            }
            let lastIndex = pages.count - 1
            let room = Self.pageCapacity - pages[lastIndex].count
            let take = min(room, samples.count - offset)
            pages[lastIndex].append(contentsOf: samples[offset..<(offset + take)])
            offset += take
        }
        count += samples.count
    }

    func copySamples(in range: Range<Int>) -> [Float] {
        let clampedStart = max(0, min(range.lowerBound, count))
        let clampedEnd = max(clampedStart, min(range.upperBound, count))
        let length = clampedEnd - clampedStart
        guard length > 0 else { return [] }
        return Array(unsafeUninitializedCapacity: length) { destination, initializedCount in
            var copied = 0
            var position = clampedStart
            while copied < length {
                let pageIndex = position >> Self.pageShift
                let pageOffset = position & Self.pageMask
                let page = pages[pageIndex]
                let take = min(length - copied, page.count - pageOffset)
                page.withUnsafeBufferPointer { source in
                    guard let srcBase = source.baseAddress, let dstBase = destination.baseAddress else { return }
                    (dstBase + copied).initialize(from: srcBase + pageOffset, count: take)
                }
                copied += take
                position += take
            }
            initializedCount = copied
        }
    }

    mutating func takeFlattened() -> [Float] {
        guard count > 0 else {
            reset()
            return []
        }
        if pages.count == 1 {
            let single = pages[0]
            reset()
            return single
        }
        let total = count
        var takenPages = pages
        reset()
        return Array(unsafeUninitializedCapacity: total) { destination, initializedCount in
            var copied = 0
            for index in takenPages.indices {
                let pageCount = takenPages[index].count
                takenPages[index].withUnsafeBufferPointer { source in
                    guard let srcBase = source.baseAddress, let dstBase = destination.baseAddress else { return }
                    (dstBase + copied).initialize(from: srcBase, count: pageCount)
                }
                copied += pageCount
                takenPages[index] = []
            }
            takenPages.removeAll()
            initializedCount = copied
        }
    }

    mutating func reset() {
        pages.removeAll(keepingCapacity: false)
        count = 0
    }
}

/// Queue of unaccumulated chunks indexed by monotonic chunk ID; settled entries are popped and retired as they drain.
private struct ChunkQueue {
    struct Entry {
        let range: Range<Int>
        var outcome: ChunkOutcome?
    }

    private var storage: [Entry?] = []
    private var head = 0
    private(set) var firstID = 0
    private(set) var nextID = 0

    var count: Int { nextID - firstID }

    var retainedModifiedSampleCount: Int {
        var total = 0
        for offset in 0..<count {
            if case .modified(let samples)? = storage[head + offset]?.outcome { total += samples.count }
        }
        return total
    }

    @discardableResult
    mutating func append(range: Range<Int>, outcome: ChunkOutcome?) -> Int {
        let id = nextID
        storage.append(Entry(range: range, outcome: outcome))
        nextID += 1
        return id
    }

    mutating func setOutcome(_ outcome: ChunkOutcome, for id: Int) {
        let offset = id - firstID
        guard offset >= 0, offset < count else { return }
        storage[head + offset]?.outcome = outcome
    }

    func hasModification(upTo limitID: Int) -> Bool {
        let end = min(limitID, nextID)
        guard end > firstID else { return false }
        for offset in 0..<(end - firstID) {
            switch storage[head + offset]?.outcome {
            case .rejected?, .masked?, .modified?: return true
            case .silent?, .raw?, nil: continue
            }
        }
        return false
    }

    mutating func popFirst() -> (id: Int, entry: Entry)? {
        guard firstID < nextID, let entry = storage[head] else { return nil }
        let id = firstID
        storage[head] = nil
        head += 1
        firstID += 1
        if firstID == nextID {
            storage.removeAll(keepingCapacity: storage.capacity <= 64)
            head = 0
        } else if head >= 64 && head * 2 >= storage.count {
            storage.removeFirst(head)
            head = 0
        }
        return (id, entry)
    }

    mutating func reset() {
        storage.removeAll(keepingCapacity: false)
        head = 0
        firstID = nextID
    }
}

/// Fixed-capacity ring buffer holding overlap-add sums and weights over `[baseIndex, endIndex)`.
///
/// Each chunk overlaps only its immediate neighbours (`chunkSamples < 2 * hopSamples`), and every settled prefix is
/// finalized or retired before the next chunk is added, so the live window never exceeds `chunkSamples`.
private struct SlidingOverlapAdd {
    static let capacity = StreamingVoiceIsolator.chunkSamples

    private var sum: [Float] = []
    private var weight: [Float] = []
    private(set) var baseIndex = 0
    private(set) var endIndex = 0
    private var head = 0

    var liveSampleCount: Int { endIndex - baseIndex }
    var allocatedSlotCount: Int { sum.count }

    private mutating func ensureAllocated() {
        guard sum.isEmpty else { return }
        sum = [Float](repeating: 0, count: Self.capacity)
        weight = [Float](repeating: 0, count: Self.capacity)
    }

    mutating func addKept(_ samples: [Float], count: Int, at start: Int, hann: [Float], minimumWeight: Float) {
        guard count > 0 else { return }
        assert(start >= baseIndex && start + count <= baseIndex + Self.capacity)
        guard start >= baseIndex && start + count <= baseIndex + Self.capacity else { return }
        ensureAllocated()
        var ringIndex = head + (start - baseIndex)
        if ringIndex >= Self.capacity { ringIndex -= Self.capacity }
        let firstSpan = min(count, Self.capacity - ringIndex)
        for i in 0..<firstSpan {
            let w = max(hann[i], minimumWeight)
            sum[ringIndex + i] += samples[i] * w
            weight[ringIndex + i] += w
        }
        if firstSpan < count {
            for i in firstSpan..<count {
                let w = max(hann[i], minimumWeight)
                let slot = i - firstSpan
                sum[slot] += samples[i] * w
                weight[slot] += w
            }
        }
        endIndex = max(endIndex, start + count)
    }

    mutating func addRejected(at start: Int, length: Int, hann: [Float]) {
        guard length > 0 else { return }
        assert(start >= baseIndex && start + length <= baseIndex + Self.capacity)
        guard start >= baseIndex && start + length <= baseIndex + Self.capacity else { return }
        ensureAllocated()
        var ringIndex = head + (start - baseIndex)
        if ringIndex >= Self.capacity { ringIndex -= Self.capacity }
        let firstSpan = min(length, Self.capacity - ringIndex)
        for i in 0..<firstSpan {
            weight[ringIndex + i] += hann[i]
        }
        if firstSpan < length {
            for i in firstSpan..<length {
                weight[i - firstSpan] += hann[i]
            }
        }
        endIndex = max(endIndex, start + length)
    }

    func appendFinalized(in range: Range<Int>, into output: inout [Float]) {
        guard !range.isEmpty else { return }
        let zeroPrefixEnd = min(range.upperBound, baseIndex)
        if range.lowerBound < zeroPrefixEnd {
            output.append(contentsOf: repeatElement(0, count: zeroPrefixEnd - range.lowerBound))
        }
        let liveStart = max(range.lowerBound, baseIndex)
        let liveEnd = min(range.upperBound, endIndex)
        if liveStart < liveEnd {
            let count = liveEnd - liveStart
            var ringIndex = head + (liveStart - baseIndex)
            if ringIndex >= Self.capacity { ringIndex -= Self.capacity }
            let firstSpan = min(count, Self.capacity - ringIndex)
            for i in 0..<firstSpan {
                let slot = ringIndex + i
                let w = weight[slot]
                output.append(w >= 1e-4 ? min(1, max(-1, sum[slot] / w)) : 0)
            }
            if firstSpan < count {
                for slot in 0..<(count - firstSpan) {
                    let w = weight[slot]
                    output.append(w >= 1e-4 ? min(1, max(-1, sum[slot] / w)) : 0)
                }
            }
        }
        let zeroSuffixStart = max(range.lowerBound, endIndex)
        if zeroSuffixStart < range.upperBound {
            output.append(contentsOf: repeatElement(0, count: range.upperBound - zeroSuffixStart))
        }
    }

    mutating func retire(upTo target: Int) {
        guard target > baseIndex else { return }
        if target >= endIndex {
            let live = endIndex - baseIndex
            if live > 0, !sum.isEmpty { zeroRingSlots(from: head, count: live) }
            head = 0
            baseIndex = target
            endIndex = target
            return
        }
        let drop = target - baseIndex
        if !sum.isEmpty { zeroRingSlots(from: head, count: drop) }
        head += drop
        if head >= Self.capacity { head -= Self.capacity }
        baseIndex = target
    }

    mutating func reset() {
        sum.removeAll(keepingCapacity: false)
        weight.removeAll(keepingCapacity: false)
        baseIndex = 0
        endIndex = 0
        head = 0
    }

    private mutating func zeroRingSlots(from start: Int, count: Int) {
        let firstSpan = min(count, Self.capacity - start)
        sum.withUnsafeMutableBufferPointer { buf in
            guard let base = buf.baseAddress else { return }
            (base + start).update(repeating: 0, count: firstSpan)
            if firstSpan < count { base.update(repeating: 0, count: count - firstSpan) }
        }
        weight.withUnsafeMutableBufferPointer { buf in
            guard let base = buf.baseAddress else { return }
            (base + start).update(repeating: 0, count: firstSpan)
            if firstSpan < count { base.update(repeating: 0, count: count - firstSpan) }
        }
    }
}

/// The checks on one chunk, safe to run off the session's actor.
private struct Judge: Sendable {
    let profile: VoiceProfile
    let segmenter: any VoiceSegmenting
    let embedder: any SpeakerEmbedding
    let micID: String
    let clock: @Sendable () -> Date

    static let shortUtteranceSeconds = 1.25
    /// A lone command shorter than this is too short to judge, and passes.
    static let shortCommandSeconds = 0.85
    static let separatedPadSeconds = 0.14, separatedFadeSeconds = 0.020
    static let turnPadSeconds = 0.12, turnFadeSeconds = 0.015
    static let minimumTurnSeconds = 0.18
    static let minimumSoloSeconds = 0.25
    /// Picking the better of two stems is two tries at the floor, so the winner must clear it by this much.
    static let stemFloorBoost: Float = 0.5
    /// Both stems sound like the user (one voice split in two) when the other clears this.
    static let oversplitFloor: Float = 2.8, oversplitMargin: Float = 0.8
    /// A real interferer is at least this loud relative to the input and this far below the winner.
    static let interfererRMSRatio: Float = 0.14, interfererDeltaZ: Float = 1.2
    /// Without an interferer the stem must beat the raw chunk by this much to replace it.
    static let rawGainZ: Float = 0.6
    /// The score of a stem too quiet to embed.
    static let silentStemZ: Float = -10

    /// The profile's score for `samples`, or nil when they cannot be embedded.
    func z(_ samples: some Collection<Float>) -> Float? {
        guard let embedding = try? embedder.embed(Array(samples)) else { return nil }
        return profile.score(embedding: embedding, micID: micID, at: clock()).z
    }

    func floor(_ sampleCount: Int) -> Float {
        profile.rejectFloor(shortUtterance: Double(sampleCount) / AudioFormat.sampleRate < Self.shortUtteranceSeconds)
    }

    /// Whether `samples` sound like the user: they clear the floor for their length, or cannot be embedded.
    func matchesUser(_ samples: some Collection<Float>) -> Bool {
        (z(samples) ?? .infinity) >= floor(samples.count)
    }

    /// Judges a chunk without separation: one turn of one voice as a whole, anything else turn by turn.
    func gate(_ samples: [Float], segmentation: SegmentationResult, isOnlyChunk: Bool) -> ChunkOutcome {
        guard segmentation.speakers.count == 1, segmentation.speakers[0].allSpans.count <= 1 else {
            return gateTurns(samples, segmentation: segmentation)
        }
        if isOnlyChunk && Double(samples.count) / AudioFormat.sampleRate < Self.shortCommandSeconds { return .raw }
        return matchesUser(samples) ? .raw : .rejected
    }

    /// Keeps the voices that sound like the user. Each voice is judged on its turns, on its solo speech when it has a
    /// quarter-second of it, and kept when any turn clears the floor or cannot be judged; a kept voice keeps all its
    /// speech, overlap included, so masking out someone else never cuts the user off. All voices kept: the chunk is
    /// untouched; none: rejected; some: the others' speech is masked out.
    func gateTurns(_ samples: [Float], segmentation: SegmentationResult) -> ChunkOutcome {
        var kept: [SpeechSpan] = []
        var judged = false, dropped = false
        for speaker in segmentation.speakers {
            let spans = (speaker.soloSeconds >= Self.minimumSoloSeconds ? speaker.soloSpans : speaker.allSpans)
                .filter { $0.durationSeconds >= Self.minimumTurnSeconds }
            judged = judged || !spans.isEmpty
            if spans.isEmpty || spans.contains(where: { matchesUser(samples.clamped(to: $0)) }) {
                kept += speaker.allSpans
            } else {
                dropped = true
            }
        }
        if !judged { return matchesUser(samples) ? .raw : .rejected }
        if kept.isEmpty { return .rejected }
        if !dropped { return .raw }
        return .masked(kept)
    }

    /// Separates an overlapping chunk and chooses between the user's stem, the raw chunk and nothing. When the
    /// separator or the embedder fails, the chunk is judged turn by turn instead.
    func separate(_ samples: [Float], segmentation: SegmentationResult,
                  separator: any OverlapSeparating) async -> ChunkOutcome {
        let count = samples.count
        let stems: (stem0: [Float], stem1: [Float])
        do {
            stems = try await separator.separateChunk(
                samples + [Float](repeating: 0, count: max(0, StreamingVoiceIsolator.chunkSamples - count)))
        } catch {
            return Task.isCancelled ? .raw : gateTurns(samples, segmentation: segmentation)
        }
        guard !Task.isCancelled else { return .raw }
        func fit(_ stem: [Float]) -> [Float] {
            Array(stem.prefix(count)) + repeatElement(0, count: max(0, count - stem.count))
        }
        /// A stem too quiet to be anyone scores `silentStemZ`; one the embedder fails on has no score.
        func stemZ(_ stem: [Float], _ rms: Float) -> Float? {
            rms > StreamingVoiceIsolator.silentRMS ? z(stem) : Self.silentStemZ
        }
        let first = fit(stems.stem0), second = fit(stems.stem1)
        let firstRMS = VoiceMath.activeRMS(first), secondRMS = VoiceMath.activeRMS(second)
        guard let firstZ = stemZ(first, firstRMS), let secondZ = stemZ(second, secondRMS) else {
            return gateTurns(samples, segmentation: segmentation)
        }
        let (winnerZ, winner, otherZ, otherRMS) = firstZ >= secondZ
            ? (firstZ, first, secondZ, secondRMS) : (secondZ, second, firstZ, firstRMS)
        let chunkFloor = floor(count)
        guard winnerZ >= chunkFloor + Self.stemFloorBoost else { return .rejected }
        if otherZ >= max(Self.oversplitFloor, chunkFloor + Self.oversplitMargin) { return .raw }
        let interferer = otherRMS >= Self.interfererRMSRatio * VoiceMath.activeRMS(samples)
            && otherZ < winnerZ - Self.interfererDeltaZ
        if !interferer {
            guard let rawZ = z(samples), winnerZ >= rawZ + Self.rawGainZ else { return .raw }
        }
        // Mask someone else's solo turns (a TV's lead-in or tail), keeping the overlap, the user's own turns and any
        // turn too short or too hard to judge.
        var keep = segmentation.overlapSpans
        var rejectedSolo = false
        for speaker in segmentation.speakers {
            for span in speaker.soloSpans {
                if span.durationSeconds >= Self.minimumSoloSeconds, !matchesUser(samples.clamped(to: span)) {
                    rejectedSolo = true
                } else {
                    keep.append(span)
                }
            }
        }
        guard rejectedSolo, !keep.isEmpty else { return .modified(winner) }
        return .modified(vDSP.multiply(winner, VoiceMath.mask(sampleCount: count, spans: keep,
                                                              pad: Self.separatedPadSeconds,
                                                              fade: Self.separatedFadeSeconds)))
    }

    /// The whole recording's report: the embedding of its speaker's solo speech, and whether the recording is clean
    /// enough to learn from or to recover with. A `nil` decision is a suppression, measured by the recording's speech;
    /// nothing is learned from one, so its voice is not checked for being one throughout.
    func report(raw: [Float], decision: VoiceIsolationDecision?) -> VoiceIsolationReport {
        let segmentation = raw.isEmpty ? nil : try? segmenter.segment(raw)
        let speech = segmentation?.speechSeconds ?? 0
        let reported = decision ?? .suppressed(rawSpeechSeconds: speech)
        let base = VoiceIsolationReport(rawSamples: raw, micID: micID, decision: reported)
        guard let segmentation, segmentation.speakers.count == 1, segmentation.overlapSeconds <= 0.08, speech >= 1.2
        else { return base }
        let solo = segmentation.speakers[0].soloSpans.flatMap { raw.clamped(to: $0) }
        // Too little solo speech to embed on its own (1.5 s): the whole recording is the better estimate.
        let voice = solo.count >= 24_000 ? solo : raw
        guard let embedding = try? embedder.embed(voice) else { return base }
        let snr = VoiceMath.snrDecibels(raw)
        var isPureForAdaptation = false
        if decision != nil, segmentation.overlapSeconds <= 0.05, speech >= 2.0, snr >= 10 {
            // The cosine between the voice's two halves: near 1 for one voice throughout. Under 2.2 s is too short
            // to split.
            var homogeneity: Float = 1
            if Double(voice.count) >= 2.2 * AudioFormat.sampleRate {
                let middle = voice.count / 2
                homogeneity = (try? VoiceMath.dot(VoiceMath.l2Normalize(embedder.embed(Array(voice[..<middle]))),
                                                  VoiceMath.l2Normalize(embedder.embed(Array(voice[middle...]))))) ?? 0
            }
            isPureForAdaptation = homogeneity >= 0.55
        }
        var report = base
        report.candidateEmbedding = VoiceMath.l2Normalize(embedding)
        report.isPureForAdaptation = isPureForAdaptation
        report.isPureForRecovery = snr >= 8
        return report
    }
}

extension Array where Element == Float {
    /// The samples `span` covers, its bounds clamped to the array.
    func clamped(to span: SpeechSpan) -> ArraySlice<Float> {
        let start = Swift.min(Swift.max(0, span.start), count)
        return self[start..<Swift.min(Swift.max(start, span.end), count)]
    }
}

extension VoiceMath {
    /// Energy frames of 20 ms.
    static let energyFrame = 320

    /// The RMS over the 20 ms frames within 30 dB of the loudest, so pauses do not dilute a voice's level.
    static func activeRMS(_ samples: [Float]) -> Float {
        let energies = frameEnergies(samples)
        let threshold = max((energies.max() ?? 0) * 1e-3, 1e-8)
        let active = energies.filter { $0 >= threshold }
        guard !active.isEmpty else {
            return samples.isEmpty ? 1e-6 : (vDSP.sumOfSquares(samples) / Float(samples.count) + 1e-12).squareRoot()
        }
        return (active.reduce(0, +) / Float(active.count)).squareRoot()
    }

    /// A rough signal-to-noise ratio: the spread in dB between the 90th and 15th percentiles of frame energies.
    static func snrDecibels(_ samples: [Float]) -> Float {
        let decibels = frameEnergies(samples).map { 10 * log10($0 + 1e-10) }.sorted()
        guard decibels.count >= 5 else { return 0 }
        func percentile(_ percent: Float) -> Float {
            let rank = percent / 100 * Float(decibels.count - 1), lower = Int(rank)
            let upper = min(decibels.count - 1, lower + 1)
            return decibels[lower] + (decibels[upper] - decibels[lower]) * (rank - Float(lower))
        }
        return max(0, percentile(90) - percentile(15))
    }

    static func frameEnergies(_ samples: [Float]) -> [Float] {
        (0..<(samples.count / energyFrame)).map {
            vDSP.sumOfSquares(samples[($0 * energyFrame)..<(($0 + 1) * energyFrame)]) / Float(energyFrame)
        }
    }

    /// A gain of 1 over `spans` widened by `pad` seconds each side (touching spans merge), 0 elsewhere, with
    /// raised-cosine ramps of `fade` seconds inside each kept region's ends.
    static func mask(sampleCount: Int, spans: [SpeechSpan], pad: Double, fade: Double) -> [Float] {
        var mask = [Float](repeating: 0, count: max(0, sampleCount))
        let padSamples = Int((pad * AudioFormat.sampleRate).rounded())
        let fadeSamples = Int((fade * AudioFormat.sampleRate).rounded())
        var merged: [(start: Int, end: Int)] = []
        for span in spans.map({ (start: max(0, $0.start - padSamples), end: min(sampleCount, $0.end + padSamples)) })
            .filter({ $0.end > $0.start }).sorted(by: { $0.start < $1.start }) {
            if let last = merged.last, span.start <= last.end {
                merged[merged.count - 1].end = max(last.end, span.end)
            } else {
                merged.append(span)
            }
        }
        for span in merged {
            for index in span.start..<span.end { mask[index] = 1 }
            let ramp = min(fadeSamples, (span.end - span.start) / 2)
            guard ramp > 1 else { continue }
            for step in 0..<ramp {
                let gain = 0.5 * (1 - cos(Float.pi * Float(step) / Float(ramp)))
                mask[span.start + step] *= gain
                mask[span.end - 1 - step] *= gain
            }
        }
        return mask
    }
}
