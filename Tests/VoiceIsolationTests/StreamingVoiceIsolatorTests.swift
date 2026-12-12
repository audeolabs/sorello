import DictationCore
import Foundation
import Synchronization
import Testing
@testable import VoiceIsolation

@Suite(.timeLimit(.minutes(1))) struct StreamingVoiceIsolatorTests {
    static let chunk = 32_776
    static let hop = 24_582

    /// What one dictation came to: the decision, every sample passed on (drained during capture, then the tail),
    /// how much drained before `finish`, and the report, whether it was immediate or deferred.
    struct Outcome {
        var decision: VoiceIsolationDecision
        var audio: [Float]
        var drainedDuringCapture: Int
        var report: VoiceIsolationReport?
        var reportWasDeferred: Bool
    }

    struct Harness {
        let segmenter = SourceSegmenter()
        let separator: SourceSeparator
        let embedder: SourceEmbedder
        let profile = ProfileFixtures.enrolled()

        init(separator: SourceSeparator = SourceSeparator(), embedder: SourceEmbedder = SourceEmbedder()) {
            self.separator = separator
            self.embedder = embedder
        }

        func session(separateOverlaps: Bool = true, micID: String = "builtin") -> StreamingVoiceIsolator {
            StreamingVoiceIsolator(micID: micID, separateOverlaps: separateOverlaps, profile: profile,
                                   segmenter: segmenter, embedder: embedder, separator: separator,
                                   clock: { ProfileFixtures.start })
        }

        func run(_ samples: [Float], separateOverlaps: Bool = true, piece: Int = 8_000) async -> Outcome {
            let session = session(separateOverlaps: separateOverlaps)
            var audio: [Float] = []
            for start in stride(from: 0, to: samples.count, by: piece) {
                audio += await session.appendAndDrain(Array(samples[start..<min(samples.count, start + piece)]))
            }
            let drained = audio.count
            let finish = await session.finish()
            audio += finish.tailSamples
            let report: VoiceIsolationReport?, deferred: Bool
            switch finish.report {
            case .immediate(let r): (report, deferred) = (r, false)
            case .deferred(let make): (report, deferred) = (await make(), true)
            case nil: (report, deferred) = (nil, false)
            }
            return Outcome(decision: finish.decision, audio: audio, drainedDuringCapture: drained, report: report,
                           reportWasDeferred: deferred)
        }
    }

    static func isFiltered(_ decision: VoiceIsolationDecision) -> Bool {
        if case .filtered = decision { true } else { false }
    }

    static func suppressedSpeech(_ decision: VoiceIsolationDecision) -> Double? {
        if case .suppressed(let seconds) = decision { seconds } else { nil }
    }

    static func level(_ sample: Float) -> Float { abs(sample) }

    // MARK: One voice

    @Test func cleanSpeechPassesRawAndReportsAfterThePaste() async throws {
        let samples = audio(nil, seconds: 0.5) + audio(.user, seconds: 2.5)
        let harness = Harness()
        let session = harness.session()
        let drained = await session.appendAndDrain(samples)
        #expect(drained.isEmpty)
        #expect(harness.segmenter.calls == [Self.chunk])
        let finish = await session.finish()
        // Only the trailing partial chunk was judged on release; the whole recording waits for the report.
        #expect(harness.segmenter.calls == [Self.chunk, samples.count - Self.hop])
        #expect(finish.decision == .passRaw)
        #expect(finish.tailSamples == samples)
        guard case .deferred(let makeReport) = finish.report else {
            Issue.record("Expected deferred report")
            return
        }
        let report = await makeReport()
        #expect(harness.segmenter.calls.last == samples.count)
        #expect(report.decision == .passRaw && report.rawSamples == samples && report.micID == "builtin")
        #expect(report.isPureForAdaptation && report.isPureForRecovery)
        #expect(close(report.candidateEmbedding ?? [], VoiceSpace.user))
        #expect(harness.separator.calls == 0)
    }

    @Test func chunkingDoesNotDependOnHowAudioArrives() async {
        let samples = audio(.user, seconds: 1.5) + audio(.bystander, seconds: 1.5) + audio(.user, seconds: 2.0)
        let whole = await Harness().run(samples, piece: samples.count)
        let pieces = await Harness().run(samples, piece: 37)
        #expect(whole.audio == pieces.audio)
        #expect(whole.decision == pieces.decision)
        #expect(Self.isFiltered(whole.decision))
    }

    @Test func silenceAndNothingAreSuppressed() async {
        let silence = await Harness().run(audio(nil, seconds: 2))
        #expect(silence.decision == .suppressed(rawSpeechSeconds: 0))
        #expect(silence.audio.isEmpty)
        let empty = await Harness().run([])
        #expect(empty.decision == .suppressed(rawSpeechSeconds: 0))
        #expect(empty.report?.candidateEmbedding == nil)
    }

    @Test func aLoneShortCommandIsTooShortToJudge() async {
        // z 1.0 is under both floors, but 0.6 s alone passes.
        #expect(await Harness().run(audio(.mumble, seconds: 0.6)).decision == .passRaw)
        let longer = await Harness().run(audio(.mumble, seconds: 1.0))
        #expect((Self.suppressedSpeech(longer.decision) ?? 0) > 0.9)
    }

    @Test func aPauseBetweenTwoOfTheUsersTurnsPassesRaw() async {
        let samples = audio(.user, seconds: 0.8) + audio(nil, seconds: 0.6) + audio(.user, seconds: 0.8)
        #expect(await Harness().run(samples).decision == .passRaw)
    }

    @Test func aBystandersTurnIsMaskedOut() async throws {
        let samples = audio(.user, seconds: 1.5) + audio(.bystander, seconds: 1.5)
        let harness = Harness()
        let outcome = await harness.run(samples)
        #expect(Self.isFiltered(outcome.decision))
        #expect(outcome.audio.count == samples.count)
        #expect(outcome.audio[10_000] == samples[10_000])
        #expect(outcome.audio[30_000] == 0 && outcome.audio[40_000] == 0)
        #expect(harness.separator.calls == 0)
        let report = try #require(outcome.report)
        #expect(!report.isPureForAdaptation && !report.isPureForRecovery && report.candidateEmbedding == nil)
    }

    @Test func keptAudioComesThroughUnchangedAcrossChunkBoundaries() async {
        // Chunks 0 (raw) and 1 (masked) overlap over 24 582..<32 776, where both keep the user: the Hann
        // overlap-add gives back the samples themselves. Chunk 2 is the bystander alone.
        let samples = audio(.user, seconds: 3) + audio(.bystander, seconds: 2)
        let outcome = await Harness().run(samples)
        #expect(Self.isFiltered(outcome.decision))
        #expect(outcome.drainedDuringCapture == Self.hop)
        for index in stride(from: 0, to: 46_000, by: 997) {
            #expect(abs(outcome.audio[index] - samples[index]) < 1e-6, "sample \(index)")
        }
        #expect(outcome.audio[60_000] == 0 && outcome.audio[70_000] == 0)
    }

    @Test func aVoiceUnderTheFloorIsSuppressedWithAReportReadyForThatWasMe() async throws {
        let samples = audio(nil, seconds: 0.5) + audio(.mumble, seconds: 2.5)
        let harness = Harness()
        let outcome = await harness.run(samples)
        #expect(abs((Self.suppressedSpeech(outcome.decision) ?? 0) - 2.5) < 0.05)
        #expect(outcome.audio.isEmpty && !outcome.reportWasDeferred)
        let report = try #require(outcome.report)
        #expect(report.isPureForRecovery)
        let candidate = try #require(report.candidateEmbedding)
        #expect(close(candidate, Source.mumble.embedding))
        // Confirming it lets the same voice through for the next 72 hours.
        #expect(harness.profile.confirmThatWasMe(embedding: candidate, isPureForRecovery: true,
                                                 at: ProfileFixtures.start))
        #expect(await harness.run(samples).decision == .passRaw)
    }

    @Test func aCommandTooShortForASpeakerPassesAndABlipIsSilence() async {
        // 0.20 s of speech is speech, but under the decoder's quarter-second speaker: too short to judge, it passes.
        let command = audio(nil, seconds: 0.3) + audio(.tv, seconds: 0.20)
        let outcome = await Harness().run(command)
        #expect(outcome.decision == .passRaw)
        #expect(outcome.audio == command)
        // 0.10 s is under the 0.12 s of speech a chunk needs to be more than silence.
        let blip = await Harness().run(audio(nil, seconds: 0.3) + audio(.tv, seconds: 0.10))
        #expect(Self.suppressedSpeech(blip.decision) != nil && blip.audio.isEmpty)
    }

    @Test func theReportJudgesTheSpeechNotTheSilenceAroundIt() async throws {
        // Halving the whole recording would set 2.5 s of silence against the voice; its speech is one voice.
        let samples = audio(nil, seconds: 2.5) + audio(.user, seconds: 2.5)
        let outcome = await Harness().run(samples)
        #expect(outcome.decision == .passRaw)
        let report = try #require(outcome.report)
        #expect(report.isPureForAdaptation && report.isPureForRecovery)
        #expect(close(report.candidateEmbedding ?? [], VoiceSpace.user))
    }

    @Test func aSuppressedDictationIsNeverPureForAdaptation() async throws {
        // Clean, long and one voice, but suppressed: it can be recovered with, never learned from.
        let outcome = await Harness().run(audio(nil, seconds: 0.5) + audio(.mumble, seconds: 2.5))
        #expect(Self.suppressedSpeech(outcome.decision) != nil)
        let report = try #require(outcome.report)
        #expect(report.isPureForRecovery && !report.isPureForAdaptation)
        #expect(report.candidateEmbedding != nil)
    }

    @Test func someoneElseAloneDrainsNothing() async {
        let outcome = await Harness().run(audio(.tv, seconds: 5))
        #expect(outcome.drainedDuringCapture == 0 && outcome.audio.isEmpty)
        #expect(Self.suppressedSpeech(outcome.decision) != nil)
        #expect(outcome.report != nil && !outcome.reportWasDeferred)
    }

    @Test func theUsersSpeechDrainsWhileTheyAreStillTalking() async {
        let samples = audio(.user, seconds: 6)
        let outcome = await Harness().run(samples)
        #expect(outcome.decision == .passRaw)
        #expect(outcome.drainedDuringCapture >= 2 * Self.hop)
        #expect(outcome.audio == samples)
    }

    // MARK: Overlap

    @Test func anOverlappingTVIsSeparatedAway() async {
        let samples = audio(.user, samples: 8_000) + audio(.userOverTV, samples: Self.chunk - 8_000)
        let harness = Harness()
        let outcome = await harness.run(samples)
        #expect(Self.isFiltered(outcome.decision))
        #expect(harness.separator.calls == 1)
        #expect(abs(Self.level(outcome.audio[4_000]) - 0.1) < 1e-5)
        #expect(abs(Self.level(outcome.audio[20_000]) - 0.1) < 1e-5)
        #expect(outcome.audio[20_000].sign == samples[20_000].sign)
    }

    @Test func overlapIsLeftAloneWhenSeparationIsOff() async {
        let samples = audio(.user, samples: 8_000) + audio(.userOverTV, samples: Self.chunk - 8_000)
        let harness = Harness()
        #expect(await harness.run(samples, separateOverlaps: false).decision == .passRaw)
        #expect(harness.separator.calls == 0)
    }

    @Test func withSeparationOffTheUsersOverlapIsKeptWhileTheTVsOwnTurnIsMasked() async {
        // The user alone, then the user over the TV, then the TV alone: the user's speech is kept through the
        // overlap, and only the TV's own turn is masked out.
        let samples = audio(.user, samples: 9_600) + audio(.userOverTV, samples: 12_800) + audio(.tv, samples: 9_600)
        let outcome = await Harness().run(samples, separateOverlaps: false)
        #expect(Self.isFiltered(outcome.decision))
        #expect(outcome.audio.count == samples.count)
        for index in [1_000, 9_000, 12_000, 16_000, 21_000] {
            #expect(abs(outcome.audio[index] - samples[index]) < 1e-6, "sample \(index)")
        }
        #expect(outcome.audio[28_000] == 0 && outcome.audio[31_000] == 0)
    }

    @Test func oneVoiceSplitInTwoPassesRaw() async {
        let harness = Harness()
        #expect(await harness.run(audio(.misheardOverlap, samples: Self.chunk)).decision == .passRaw)
        #expect(harness.separator.calls == 1)
    }

    @Test func twoOtherVoicesAtOnceAreSuppressed() async {
        let outcome = await Harness().run(audio(.tvOverBystander, samples: Self.chunk))
        #expect(Self.suppressedSpeech(outcome.decision) != nil)
    }

    @Test func theWinningStemMustClearTheFloorByHalfAZ() async {
        // The lookalike scores 1.875: enough alone (floor 1.6), not as the better of two stems (1.6 + 0.5).
        #expect(Self.suppressedSpeech(await Harness().run(audio(.lookalikeOverTV, samples: Self.chunk)).decision)
                != nil)
        #expect(await Harness().run(audio(.lookalike, samples: Self.chunk)).decision == .passRaw)
    }

    @Test func withoutARealInterfererTheStemMustBeatTheRawChunk() async {
        // The split-off part is too quiet to be anyone. Over a hum the stem scores well above the raw chunk and
        // replaces it; with a mere echo the raw chunk already scores as well, and is kept.
        let hum = await Harness().run(audio(.userOverHum, samples: Self.chunk))
        #expect(Self.isFiltered(hum.decision))
        #expect(abs(Self.level(hum.audio[10_000]) - 0.1) < 1e-5)
        #expect(await Harness().run(audio(.userEcho, samples: Self.chunk)).decision == .passRaw)
    }

    @Test func aTVsLeadInBeforeTheOverlapIsMasked() async {
        // The separator leaks a little TV into the user's stem; the TV's own turn fails and is masked out.
        let samples = audio(.tv, samples: 8_000) + audio(.userOverTV, samples: 16_582)
            + audio(.user, samples: Self.chunk - 24_582)
        let outcome = await Harness().run(samples)
        #expect(outcome.audio[1_000] == 0)
        #expect(abs(Self.level(outcome.audio[16_000]) - 0.1) < 1e-5)
        #expect(abs(Self.level(outcome.audio[30_000]) - 0.1) < 1e-5)
    }

    @Test func aFailedSeparationFallsBackToJudgingTurns() async {
        let harness = Harness(separator: SourceSeparator(.fail))
        #expect(await harness.run(audio(.userOverTV, samples: Self.chunk)).decision == .passRaw)
        #expect(harness.separator.calls == 1)
    }

    @Test func anEmbedderFailureOnAStemFallsBackToJudgingTurns() async {
        // The user's stem cannot be embedded. Scored as silence it would lose to the TV and suppress the dictation;
        // instead the chunk is judged turn by turn, where the user's voice is heard.
        let harness = Harness(embedder: SourceEmbedder(failsOn: [.user]))
        let outcome = await harness.run(audio(.userOverTV, samples: Self.chunk))
        #expect(harness.separator.calls == 1)
        #expect(outcome.decision == .passRaw)
        #expect(outcome.audio == audio(.userOverTV, samples: Self.chunk))
    }

    @Test func atMostThreeSeparationsWaitAndLaterOverlapIsJudgedByTurns() async {
        let harness = Harness(separator: SourceSeparator(.waitForRelease))
        let session = harness.session()
        // Five overlapping chunks arrive at once, while the first separation is still running.
        let samples = audio(.userOverTV, samples: Self.chunk + 4 * Self.hop)
        _ = await session.appendAndDrain(samples)
        harness.separator.release()
        let finish = await session.finish()
        #expect(harness.separator.calls == 3)
        // The three separated chunks lose the TV; the two judged by turns keep the user over it.
        #expect(Self.isFiltered(finish.decision))
    }

    @Test func aTinyTrailingOverlapIsNotSeparated() async {
        let harness = Harness()
        _ = await harness.run(audio(.user, samples: Self.chunk) + audio(.userOverTV, samples: 4_000))
        #expect(harness.separator.calls == 0)
    }

    // MARK: Cancelling

    @Test func cancelStopsSeparationAndPassesNothingOn() async {
        let harness = Harness(separator: SourceSeparator(.waitForCancellation))
        let session = harness.session()
        // Two overlapping chunks: the first separates and waits, the second queues behind it.
        _ = await session.appendAndDrain(audio(.userOverTV, samples: Self.chunk + Self.hop))
        var started = harness.separator.started.makeAsyncIterator()
        _ = await started.next()
        await session.cancel()
        #expect(harness.separator.wasCancelled)
        #expect(harness.separator.calls == 1)
        #expect(await session.appendAndDrain(audio(.user, samples: Self.chunk)).isEmpty)
        let finish = await session.finish()
        #expect(finish.decision == .passRaw && finish.tailSamples.isEmpty)
        #expect(finish.report == nil)
    }

    // MARK: Sliding window & bounded working storage

    /// A separator that tracks concurrency and lets tests hold and release individual calls deterministically without
    /// polling.
    private final class ControllableSeparator: OverlapSeparating {
        private struct State {
            var calls = 0
            var active = 0
            var maxActive = 0
            var callOrder: [Int] = []
            var cancelledCalls: Set<Int> = []
            var released: Set<Int> = []
            var releaseAll = false
            var failOnCalls: Set<Int> = []
            var waiters: [Int: CheckedContinuation<Void, any Error>] = [:]
        }

        private let state: Mutex<State>
        let started: AsyncStream<Int>
        private let startedContinuation: AsyncStream<Int>.Continuation

        init(failOnCalls: Set<Int> = []) {
            state = Mutex(State(failOnCalls: failOnCalls))
            (started, startedContinuation) = AsyncStream.makeStream(of: Int.self)
        }

        var calls: Int { state.withLock { $0.calls } }
        var maxActive: Int { state.withLock { $0.maxActive } }
        var callOrder: [Int] { state.withLock { $0.callOrder } }
        var cancelledCalls: Set<Int> { state.withLock { $0.cancelledCalls } }

        func release(call index: Int) {
            let waiter = state.withLock { s -> CheckedContinuation<Void, any Error>? in
                _ = s.released.insert(index)
                return s.waiters.removeValue(forKey: index)
            }
            waiter?.resume()
        }

        func releaseAll() {
            let waiters = state.withLock { s -> [CheckedContinuation<Void, any Error>] in
                s.releaseAll = true
                let pending = Array(s.waiters.values)
                s.waiters.removeAll()
                return pending
            }
            for waiter in waiters { waiter.resume() }
        }

        func separateChunk(_ chunk32776: [Float]) async throws -> (stem0: [Float], stem1: [Float]) {
            let callIndex: Int = state.withLock { s in
                let idx = s.calls
                s.calls += 1
                s.active += 1
                s.maxActive = max(s.maxActive, s.active)
                s.callOrder.append(idx)
                return idx
            }
            defer { state.withLock { $0.active -= 1 } }
            startedContinuation.yield(callIndex)

            try await withTaskCancellationHandler {
                try await withCheckedThrowingContinuation { (continuation: CheckedContinuation<Void, any Error>) in
                    enum Action { case resume, cancel, wait }
                    let action: Action = state.withLock { s in
                        if Task.isCancelled {
                            _ = s.cancelledCalls.insert(callIndex)
                            return .cancel
                        }
                        if s.releaseAll || s.released.contains(callIndex) { return .resume }
                        s.waiters[callIndex] = continuation
                        return .wait
                    }
                    switch action {
                    case .resume: continuation.resume()
                    case .cancel: continuation.resume(throwing: CancellationError())
                    case .wait: break
                    }
                }
            } onCancel: {
                let waiter = state.withLock { s -> CheckedContinuation<Void, any Error>? in
                    _ = s.cancelledCalls.insert(callIndex)
                    return s.waiters.removeValue(forKey: callIndex)
                }
                waiter?.resume(throwing: CancellationError())
            }

            if state.withLock({ $0.failOnCalls.contains(callIndex) }) {
                throw VoiceIsolationError.inferenceFailed("injected failure on call \(callIndex)")
            }
            var stem0 = [Float](repeating: 0, count: chunk32776.count)
            var stem1 = stem0
            for (index, sample) in chunk32776.enumerated() {
                guard let source = Source.of(sample) else { continue }
                let sign: Float = sample < 0 ? -1 : 1
                stem0[index] = sign * source.separated.0
                stem1[index] = sign * source.separated.1
            }
            return (stem0, stem1)
        }
    }

    /// A segmenter that returns a fixed segmentation for fast long-stream tests, optionally failing on specific calls.
    private final class ScriptedSegmenter: VoiceSegmenting {
        private let state: Mutex<(call: Int, failOnCalls: Set<Int>)>
        private let delegate: SourceSegmenter?
        private let fixedSpeechSeconds: Double

        init(delegate: SourceSegmenter? = nil, fixedSpeechSeconds: Double = 1.0, failOnCalls: Set<Int> = []) {
            self.delegate = delegate
            self.fixedSpeechSeconds = fixedSpeechSeconds
            state = Mutex((0, failOnCalls))
        }

        func segment(_ samples: [Float]) throws -> SegmentationResult {
            let shouldFail = state.withLock { s -> Bool in
                let idx = s.call
                s.call += 1
                return s.failOnCalls.contains(idx)
            }
            if shouldFail { throw VoiceIsolationError.inferenceFailed("injected segmenter failure") }
            if let delegate { return try delegate.segment(samples) }
            return SegmentationResult(sampleCount: samples.count, frameCount: 0, speakers: [], overlapSpans: [],
                                      overlapSeconds: 0, speechSeconds: fixedSpeechSeconds)
        }
    }

    /// A segmenter that classifies chunks as a single speaker of a given source (fast for long prefix tests).
    private final class SingleSpeakerSegmenter: VoiceSegmenting {
        /// Samples with magnitude at or below this are treated as non-speech background noise.
        let noiseFloor: Float

        init(noiseFloor: Float = 0) { self.noiseFloor = noiseFloor }

        func segment(_ samples: [Float]) throws -> SegmentationResult {
            let count = samples.count
            guard count > 0 else { return .empty }
            var firstSpeech: Int?
            var lastSpeech: Int?
            for (idx, sample) in samples.enumerated() where abs(sample) > noiseFloor {
                if firstSpeech == nil { firstSpeech = idx }
                lastSpeech = idx
            }
            guard let start = firstSpeech, let end = lastSpeech else {
                return SegmentationResult(sampleCount: count, frameCount: 0, speakers: [], overlapSpans: [],
                                          overlapSeconds: 0, speechSeconds: 0)
            }
            let span = SpeechSpan(start: start, end: end + 1)
            let seconds = span.durationSeconds
            let track = SpeakerTrack(id: 0, allSpans: [span], soloSpans: [span], allSeconds: seconds, soloSeconds: seconds)
            return SegmentationResult(sampleCount: count, frameCount: 0, speakers: [track], overlapSpans: [],
                                      overlapSeconds: 0, speechSeconds: seconds)
        }
    }

    /// Independent flat-array reference implementation of the Hann overlap-add contract (no ring buffer or retirement).
    private struct ReferenceOverlapAdd {
        enum ChunkKind { case silent, raw, rejected, modified([Float]) }

        static let hann: [Float] = (0..<StreamingVoiceIsolator.chunkSamples).map {
            0.5 - 0.5 * cos(2 * Float.pi * Float($0) / Float(StreamingVoiceIsolator.chunkSamples - 1))
        }
        static let minKeptWeight: Float = 1e-3

        static func combine(raw: [Float], chunks: [(range: Range<Int>, kind: ChunkKind)]) -> (changed: Bool, keptAny: Bool, audio: [Float]) {
            var sum = [Float](repeating: 0, count: raw.count)
            var weight = [Float](repeating: 0, count: raw.count)
            var changed = false
            var keptAny = false
            for (range, kind) in chunks {
                let start = range.lowerBound, length = range.count
                let kept: [Float]?
                switch kind {
                case .silent: continue
                case .rejected:
                    changed = true
                    kept = nil
                case .raw:
                    kept = Array(raw[range])
                case .modified(let samples):
                    changed = true
                    kept = Array(samples.prefix(length))
                }
                if let samples = kept {
                    guard VoiceMath.activeRMS(samples) > StreamingVoiceIsolator.silentRMS else { continue }
                    keptAny = true
                    for offset in samples.indices {
                        let w = max(hann[offset], minKeptWeight)
                        sum[start + offset] += samples[offset] * w
                        weight[start + offset] += w
                    }
                } else {
                    for offset in 0..<length { weight[start + offset] += hann[offset] }
                }
            }
            guard keptAny else { return (changed, false, []) }
            guard changed else { return (false, true, raw) }
            let audio = (0..<raw.count).map { idx -> Float in
                guard weight[idx] >= 1e-4 else { return 0 }
                return min(1, max(-1, sum[idx] / weight[idx]))
            }
            return (true, true, audio)
        }
    }

    @Test func longPassThroughRetiresChunksAndOverlapWindowAndPreservesExactOutput() async throws {
        let profile = ProfileFixtures.enrolled()
        let session = StreamingVoiceIsolator(micID: "builtin", separateOverlaps: false, profile: profile,
                                             segmenter: ScriptedSegmenter(), embedder: SourceEmbedder(), separator: nil,
                                             clock: { ProfileFixtures.start })
        let blockSize = 1_600
        let blockCount = 600 // 960,000 samples (60 s, ~39 full chunks)
        let block: [Float] = (0..<blockSize).map { Float(0.2 * sin(0.1 * Double($0))) }

        var expected: [Float] = []
        expected.reserveCapacity(blockSize * blockCount)
        var output: [Float] = []
        output.reserveCapacity(blockSize * blockCount)

        for step in 0..<blockCount {
            expected.append(contentsOf: block)
            let drained = await session.appendAndDrain(block)
            output.append(contentsOf: drained)
            if step % 60 == 59 {
                let metrics = await session.workingStorageMetrics
                #expect(metrics.bufferedChunkCount <= 1, "step \(step): \(metrics)")
                #expect(metrics.pendingSeparationCount == 0)
                #expect(metrics.retainedModifiedSampleCount == 0)
                #expect(metrics.overlapWindowSampleCount <= Self.chunk, "step \(step): \(metrics)")
            }
        }
        #expect(output.count >= 35 * Self.hop)
        let finish = await session.finish()
        output.append(contentsOf: finish.tailSamples)
        #expect(finish.decision == .passRaw)
        #expect(output == expected)

        let postMetrics = await session.workingStorageMetrics
        #expect(postMetrics.bufferedChunkCount == 0)
        #expect(postMetrics.overlapWindowSampleCount == 0)
        #expect(postMetrics.overlapWindowCapacity == 0)

        guard case .deferred(let makeReport) = finish.report else {
            Issue.record("Expected deferred report")
            return
        }
        let report = await makeReport()
        #expect(report.decision == .passRaw)
        #expect(report.rawSamples == expected)
    }

    @Test func longFilteredStreamRetiresMaskedOutcomesAndMatchesBatchOutput() async {
        // 15 alternating user/bystander turns (~30 s, ~19 full chunks), producing many turn-masked chunks.
        let pattern = audio(.user, seconds: 1.0) + audio(.bystander, seconds: 1.0)
        var samples: [Float] = []
        for _ in 0..<15 { samples.append(contentsOf: pattern) }

        let reference = await Harness().run(samples, separateOverlaps: false, piece: samples.count)

        let harness = Harness()
        let session = harness.session(separateOverlaps: false)
        var streamed: [Float] = []
        let piece = 4_000
        for start in stride(from: 0, to: samples.count, by: piece) {
            streamed += await session.appendAndDrain(Array(samples[start..<min(samples.count, start + piece)]))
            let metrics = await session.workingStorageMetrics
            #expect(metrics.bufferedChunkCount <= 1, "start \(start): \(metrics)")
            #expect(metrics.retainedModifiedSampleCount == 0)
            #expect(metrics.overlapWindowSampleCount <= Self.chunk, "start \(start): \(metrics)")
        }
        let finish = await session.finish()
        streamed += finish.tailSamples
        #expect(finish.decision == reference.decision)
        #expect(streamed == reference.audio)
        let postMetrics = await session.workingStorageMetrics
        #expect(postMetrics.bufferedChunkCount == 0 && postMetrics.overlapWindowCapacity == 0)
    }

    @Test func longRejectedPrefixRemainsBoundedAndMatchesIndependentHannFadeOracle() async throws {
        // 25 full hops of rejected bystander speech (~38 s), followed by 3 s of user speech.
        let rejectedLength = 25 * Self.hop
        let rejectedPrefix = audio(.bystander, samples: rejectedLength)
        let userTail = audio(.user, seconds: 3.0)
        let fullSamples = rejectedPrefix + userTail

        let profile = ProfileFixtures.enrolled()
        let session = StreamingVoiceIsolator(micID: "builtin", separateOverlaps: false, profile: profile,
                                             segmenter: SingleSpeakerSegmenter(), embedder: SourceEmbedder(),
                                             separator: nil, clock: { ProfileFixtures.start })

        // Stream the long rejected prefix in 4,000-sample blocks.
        for start in stride(from: 0, to: rejectedPrefix.count, by: 4_000) {
            let chunk = Array(rejectedPrefix[start..<min(rejectedPrefix.count, start + 4_000)])
            let drained = await session.appendAndDrain(chunk)
            #expect(drained.isEmpty, "rejected prefix must not drain audio")
            let metrics = await session.workingStorageMetrics
            #expect(metrics.bufferedChunkCount <= 1, "start \(start): \(metrics)")
            #expect(metrics.overlapWindowSampleCount <= Self.chunk, "start \(start): \(metrics)")
        }

        // Now stream the user's speech and finish.
        var output: [Float] = []
        for start in stride(from: 0, to: userTail.count, by: 4_000) {
            let chunk = Array(userTail[start..<min(userTail.count, start + 4_000)])
            output += await session.appendAndDrain(chunk)
        }
        let finish = await session.finish()
        output += finish.tailSamples

        #expect(Self.isFiltered(finish.decision))
        #expect(output.count == fullSamples.count)

        // Independent oracle: SingleSpeakerSegmenter labels every chunk as one speaker; chunks 0..24 have >75%
        // bystander so their blended embedding scores below floor (rejected), while chunk 25+ are pure user (raw).
        let embedder = SourceEmbedder()
        var refChunks: [(range: Range<Int>, kind: ReferenceOverlapAdd.ChunkKind)] = []
        var nextStart = 0
        while nextStart + Self.chunk <= fullSamples.count {
            let range = nextStart..<(nextStart + Self.chunk)
            let z = profile.score(embedding: try embedder.embed(Array(fullSamples[range])), micID: "builtin",
                                  at: ProfileFixtures.start).z
            refChunks.append((range, z >= profile.rejectFloor(shortUtterance: false) ? .raw : .rejected))
            nextStart += Self.hop
        }
        if fullSamples.count > (refChunks.last?.range.upperBound ?? 0) {
            let range = nextStart..<fullSamples.count
            let z = profile.score(embedding: try embedder.embed(Array(fullSamples[range])), micID: "builtin",
                                  at: ProfileFixtures.start).z
            let short = Double(range.count) / AudioFormat.sampleRate < 1.25
            refChunks.append((range, z >= profile.rejectFloor(shortUtterance: short) ? .raw : .rejected))
        }
        let oracle = ReferenceOverlapAdd.combine(raw: fullSamples, chunks: refChunks)
        #expect(oracle.changed && oracle.keptAny)
        #expect(output == oracle.audio)

        // Independently check the Hann fade-in over the overlap between the last rejected chunk and the first kept
        // chunk: rejected weight is hann[hop + offset], kept weight is max(hann[offset], 1e-3).
        let firstKeptIndex = try #require(refChunks.firstIndex { if case .raw = $0.kind { true } else { false } })
        #expect(firstKeptIndex > 20)
        let transitionStart = firstKeptIndex * Self.hop
        #expect(output[0] == 0 && output[transitionStart / 2] == 0 && output[transitionStart - 1] == 0)
        let overlapLength = Self.chunk - Self.hop
        for offset in [0, overlapLength / 4, overlapLength / 2, (3 * overlapLength) / 4, overlapLength - 1] {
            let sampleIndex = transitionStart + offset
            let wRejected = ReferenceOverlapAdd.hann[Self.hop + offset]
            let wKept = max(ReferenceOverlapAdd.hann[offset], ReferenceOverlapAdd.minKeptWeight)
            let expectedFade = (fullSamples[sampleIndex] * wKept) / (wRejected + wKept)
            #expect(abs(output[sampleIndex] - expectedFade) < 1e-6, "transition offset \(offset)")
        }

        // Deferred report preserves the complete raw recording.
        guard case .deferred(let makeReport) = finish.report else {
            Issue.record("Expected deferred report")
            return
        }
        let report = await makeReport()
        #expect(report.rawSamples == fullSamples)
    }

    @Test func longRejectedPrefixSuppressedPreservesFullRawRecordingForRecovery() async throws {
        // 25 full hops of silence + the user's muffled voice (under floor -> rejected), never followed by kept speech.
        // At least 15% silence gives clean SNR so the suppressed report qualifies for "That Was Me" recovery.
        let samples = audio(nil, samples: 5 * Self.hop) + audio(.mumble, samples: 20 * Self.hop + 4_000)
        let profile = ProfileFixtures.enrolled()
        let session = StreamingVoiceIsolator(micID: "builtin", separateOverlaps: false, profile: profile,
                                             segmenter: SingleSpeakerSegmenter(), embedder: SourceEmbedder(),
                                             separator: nil, clock: { ProfileFixtures.start })

        for start in stride(from: 0, to: samples.count, by: 4_000) {
            let drained = await session.appendAndDrain(Array(samples[start..<min(samples.count, start + 4_000)]))
            #expect(drained.isEmpty)
            let metrics = await session.workingStorageMetrics
            #expect(metrics.bufferedChunkCount <= 1, "start \(start): \(metrics)")
            #expect(metrics.overlapWindowSampleCount <= Self.chunk, "start \(start): \(metrics)")
        }
        let finish = await session.finish()
        #expect(finish.tailSamples.isEmpty)
        let suppressedSeconds = try #require(Self.suppressedSpeech(finish.decision))
        let expectedSpeechSeconds = Double(20 * Self.hop + 4_000) / AudioFormat.sampleRate
        #expect(abs(suppressedSeconds - expectedSpeechSeconds) < 0.1)
        guard case .immediate(let report) = finish.report else {
            Issue.record("Expected immediate report for suppressed dictation")
            return
        }
        #expect(report.rawSamples == samples)
        #expect(report.isPureForRecovery && !report.isPureForAdaptation)
        #expect(close(report.candidateEmbedding ?? [], Source.mumble.embedding))
    }

    @Test func longQuietNoisePrefixPassesRawWhenUnchangedAndZerosWhenFiltered() async throws {
        // Non-zero quiet noise (0.001 < silentRMS 0.003) proves the difference between raw pass-through and OLA zeroing.
        let quietPrefix: [Float] = (0..<(10 * Self.hop)).map { $0 % 2 == 0 ? 0.001 : -0.001 }
        let profile = ProfileFixtures.enrolled()
        let segmenter = SingleSpeakerSegmenter(noiseFloor: 0.002)

        // 1. Quiet noise + user -> unchanged (`passRaw`): non-zero quiet prefix passes through untouched!
        let passSamples = quietPrefix + audio(.user, seconds: 3.0)
        let passSession = StreamingVoiceIsolator(micID: "builtin", separateOverlaps: false, profile: profile,
                                                 segmenter: segmenter, embedder: SourceEmbedder(), separator: nil,
                                                 clock: { ProfileFixtures.start })
        var passOut: [Float] = []
        for start in stride(from: 0, to: passSamples.count, by: 4_000) {
            passOut += await passSession.appendAndDrain(Array(passSamples[start..<min(passSamples.count, start + 4_000)]))
            let metrics = await passSession.workingStorageMetrics
            #expect(metrics.bufferedChunkCount <= 1 && metrics.overlapWindowSampleCount <= Self.chunk)
        }
        let passFinish = await passSession.finish()
        passOut += passFinish.tailSamples
        #expect(passFinish.decision == .passRaw)
        #expect(passOut == passSamples)
        #expect(passOut[0] == 0.001 && passOut[5 * Self.hop] == 0.001)

        // 2. Quiet noise + bystander + user -> `changed` turns true before the first drain: non-zero quiet prefix is zeroed!
        let filteredSamples = quietPrefix + audio(.bystander, seconds: 2.0) + audio(.user, seconds: 3.0)
        let filteredSession = StreamingVoiceIsolator(micID: "builtin", separateOverlaps: false, profile: profile,
                                                     segmenter: segmenter, embedder: SourceEmbedder(), separator: nil,
                                                     clock: { ProfileFixtures.start })
        var filteredOut: [Float] = []
        for start in stride(from: 0, to: filteredSamples.count, by: 4_000) {
            filteredOut += await filteredSession.appendAndDrain(
                Array(filteredSamples[start..<min(filteredSamples.count, start + 4_000)]))
        }
        let filteredFinish = await filteredSession.finish()
        filteredOut += filteredFinish.tailSamples
        #expect(Self.isFiltered(filteredFinish.decision))
        #expect(filteredOut.count == filteredSamples.count)
        // Non-zero quiet noise and the bystander turn before the user's kept speech are zeroed out.
        #expect(filteredOut[0] == 0 && filteredOut[5 * Self.hop] == 0 && filteredOut[9 * Self.hop] == 0)
        // User samples at the end pass through.
        #expect(abs(filteredOut[filteredSamples.count - 4_000] - filteredSamples[filteredSamples.count - 4_000]) < 1e-6)
    }

    @Test func longPassThroughWrappingRingTransitionsCleanlyIntoRejectedTail() async throws {
        // 12 hops of clean user speech (wrapping SlidingOverlapAdd many times while `!changed`), then 2 hops of
        // bystander speech (flipping `changed` to `true` across an already-drained boundary).
        let samples = audio(.user, samples: 12 * Self.hop) + audio(.bystander, samples: 2 * Self.hop + 4_000)
        let profile = ProfileFixtures.enrolled()
        let session = StreamingVoiceIsolator(micID: "builtin", separateOverlaps: false, profile: profile,
                                             segmenter: SingleSpeakerSegmenter(), embedder: SourceEmbedder(),
                                             separator: nil, clock: { ProfileFixtures.start })
        var output: [Float] = []
        for start in stride(from: 0, to: samples.count, by: 4_000) {
            output += await session.appendAndDrain(Array(samples[start..<min(samples.count, start + 4_000)]))
            let metrics = await session.workingStorageMetrics
            #expect(metrics.bufferedChunkCount <= 1 && metrics.overlapWindowSampleCount <= Self.chunk)
        }
        let finish = await session.finish()
        output += finish.tailSamples

        #expect(Self.isFiltered(finish.decision))
        #expect(output.count == samples.count)
        // Chunks 0..10 (pure user) drained raw unchanged before chunk 11's overlap with bystander; check exact match
        // against the independent reference oracle for the entire filtered transition and tail.
        let embedder = SourceEmbedder()
        var refChunks: [(range: Range<Int>, kind: ReferenceOverlapAdd.ChunkKind)] = []
        var nextStart = 0
        while nextStart + Self.chunk <= samples.count {
            let range = nextStart..<(nextStart + Self.chunk)
            let z = profile.score(embedding: try embedder.embed(Array(samples[range])), micID: "builtin",
                                  at: ProfileFixtures.start).z
            refChunks.append((range, z >= profile.rejectFloor(shortUtterance: false) ? .raw : .rejected))
            nextStart += Self.hop
        }
        if samples.count > (refChunks.last?.range.upperBound ?? 0) {
            let range = nextStart..<samples.count
            let z = profile.score(embedding: try embedder.embed(Array(samples[range])), micID: "builtin",
                                  at: ProfileFixtures.start).z
            let short = Double(range.count) / AudioFormat.sampleRate < 1.25
            refChunks.append((range, z >= profile.rejectFloor(shortUtterance: short) ? .raw : .rejected))
        }
        let oracle = ReferenceOverlapAdd.combine(raw: samples, chunks: refChunks)
        for index in samples.indices {
            #expect(abs(output[index] - oracle.audio[index]) < 1e-6, "sample \(index)")
        }
    }

    @Test func keptChunkFadedBelowSilentRMSByTrailingRejectionSuppressesDictation() async {
        // Chunk 0 (0..<32_776) has silence on 0..<30_000 and a brief quiet-ish user snippet right at 30_000..<32_776
        // (activeRMS > 0.003 so `keptAny` becomes true). Chunk 1 (24_582..<42_000) is a rejected trailing chunk whose
        // Hann weight over 30_000..<32_776 dominates Chunk 0's fading Hann tail, pulling the resulting tail's
        // activeRMS below `silentRMS` (0.003) with `drained == 0` -> must suppress!
        let quietUserLevel: Float = 0.005
        var samples = [Float](repeating: 0, count: 42_000)
        // Put 2,776 samples at 30_000..<32_776 (near the very end of chunk 0 where hann[offset] drops toward 0).
        for idx in 30_000..<32_776 { samples[idx] = idx % 2 == 0 ? quietUserLevel : -quietUserLevel }
        // Put bystander speech in 32_776..<42_000 so chunk 1 is rejected.
        for idx in 32_776..<42_000 { samples[idx] = idx % 2 == 0 ? Source.bystander.rawValue : -Source.bystander.rawValue }

        final class TwoChunkSegmenter: VoiceSegmenting {
            private let call = Mutex(0)
            func segment(_ samples: [Float]) throws -> SegmentationResult {
                let idx = call.withLock { c -> Int in defer { c += 1 }; return c }
                let span = SpeechSpan(start: 0, end: samples.count)
                let track = SpeakerTrack(id: 0, allSpans: [span], soloSpans: [span],
                                         allSeconds: span.durationSeconds, soloSeconds: span.durationSeconds)
                return SegmentationResult(sampleCount: samples.count, frameCount: 0,
                                          speakers: idx == 0 ? [] : [track], overlapSpans: [],
                                          overlapSeconds: 0, speechSeconds: span.durationSeconds)
            }
        }

        let session = StreamingVoiceIsolator(micID: "builtin", separateOverlaps: false, profile: ProfileFixtures.enrolled(),
                                             segmenter: TwoChunkSegmenter(), embedder: SourceEmbedder(), separator: nil,
                                             clock: { ProfileFixtures.start })
        let drained = await session.appendAndDrain(samples)
        #expect(drained.isEmpty)
        let finish = await session.finish()
        #expect(finish.tailSamples.isEmpty)
        #expect(Self.suppressedSpeech(finish.decision) != nil)
        guard case .immediate(let report) = finish.report else {
            Issue.record("Expected immediate suppressed report")
            return
        }
        #expect(report.rawSamples == samples)
    }

    @Test func seededDifferentialStreamsMatchIndependentOracle() async throws {
        // Deterministic LCG generating diverse multi-chunk streams with silence, quiet noise, user, and bystander.
        var rng: UInt64 = 0x50AE_1100_0001
        func nextInt(_ upperBound: Int) -> Int {
            rng = rng &* 6364136223846793005 &+ 1442695040888963407
            return Int((rng >> 33) % UInt64(upperBound))
        }
        let profile = ProfileFixtures.enrolled()
        let segmenter = SingleSpeakerSegmenter(noiseFloor: 0.002)
        let embedder = SourceEmbedder()

        for seed in 0..<24 {
            let segmentCount = 2 + nextInt(7)
            var samples: [Float] = []
            for _ in 0..<segmentCount {
                let len = 4_000 + nextInt(28_000)
                switch nextInt(4) {
                case 0: samples.append(contentsOf: [Float](repeating: 0, count: len))
                case 1: samples.append(contentsOf: (0..<len).map { $0 % 2 == 0 ? Float(0.001) : Float(-0.001) })
                case 2: samples.append(contentsOf: audio(.user, samples: len))
                default: samples.append(contentsOf: audio(.bystander, samples: len))
                }
            }
            // Add tiny deterministic jitter so OLA math is non-trivial while keeping sources identifiable.
            for i in samples.indices where abs(samples[i]) > 0.002 {
                let jitter = Float(nextInt(201) - 100) * 1e-5
                samples[i] += jitter
            }

            let piece = 500 + nextInt(15_000)
            let session = StreamingVoiceIsolator(micID: "builtin", separateOverlaps: false, profile: profile,
                                                 segmenter: segmenter, embedder: embedder, separator: nil,
                                                 clock: { ProfileFixtures.start })
            var out: [Float] = []
            for start in stride(from: 0, to: samples.count, by: piece) {
                out += await session.appendAndDrain(Array(samples[start..<min(samples.count, start + piece)]))
            }
            let finish = await session.finish()
            out += finish.tailSamples

            // Build independent reference from the exact same segmenter/embedder contract.
            var refChunks: [(range: Range<Int>, kind: ReferenceOverlapAdd.ChunkKind)] = []
            var nextStart = 0
            while nextStart + Self.chunk <= samples.count {
                let range = nextStart..<(nextStart + Self.chunk)
                let slice = Array(samples[range])
                let seg = try segmenter.segment(slice)
                let kind: ReferenceOverlapAdd.ChunkKind
                if seg.speechSeconds < StreamingVoiceIsolator.minimumSpeechSeconds {
                    kind = .silent
                } else if seg.speakers.isEmpty {
                    kind = .raw
                } else {
                    let z = profile.score(embedding: try embedder.embed(slice), micID: "builtin",
                                          at: ProfileFixtures.start).z
                    kind = z >= profile.rejectFloor(shortUtterance: false) ? .raw : .rejected
                }
                refChunks.append((range, kind))
                nextStart += Self.hop
            }
            if samples.count > (refChunks.last?.range.upperBound ?? 0) {
                let range = nextStart..<samples.count
                let slice = Array(samples[range])
                let seg = try segmenter.segment(slice)
                let kind: ReferenceOverlapAdd.ChunkKind
                if seg.speechSeconds < StreamingVoiceIsolator.minimumSpeechSeconds {
                    kind = .silent
                } else if seg.speakers.isEmpty {
                    kind = .raw
                } else if refChunks.isEmpty && Double(slice.count) / AudioFormat.sampleRate < 0.85 {
                    kind = .raw
                } else {
                    let z = profile.score(embedding: try embedder.embed(slice), micID: "builtin",
                                          at: ProfileFixtures.start).z
                    let short = Double(slice.count) / AudioFormat.sampleRate < 1.25
                    kind = z >= profile.rejectFloor(shortUtterance: short) ? .raw : .rejected
                }
                refChunks.append((range, kind))
            }
            let oracle = ReferenceOverlapAdd.combine(raw: samples, chunks: refChunks)
            let expectedKept = oracle.keptAny && (VoiceMath.activeRMS(oracle.audio) >= StreamingVoiceIsolator.silentRMS)
            if !expectedKept {
                // Note: if a chunk drained earlier before tail suppression, `drained > 0` keeps it; handle only
                // suppression when oracle itself is empty.
                if !oracle.keptAny {
                    #expect(out.isEmpty, "seed \(seed)")
                    #expect(Self.suppressedSpeech(finish.decision) != nil, "seed \(seed)")
                }
            } else {
                #expect(out.count == oracle.audio.count, "seed \(seed)")
                for idx in out.indices {
                    #expect(abs(out[idx] - oracle.audio[idx]) < 1e-6, "seed \(seed) sample \(idx)")
                }
            }
        }
    }

    // MARK: Adversarial asynchronous completion

    @Test func longBlockedSeparationDoesNotRetainGatedChunkBuffers() async throws {
        // Hold separation #0 open while feeding 20+ alternating user/bystander turns (~25 full gated chunks).
        // End the lead chunk with solo user speech so chunk 1 has no overlap and only separation #0 is pending.
        let lead = audio(.userOverTV, samples: Self.hop) + audio(.user, samples: Self.chunk - Self.hop)
        let alternating = (0..<12).flatMap { _ in audio(.user, seconds: 1.0) + audio(.bystander, seconds: 1.0) }
        let samples = lead + alternating

        let separator = ControllableSeparator()
        let session = StreamingVoiceIsolator(micID: "builtin", separateOverlaps: true, profile: ProfileFixtures.enrolled(),
                                             segmenter: SourceSegmenter(), embedder: SourceEmbedder(),
                                             separator: separator, clock: { ProfileFixtures.start })
        var started = separator.started.makeAsyncIterator()

        _ = await session.appendAndDrain(lead)
        #expect(await started.next() == 0)

        for start in stride(from: 0, to: alternating.count, by: 4_000) {
            let drained = await session.appendAndDrain(Array(alternating[start..<min(alternating.count, start + 4_000)]))
            #expect(drained.isEmpty, "drain must stay paused behind blocked separation 0")
        }

        let stalledMetrics = await session.workingStorageMetrics
        #expect(stalledMetrics.pendingSeparationCount == 1)
        #expect(stalledMetrics.retainedModifiedSampleCount == 0,
                "turn-gated chunks behind a stalled separation must not retain full sample buffers")

        separator.releaseAll()
        let finish = await session.finish()
        #expect(Self.isFiltered(finish.decision))
        #expect(finish.tailSamples.count == samples.count)
        #expect(abs(Self.level(finish.tailSamples[4_000]) - 0.1) < 1e-5)
        let postMetrics = await session.workingStorageMetrics
        #expect(postMetrics.bufferedChunkCount == 0 && postMetrics.retainedModifiedSampleCount == 0)
    }

    @Test func delayedSeparationsPreserveChunkOrderPendingCapAndSampleExactOutput() async throws {
        // 6 full overlapping chunks + 1 user chunk:
        // While separation 0 is held open, chunks 0, 1, 2 fill the pending cap (3), chunks 3 and 4 fall back to
        // turn gating (keeping user over TV), then once separation 0 finishes, chunk 5 can separate.
        let samples = audio(.userOverTV, samples: Self.chunk + 5 * Self.hop) + audio(.user, samples: Self.hop)
        let separator = ControllableSeparator()
        let session = StreamingVoiceIsolator(micID: "builtin", separateOverlaps: true, profile: ProfileFixtures.enrolled(),
                                             segmenter: SourceSegmenter(), embedder: SourceEmbedder(),
                                             separator: separator, clock: { ProfileFixtures.start })
        var started = separator.started.makeAsyncIterator()

        // Feed chunks 0..4 (5 chunks) while separation 0 is blocked.
        let firstBatchEnd = Self.chunk + 4 * Self.hop
        let drainedWhileBlocked = await session.appendAndDrain(Array(samples[0..<firstBatchEnd]))
        #expect(drainedWhileBlocked.isEmpty)
        #expect(await started.next() == 0)
        #expect(await session.workingStorageMetrics.pendingSeparationCount == 3)

        // Release separation 0 ONLY; wait until separation 1 starts (proving serialization AND settlement of chunk 0).
        separator.release(call: 0)
        #expect(await started.next() == 1)
        // Chunk 1 is still pending, so drain still waits for chunk 1 (settledLimit == 1 < 2).
        #expect(await session.appendAndDrain([]).isEmpty)

        // Chunk 0 settled so pendingSeparationCount dropped to 2; feeding chunk 5 spawns separation #3.
        let chunk5End = Self.chunk + 5 * Self.hop
        let drainedAfterChunk5 = await session.appendAndDrain(Array(samples[firstBatchEnd..<chunk5End]))
        #expect(drainedAfterChunk5.isEmpty)
        #expect(await session.workingStorageMetrics.pendingSeparationCount == 3)

        // Release separation 1 -> chunks 0 and 1 are both settled (settledLimit == 2), so chunk 0 can drain.
        separator.release(call: 1)
        #expect(await started.next() == 2)
        var output = await session.appendAndDrain([])
        #expect(output.count == Self.hop)
        // Chunk 0 was separated -> user stem (level 0.1) instead of raw overlap (level 0.3).
        #expect(abs(Self.level(output[4_000]) - 0.1) < 1e-5)

        // Release remaining separations and feed the final user chunk.
        separator.releaseAll()
        output += await session.appendAndDrain(Array(samples[chunk5End..<samples.count]))
        let finish = await session.finish()
        output += finish.tailSamples

        // Chunks 0, 1, 2 separated; chunks 3, 4 fell back to turn gating; chunk 5 separated after chunk 0 freed a slot;
        // chunk 6 starts with 8,194 samples (0.51 s) of overlap from chunk 5 and separates after releaseAll().
        #expect(separator.calls == 5)
        #expect(separator.maxActive == 1)
        #expect(separator.callOrder == [0, 1, 2, 3, 4])
        #expect(Self.isFiltered(finish.decision))
        #expect(output.count == samples.count)
        // Chunk 3 (turn-gated fallback when cap was full) kept the raw overlap (level 0.3); chunk 5 was separated (0.1).
        #expect(abs(Self.level(output[3 * Self.hop + 12_000]) - 0.3) < 1e-5)
        #expect(abs(Self.level(output[5 * Self.hop + 12_000]) - 0.1) < 1e-5)
        #expect(await session.workingStorageMetrics.bufferedChunkCount == 0)

        guard case .deferred(let makeReport) = finish.report else {
            Issue.record("Expected deferred report")
            return
        }
        #expect(await makeReport().rawSamples == samples)
    }

    @Test func delayedSeparationsMatchSynchronousRunSampleForSample() async {
        // Exactly 3 separation-eligible chunks (chunk 1, chunk 2, chunk 3) so neither the synchronous nor the delayed
        // run can hit `maximumPendingSeparations` (3), making separation decisions deterministic across scheduling.
        let samples = audio(.user, samples: Self.chunk)
            + audio(.userOverTV, samples: 2 * Self.hop)
            + audio(.bystander, samples: Self.hop)
            + audio(.user, samples: Self.chunk)

        let syncHarness = Harness()
        let syncOutcome = await syncHarness.run(samples, separateOverlaps: true, piece: 6_000)

        let separator = ControllableSeparator()
        let session = StreamingVoiceIsolator(micID: "builtin", separateOverlaps: true, profile: ProfileFixtures.enrolled(),
                                             segmenter: SourceSegmenter(), embedder: SourceEmbedder(),
                                             separator: separator, clock: { ProfileFixtures.start })
        var started = separator.started.makeAsyncIterator()
        var output: [Float] = []
        // Pre-authorize call 1 before call 0 is released, while holding call 0 blocked through the entire capture;
        // serialization must keep call 1 queued behind call 0, and drain must pause at chunk 1's frontier until release.
        separator.release(call: 1)
        for start in stride(from: 0, to: samples.count, by: 6_000) {
            output += await session.appendAndDrain(Array(samples[start..<min(samples.count, start + 6_000)]))
        }
        // Only chunk 0 (before the first overlapping chunk) can drain while separation 0 is held open.
        #expect(await started.next() == 0)
        #expect(output.isEmpty)
        #expect(separator.calls == 1)

        let finishing = Task { await session.finish() }
        separator.release(call: 0)
        #expect(await started.next() == 1)
        separator.releaseAll()
        let finish = await finishing.value
        output += finish.tailSamples

        #expect(separator.calls == syncHarness.separator.calls)
        #expect(separator.calls == 3)
        #expect(separator.maxActive == 1)
        #expect(finish.decision == syncOutcome.decision)
        // Chunk 0 (user) may drain via raw pass-through (`x`) in the sync run or OLA (`(x * w) / w`) when delayed
        // behind chunk 1's separation, which can differ by 1 ULP (~1e-8); verify every sample agrees within 1e-6.
        #expect(output.count == syncOutcome.audio.count)
        #expect(close(output, syncOutcome.audio, tolerance: 1e-6))
    }

    @Test func cancelRacingWithFinishWhileSeparationsArePendingDiscardsEverything() async {
        // Feed a partial overlapping chunk (< chunkSamples, >= minimumOverlapTailSamples) so NO separation starts
        // during appendAndDrain; the separation is spawned ONLY inside `finish()`, so receiving `started.next()`
        // deterministically proves `finish()` has entered and is awaiting that separation when `cancel()` fires.
        let samples = audio(.userOverTV, samples: 15_000)
        let separator = ControllableSeparator()
        let session = StreamingVoiceIsolator(micID: "builtin", separateOverlaps: true, profile: ProfileFixtures.enrolled(),
                                             segmenter: SourceSegmenter(), embedder: SourceEmbedder(),
                                             separator: separator, clock: { ProfileFixtures.start })
        var started = separator.started.makeAsyncIterator()
        #expect(await session.appendAndDrain(samples).isEmpty)
        #expect(separator.calls == 0)

        let finishTask = Task { await session.finish() }
        #expect(await started.next() == 0)
        await session.cancel()

        let finish = await finishTask.value
        #expect(finish.decision == .passRaw)
        #expect(finish.tailSamples.isEmpty)
        #expect(finish.report == nil)
        #expect(separator.cancelledCalls == [0])
        #expect(await session.appendAndDrain(audio(.user, samples: Self.chunk)).isEmpty)
        let metrics = await session.workingStorageMetrics
        #expect(metrics.bufferedChunkCount == 0 && metrics.pendingSeparationCount == 0 && metrics.overlapWindowCapacity == 0)
    }

    @Test func failOpenMidStreamAfterWindowRetirementPreservesAudioAndReport() async throws {
        // 5 chunks: chunks 0..1 pass cleanly and retire; chunk 2 fails segmentation (must fail open -> .raw);
        // chunk 3 has overlap whose separation fails (must fall back to turn gating -> .raw); chunk 4 passes.
        let samples = audio(.user, samples: 3 * Self.hop)
            + audio(.userOverTV, samples: Self.hop)
            + audio(.user, samples: Self.chunk)
        let segmenter = ScriptedSegmenter(delegate: SourceSegmenter(), failOnCalls: [2])
        let separator = ControllableSeparator(failOnCalls: [0])
        separator.releaseAll()

        let session = StreamingVoiceIsolator(micID: "builtin", separateOverlaps: true, profile: ProfileFixtures.enrolled(),
                                             segmenter: segmenter, embedder: SourceEmbedder(),
                                             separator: separator, clock: { ProfileFixtures.start })
        var output: [Float] = []
        for start in stride(from: 0, to: samples.count, by: 8_000) {
            output += await session.appendAndDrain(Array(samples[start..<min(samples.count, start + 8_000)]))
        }
        let finish = await session.finish()
        output += finish.tailSamples

        #expect(finish.decision == .passRaw)
        #expect(output == samples)
        #expect(separator.calls == 1)
        guard case .deferred(let makeReport) = finish.report else {
            Issue.record("Expected deferred report")
            return
        }
        #expect(await makeReport().rawSamples == samples)
    }
}
