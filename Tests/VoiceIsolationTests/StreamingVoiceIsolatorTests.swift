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

    /// A separator that tracks concurrency and lets tests hold and release individual calls by zero-based index.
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

        func release(call index: Int) { state.withLock { _ = $0.released.insert(index) } }
        func releaseAll() { state.withLock { $0.releaseAll = true } }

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

            while !state.withLock({ $0.releaseAll || $0.released.contains(callIndex) }) {
                do {
                    try await Task.sleep(for: .milliseconds(2))
                } catch {
                    state.withLock { _ = $0.cancelledCalls.insert(callIndex) }
                    throw error
                }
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
        func segment(_ samples: [Float]) throws -> SegmentationResult {
            let count = samples.count
            guard count > 0 else { return .empty }
            // Check whether there are any non-zero samples.
            var firstNonZero: Int?
            var lastNonZero: Int?
            for (idx, sample) in samples.enumerated() where sample != 0 {
                if firstNonZero == nil { firstNonZero = idx }
                lastNonZero = idx
            }
            guard let start = firstNonZero, let end = lastNonZero else {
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
                #expect(metrics.overlapWindowSampleCount <= Self.chunk, "step \(step): \(metrics)")
                #expect(metrics.overlapWindowCapacity <= Self.chunk, "step \(step): \(metrics)")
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

    @Test func longFilteredStreamRetiresModifiedOutcomesAndMatchesBatchOutput() async {
        // 15 alternating user/bystander turns (~30 s, ~19 full chunks), producing many `.modified` chunks.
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
            #expect(metrics.overlapWindowSampleCount <= Self.chunk, "start \(start): \(metrics)")
            #expect(metrics.overlapWindowCapacity <= Self.chunk, "start \(start): \(metrics)")
        }
        let finish = await session.finish()
        streamed += finish.tailSamples
        #expect(finish.decision == reference.decision)
        #expect(streamed == reference.audio)
        let postMetrics = await session.workingStorageMetrics
        #expect(postMetrics.bufferedChunkCount == 0 && postMetrics.overlapWindowCapacity == 0)
    }

    @Test func longRejectedPrefixRemainsBoundedAndFadesCleanlyIntoUserSpeech() async throws {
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
            #expect(metrics.overlapWindowCapacity <= Self.chunk, "start \(start): \(metrics)")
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

        // Compare against a fresh single-shot run to confirm exact sample-level output and Hann fade-in.
        let singleShot = StreamingVoiceIsolator(micID: "builtin", separateOverlaps: false, profile: profile,
                                                segmenter: SingleSpeakerSegmenter(), embedder: SourceEmbedder(),
                                                separator: nil, clock: { ProfileFixtures.start })
        var expected = await singleShot.appendAndDrain(fullSamples)
        let expectedFinish = await singleShot.finish()
        expected += expectedFinish.tailSamples
        #expect(output == expected)

        // All samples well before the user's first kept chunk are exact zeros.
        let firstKeptChunkStart = 24 * Self.hop
        #expect(output[0] == 0 && output[rejectedLength / 2] == 0 && output[firstKeptChunkStart - 1] == 0)
        // User samples after the overlap region pass through cleanly.
        for idx in stride(from: rejectedLength + Self.chunk, to: fullSamples.count, by: 997) {
            #expect(abs(output[idx] - fullSamples[idx]) < 1e-6, "sample \(idx)")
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
            #expect(metrics.overlapWindowCapacity <= Self.chunk, "start \(start): \(metrics)")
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

    @Test func longSilentPrefixFollowedByUserPassesRawAndStaysBounded() async throws {
        let samples = audio(nil, samples: 12 * Self.hop) + audio(.user, seconds: 3.0)
        let profile = ProfileFixtures.enrolled()
        let session = StreamingVoiceIsolator(micID: "builtin", separateOverlaps: false, profile: profile,
                                             segmenter: SingleSpeakerSegmenter(), embedder: SourceEmbedder(),
                                             separator: nil, clock: { ProfileFixtures.start })
        var output: [Float] = []
        for start in stride(from: 0, to: samples.count, by: 4_000) {
            output += await session.appendAndDrain(Array(samples[start..<min(samples.count, start + 4_000)]))
            let metrics = await session.workingStorageMetrics
            #expect(metrics.bufferedChunkCount <= 1)
            #expect(metrics.overlapWindowSampleCount <= Self.chunk)
        }
        let finish = await session.finish()
        output += finish.tailSamples
        #expect(finish.decision == .passRaw)
        #expect(output == samples)
        guard case .deferred(let makeReport) = finish.report else {
            Issue.record("Expected deferred report")
            return
        }
        let report = await makeReport()
        #expect(report.rawSamples == samples && report.isPureForAdaptation && report.isPureForRecovery)
    }

    @Test func longSilentPrefixFollowedByUserThenBystanderZerosSilentPrefix() async {
        let samples = audio(nil, samples: 10 * Self.hop) + audio(.user, seconds: 2.0) + audio(.bystander, seconds: 2.0)
        let profile = ProfileFixtures.enrolled()

        func run(piece: Int) async -> (VoiceIsolationDecision, [Float]) {
            let session = StreamingVoiceIsolator(micID: "builtin", separateOverlaps: false, profile: profile,
                                                 segmenter: SourceSegmenter(), embedder: SourceEmbedder(),
                                                 separator: nil, clock: { ProfileFixtures.start })
            var out: [Float] = []
            for start in stride(from: 0, to: samples.count, by: piece) {
                out += await session.appendAndDrain(Array(samples[start..<min(samples.count, start + piece)]))
            }
            let finish = await session.finish()
            out += finish.tailSamples
            return (finish.decision, out)
        }

        let (batchDecision, batchAudio) = await run(piece: samples.count)
        let (streamDecision, streamAudio) = await run(piece: 4_000)
        #expect(Self.isFiltered(batchDecision) && streamDecision == batchDecision)
        #expect(streamAudio == batchAudio)
        #expect(streamAudio[0] == 0 && streamAudio[5 * Self.hop] == 0)
    }

    // MARK: Adversarial asynchronous completion

    @Test func delayedSeparationsPreserveChunkOrderPendingCapAndSampleExactOutput() async throws {
        // 6 full overlapping chunks + 1 user chunk:
        // While separation 0 is held open, chunks 0, 1, 2 fill the pending cap (3), chunks 3 and 4 fall back to
        // turn gating (keeping user over TV), then once separation 0 finishes, chunk 5 can separate!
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
        let firstStarted = await started.next()
        #expect(firstStarted == 0)
        let blockedMetrics = await session.workingStorageMetrics
        #expect(blockedMetrics.pendingSeparationCount == 3)
        #expect(blockedMetrics.bufferedChunkCount == 5)

        // Release separation 0 ONLY; wait until separation 1 starts (proving serialization AND settlement of chunk 0).
        separator.release(call: 0)
        let secondStarted = await started.next()
        #expect(secondStarted == 1)
        // Even though chunk 0 settled, chunk 1 is still pending, so drain still waits for chunk 1 (settledLimit == 1 < 2).
        #expect(await session.appendAndDrain([]).isEmpty)

        // Now chunk 0 is settled so pendingSeparationCount dropped to 2! Feeding chunk 5 MUST spawn separation #3.
        let chunk5End = Self.chunk + 5 * Self.hop
        let drainedAfterChunk5 = await session.appendAndDrain(Array(samples[firstBatchEnd..<chunk5End]))
        #expect(drainedAfterChunk5.isEmpty)
        #expect(await session.workingStorageMetrics.pendingSeparationCount == 3)

        // Release separation 1 -> chunk 0 and chunk 1 are now both settled (settledLimit == 2), so chunk 0 can drain!
        separator.release(call: 1)
        let thirdStarted = await started.next()
        #expect(thirdStarted == 2)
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
        // Mix of user, overlap, bystander, overlap, user: delayed separation must match synchronous separation bit-for-bit.
        let samples = audio(.user, samples: Self.hop)
            + audio(.userOverTV, samples: Self.hop)
            + audio(.bystander, samples: Self.hop)
            + audio(.userOverTV, samples: Self.hop)
            + audio(.user, samples: Self.chunk)

        let syncOutcome = await Harness().run(samples, separateOverlaps: true, piece: 6_000)

        let separator = ControllableSeparator()
        let session = StreamingVoiceIsolator(micID: "builtin", separateOverlaps: true, profile: ProfileFixtures.enrolled(),
                                             segmenter: SourceSegmenter(), embedder: SourceEmbedder(),
                                             separator: separator, clock: { ProfileFixtures.start })
        var output: [Float] = []
        // Release all separations out-of-order (call 1 before call 0) while feeding pieces; serialization still orders them.
        var fed = 0
        for start in stride(from: 0, to: samples.count, by: 6_000) {
            let end = min(samples.count, start + 6_000)
            output += await session.appendAndDrain(Array(samples[start..<end]))
            fed = end
            if fed > 3 * Self.hop { separator.release(call: 1) }
        }
        let finishing = Task { await session.finish() }
        separator.release(call: 0)
        separator.releaseAll()
        let finish = await finishing.value
        output += finish.tailSamples

        #expect(finish.decision == syncOutcome.decision)
        #expect(output == syncOutcome.audio)
        #expect(separator.maxActive == 1)
    }

    @Test func cancelRacingWithFinishWhileSeparationsArePendingDiscardsEverything() async {
        let samples = audio(.userOverTV, samples: Self.chunk + 2 * Self.hop)
        let separator = ControllableSeparator()
        let session = StreamingVoiceIsolator(micID: "builtin", separateOverlaps: true, profile: ProfileFixtures.enrolled(),
                                             segmenter: SourceSegmenter(), embedder: SourceEmbedder(),
                                             separator: separator, clock: { ProfileFixtures.start })
        var started = separator.started.makeAsyncIterator()
        _ = await session.appendAndDrain(samples)
        _ = await started.next()

        // Start finish() while separation 0 is still blocked, then cancel concurrently.
        let finishTask = Task { await session.finish() }
        try? await Task.sleep(for: .milliseconds(10))
        await session.cancel()

        let finish = await finishTask.value
        #expect(finish.decision == .passRaw)
        #expect(finish.tailSamples.isEmpty)
        #expect(finish.report == nil)
        #expect(separator.cancelledCalls.contains(0))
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
