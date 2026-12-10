import DictationCore
import Foundation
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
        let profile = ProfileFixtures.enrolled()

        init(separator: SourceSeparator = SourceSeparator()) { self.separator = separator }

        func session(separateOverlaps: Bool = true, micID: String = "builtin") -> StreamingVoiceIsolator {
            StreamingVoiceIsolator(micID: micID, separateOverlaps: separateOverlaps, profile: profile,
                                   segmenter: segmenter, embedder: SourceEmbedder(), separator: separator,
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
            var report = finish.immediateReport
            if report == nil, let deferred = finish.deferredReport { report = await deferred() }
            return Outcome(decision: finish.decision, audio: audio, drainedDuringCapture: drained, report: report,
                           reportWasDeferred: finish.immediateReport == nil && finish.deferredReport != nil)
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
        #expect(finish.immediateReport == nil)
        let report = try #require(await finish.deferredReport?())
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
        #expect(finish.immediateReport == nil && finish.deferredReport == nil)
    }
}
