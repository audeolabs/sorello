import Accelerate
import DictationCore
import Foundation

/// What became of one chunk.
enum ChunkOutcome: Sendable, Equatable {
    /// No speech: contributes nothing and removes nothing.
    case silent
    /// The chunk's own samples are kept.
    case raw
    /// A masked or separated version is kept instead.
    case modified([Float])
    /// Nothing of the chunk is kept.
    case rejected
}

/// One dictation's streaming voice isolation.
///
/// Audio is cut into 2.05 s chunks every 1.54 s, and each full chunk is judged as soon as it has arrived, so the
/// work is done during capture. A chunk without overlap is checked turn by turn against the profile; a chunk with
/// overlapping voices is separated in the background, one chunk at a time, and the user's stem replaces it only when
/// there is evidence of a real interferer. Kept chunks are joined by Hann overlap-add, flat at the utterance's ends,
/// and what no later chunk can change drains to speech recognition while the user is still talking. `finish` judges
/// only the trailing partial chunk and leaves the whole-recording report until after the paste. Model failures fail
/// open: the chunk is kept.
public actor StreamingVoiceIsolator: VoiceIsolationChunkSession {
    static let chunkSamples = 32_776
    static let hopSamples = 24_582
    /// A chunk with less speech than this, in seconds, is silence.
    static let minimumSpeechSeconds = 0.12
    static let overlapTriggerSeconds = 0.20
    /// A trailing fragment shorter than this (0.40 s) is gated by turns rather than waiting on a separation.
    static let minimumOverlapTailSamples = 6_400
    /// A buffer whose active level is at or below this is silent.
    static let silentRMS: Float = 0.003

    private enum Pending {
        case ready(ChunkOutcome)
        case separating(Task<ChunkOutcome, Never>)
    }

    private struct Chunk {
        var start: Int
        var length: Int
        var pending: Pending
    }

    private let micID: String
    private let separator: (any OverlapSeparating)?
    private let judge: Judge
    private let hann: [Float]
    private var raw: [Float] = []
    private var nextStart = 0
    private var chunks: [Chunk] = []
    private var lastSeparation: Task<ChunkOutcome, Never>?
    /// Overlap-add of the settled chunks so far.
    private var accumulated = 0
    private var olaSum: [Float] = []
    private var olaWeight: [Float] = []
    private var drained = 0
    private var keptAny = false
    private var changed = false
    private var finished = false
    private var cancelled = false

    public init(micID: String, separateOverlaps: Bool, profile: VoiceProfile, segmenter: any VoiceSegmenting,
                embedder: any SpeakerEmbedding, separator: (any OverlapSeparating)?,
                clock: @escaping @Sendable () -> Date = { Date() }) {
        self.micID = micID
        self.separator = separateOverlaps ? separator : nil
        judge = Judge(profile: profile, segmenter: segmenter, embedder: embedder, micID: micID, clock: clock)
        let window = Self.chunkSamples
        hann = (0..<window).map { 0.5 - 0.5 * cos(2 * Float.pi * Float($0) / Float(window - 1)) }
    }

    /// Takes captured samples, judges every chunk they complete, and returns the isolated audio no later chunk can
    /// change: nothing until a chunk of the user's has been kept, so a TV alone streams nothing.
    public func appendAndDrain(_ samples: [Float]) async -> [Float] {
        guard !cancelled, !finished else { return [] }
        raw += samples
        while nextStart + Self.chunkSamples <= raw.count {
            judgeChunk(end: nextStart + Self.chunkSamples, isLast: false)
            nextStart += Self.hopSamples
        }
        return drain()
    }

    public func finish() async -> VoiceIsolationFinish {
        guard !cancelled, !finished else { return VoiceIsolationFinish(decision: .passRaw, tailSamples: []) }
        finished = true
        if raw.count > (chunks.last.map { $0.start + $0.length } ?? 0) { judgeChunk(end: raw.count, isLast: true) }
        for index in chunks.indices {
            if case .separating(let task) = chunks[index].pending { chunks[index].pending = .ready(await task.value) }
        }
        guard !cancelled else { return VoiceIsolationFinish(decision: .passRaw, tailSamples: []) }
        accumulate(upTo: chunks.count, isFinal: true)
        let tail = finalize(drained..<raw.count)
        let raw = raw, micID = micID, judge = judge
        guard keptAny, drained > 0 || VoiceMath.activeRMS(tail) >= Self.silentRMS else {
            // Speech recognition is skipped, so the report is ready at once for "That Was Me".
            let report = judge.report(raw: raw, micID: micID, decision: nil)
            return VoiceIsolationFinish(decision: report.decision, tailSamples: [], immediateReport: report)
        }
        drained = raw.count
        let decision: VoiceIsolationDecision = changed ? .filtered(tail) : .passRaw
        return VoiceIsolationFinish(decision: decision, tailSamples: tail, deferredReport: {
            judge.report(raw: raw, micID: micID, decision: decision)
        })
    }

    /// Stops any separation in progress and waits for it to end. Later appends are ignored and `finish` passes
    /// nothing on.
    public func cancel() async {
        guard !cancelled else { return }
        cancelled = true
        let tasks = chunks.compactMap { chunk -> Task<ChunkOutcome, Never>? in
            if case .separating(let task) = chunk.pending { return task }
            return nil
        }
        for task in tasks { task.cancel() }
        for task in tasks { _ = await task.value }
        lastSeparation = nil
    }

    private func judgeChunk(end: Int, isLast: Bool) {
        let start = nextStart, index = chunks.count
        let samples = Array(raw[start..<end])
        let newSamples = end - (chunks.last.map { $0.start + $0.length } ?? start)
        let pending: Pending
        if let segmentation = try? judge.segmenter.segment(samples) {
            if segmentation.speakers.isEmpty || segmentation.speechSeconds < Self.minimumSpeechSeconds {
                pending = .ready(.silent)
            } else if let separator, segmentation.overlapSeconds >= Self.overlapTriggerSeconds,
                      !isLast || newSamples >= Self.minimumOverlapTailSamples {
                // Separations run one at a time, in order, off the actor.
                let judge = judge, previous = lastSeparation
                let task = Task.detached(priority: .userInitiated) { [weak self] in
                    _ = await previous?.value
                    guard !Task.isCancelled else { return ChunkOutcome.raw }
                    let outcome = await judge.separate(samples, segmentation: segmentation, separator: separator)
                    await self?.settle(index, outcome)
                    return outcome
                }
                lastSeparation = task
                pending = .separating(task)
            } else {
                pending = .ready(judge.gate(samples, segmentation: segmentation, isOnlyChunk: chunks.isEmpty && isLast))
            }
        } else {
            pending = .ready(.raw)
        }
        chunks.append(Chunk(start: start, length: samples.count, pending: pending))
    }

    private func settle(_ index: Int, _ outcome: ChunkOutcome) {
        guard !cancelled, index < chunks.count else { return }
        chunks[index].pending = .ready(outcome)
    }

    /// The overlap-added samples before the last settled chunk, which its successors cannot change.
    private func drain() -> [Float] {
        let settled = chunks.firstIndex { if case .separating = $0.pending { true } else { false } } ?? chunks.count
        guard settled >= 2 else { return [] }
        accumulate(upTo: settled - 1, isFinal: false)
        let frontier = chunks[settled - 1].start
        guard keptAny, frontier > drained else { return [] }
        defer { drained = frontier }
        return finalize(drained..<frontier)
    }

    private func accumulate(upTo limit: Int, isFinal: Bool) {
        let half = Self.chunkSamples / 2
        while accumulated < limit {
            let chunk = chunks[accumulated]
            accumulated += 1
            guard case .ready(let outcome) = chunk.pending else { continue }
            var kept: [Float]
            switch outcome {
            case .silent: continue
            case .rejected:
                changed = true
                continue
            case .raw: kept = Array(raw[chunk.start..<(chunk.start + chunk.length)])
            case .modified(let samples):
                changed = true
                kept = samples
            }
            guard VoiceMath.activeRMS(kept) > Self.silentRMS else { continue }
            keptAny = true
            let end = chunk.start + kept.count
            if olaSum.count < end {
                olaSum += repeatElement(0, count: end - olaSum.count)
                olaWeight += repeatElement(0, count: end - olaWeight.count)
            }
            // Full weight at the utterance's first and last samples, so nothing fades in or out there.
            let flatStart = chunk.start == 0, flatEnd = isFinal && end == raw.count, long = kept.count > half
            for offset in kept.indices {
                let flat = (flatStart && flatEnd) || (flatStart && long && offset < half)
                    || (flatEnd && long && offset >= half)
                let weight = flat ? 1 : hann[offset]
                olaSum[chunk.start + offset] += kept[offset] * weight
                olaWeight[chunk.start + offset] += weight
            }
        }
    }

    private func finalize(_ range: Range<Int>) -> [Float] {
        guard changed else { return Array(raw[range]) }
        return range.map { index in
            guard index < olaWeight.count, olaWeight[index] >= 1e-4 else { return 0 }
            return min(1, max(-1, olaSum[index] / olaWeight[index]))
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

    func z(_ samples: some Collection<Float>) -> Float? {
        guard let embedding = try? embedder.embed(Array(samples)) else { return nil }
        return profile.score(embedding: embedding, micID: micID, at: clock()).z
    }

    func floor(_ sampleCount: Int) -> Float {
        profile.rejectFloor(shortUtterance: Double(sampleCount) / AudioFormat.sampleRate < Self.shortUtteranceSeconds)
    }

    /// Judges a chunk without separation: one turn of one voice as a whole, anything else turn by turn.
    func gate(_ samples: [Float], segmentation: SegmentationResult, isOnlyChunk: Bool) -> ChunkOutcome {
        guard segmentation.speakers.count == 1, segmentation.speakers[0].allSpans.count <= 1 else {
            return gateTurns(samples, segmentation: segmentation)
        }
        if isOnlyChunk && Double(samples.count) / AudioFormat.sampleRate < Self.shortCommandSeconds { return .raw }
        guard let z = z(samples) else { return .raw }
        return z >= floor(samples.count) ? .raw : .rejected
    }

    /// Keeps the turns that sound like the user, each judged on its solo speech when it has a quarter-second of it.
    /// All kept: the chunk is untouched; none: rejected; some: the others are masked out.
    func gateTurns(_ samples: [Float], segmentation: SegmentationResult) -> ChunkOutcome {
        var kept: [SpeechSpan] = []
        var judged = false, dropped = false
        for speaker in segmentation.speakers {
            let spans = speaker.soloSeconds >= Self.minimumSoloSeconds ? speaker.soloSpans : speaker.allSpans
            for span in spans where span.durationSeconds >= Self.minimumTurnSeconds {
                judged = true
                if let z = z(samples[span.start..<min(span.end, samples.count)]), z < floor(span.sampleCount) {
                    dropped = true
                } else {
                    kept.append(span)
                }
            }
        }
        if !judged {
            guard let z = z(samples) else { return .raw }
            return z >= floor(samples.count) ? .raw : .rejected
        }
        if kept.isEmpty { return .rejected }
        if !dropped { return .raw }
        return .modified(vDSP.multiply(samples, VoiceMath.mask(sampleCount: samples.count, spans: kept,
                                                               pad: Self.turnPadSeconds, fade: Self.turnFadeSeconds)))
    }

    /// Separates an overlapping chunk and chooses between the user's stem, the raw chunk and nothing.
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
        func stemZ(_ stem: [Float], _ rms: Float) -> Float {
            rms > StreamingVoiceIsolator.silentRMS ? z(stem) ?? Self.silentStemZ : Self.silentStemZ
        }
        let first = fit(stems.stem0), second = fit(stems.stem1)
        let firstRMS = VoiceMath.activeRMS(first), secondRMS = VoiceMath.activeRMS(second)
        let firstZ = stemZ(first, firstRMS), secondZ = stemZ(second, secondRMS)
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
        // Mask someone else's solo turns (a TV's lead-in or tail), keeping the overlap and the user's own turns.
        var keep = segmentation.overlapSpans
        var rejectedSolo = false
        for speaker in segmentation.speakers {
            for span in speaker.soloSpans where span.durationSeconds >= Self.minimumSoloSeconds {
                if let spanZ = z(samples[span.start..<min(span.end, count)]), spanZ < floor(span.sampleCount) {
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

    /// The whole recording's report: its embedding and whether it is clean enough to learn from or to recover with.
    /// A `nil` decision is a suppression, measured by the recording's speech.
    func report(raw: [Float], micID: String, decision: VoiceIsolationDecision?) -> VoiceIsolationReport {
        let segmentation = raw.isEmpty ? nil : try? segmenter.segment(raw)
        let speech = segmentation?.speechSeconds ?? 0
        let decision = decision ?? .suppressed(rawSpeechSeconds: speech)
        guard let segmentation, segmentation.speakers.count == 1, segmentation.overlapSeconds <= 0.08, speech >= 1.2,
              let embedding = try? embedder.embed(raw) else {
            return VoiceIsolationReport(rawSamples: raw, micID: micID, decision: decision)
        }
        let snr = VoiceMath.snrDecibels(raw)
        // The cosine between the two halves: near 1 for one voice throughout. Under 2.2 s is too short to split.
        var homogeneity: Float = 1
        if Double(raw.count) >= 2.2 * AudioFormat.sampleRate {
            let middle = raw.count / 2
            homogeneity = (try? VoiceMath.dot(VoiceMath.l2Normalize(embedder.embed(Array(raw[..<middle]))),
                                              VoiceMath.l2Normalize(embedder.embed(Array(raw[middle...]))))) ?? 0
        }
        return VoiceIsolationReport(
            rawSamples: raw, micID: micID, decision: decision, candidateEmbedding: VoiceMath.l2Normalize(embedding),
            isPureForAdaptation: segmentation.overlapSeconds <= 0.05 && speech >= 2.0 && snr >= 10
                && homogeneity >= 0.55,
            isPureForRecovery: snr >= 8)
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
