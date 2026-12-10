import DictationCore
import Foundation
import Synchronization
import Testing
@testable import VoiceIsolation

/// The decorator in front of the dictation engine, observed through fakes of the inner engine and of the session.
@Suite(.timeLimit(.minutes(1))) struct VoiceIsolatingSpeechEngineTests {
    final class FakeInnerStream: SpeechStreaming {
        private let state = Mutex<(appended: [[Float]], cancelled: Bool, finished: Bool)>(([], false, false))
        private let failure: SpeechFailure?

        init(failure: SpeechFailure? = nil) { self.failure = failure }

        func append(_ samples: [Float]) {
            state.withLock { if !$0.cancelled && !$0.finished { $0.appended.append(samples) } }
        }

        func finish() async throws -> SpeechResult {
            let (cancelled, count) = state.withLock { state in
                state.finished = true
                return (state.cancelled, state.appended.joined().count)
            }
            if cancelled { throw SpeechFailure.cancelled }
            if let failure { throw failure }
            return SpeechResult(text: "heard \(count)")
        }

        func cancel() { state.withLock { $0.cancelled = true } }

        var appended: [[Float]] { state.withLock { $0.appended } }
        var isCancelled: Bool { state.withLock { $0.cancelled } }
        var isFinished: Bool { state.withLock { $0.finished } }
    }

    final class FakeInner: SpeechTranscribing {
        private let opened = Mutex<[FakeInnerStream]>([])
        private let failure: SpeechFailure?

        /// Every stream's `finish` throws `failure`, when there is one.
        init(failure: SpeechFailure? = nil) { self.failure = failure }

        func prepare() async {}
        func readiness() -> AsyncStream<EngineReadiness> { AsyncStream { $0.finish() } }

        func openStream(_ options: SpeechStreamOptions) -> any SpeechStreaming {
            let stream = FakeInnerStream(failure: failure)
            opened.withLock { $0.append(stream) }
            return stream
        }

        var streams: [FakeInnerStream] { opened.withLock { $0 } }
    }

    /// Passes every chunk straight back, slowly, and ends with `decision`; its report is immediate or deferred.
    /// With `holdFinish`, `finish` announces itself on `finishing` and waits for `releaseFinish`.
    actor FakeSession: VoiceIsolationChunkSession {
        private(set) var heard: [[Float]] = []
        private(set) var cancelled = false
        private let decision: VoiceIsolationDecision
        private let deferReport: Bool
        private let holdFinish: Bool
        private var released = false
        /// How many times a deferred report was made.
        nonisolated let reportsMade = Mutex(0)
        nonisolated let finishing: AsyncStream<Void>
        private let finishingContinuation: AsyncStream<Void>.Continuation

        init(decision: VoiceIsolationDecision = .passRaw, deferReport: Bool = false, holdFinish: Bool = false) {
            self.decision = decision
            self.deferReport = deferReport
            self.holdFinish = holdFinish
            (finishing, finishingContinuation) = AsyncStream.makeStream()
        }

        func releaseFinish() { released = true }

        func appendAndDrain(_ samples: [Float]) async -> [Float] {
            heard.append(samples)
            try? await Task.sleep(for: .milliseconds(samples.count % 3))
            return samples
        }

        func finish() async -> VoiceIsolationFinish {
            finishingContinuation.yield()
            while holdFinish && !released { try? await Task.sleep(for: .milliseconds(2)) }
            let report = VoiceIsolationReport(rawSamples: heard.flatMap { $0 }, micID: "builtin", decision: decision)
            if deferReport {
                return VoiceIsolationFinish(decision: decision, tailSamples: [9], report: .deferred { [self] in
                    reportsMade.withLock { $0 += 1 }
                    return report
                })
            }
            return VoiceIsolationFinish(decision: decision, tailSamples: [9], report: .immediate(report))
        }

        func cancel() async { cancelled = true }
    }

    final class Calls: Sendable {
        let list = Mutex<[String]>([])
    }

    final class Harness: Sendable {
        let inner: FakeInner
        let session: FakeSession?
        let engine: VoiceIsolatingSpeechEngine
        private let calls = Calls()
        let reports: AsyncStream<VoiceIsolationReport>
        private let reported: AsyncStream<VoiceIsolationReport>.Continuation

        /// `listens`: false gives the engine no report listener.
        init(enabled: Bool = true, session: FakeSession? = FakeSession(), inner: FakeInner = FakeInner(),
             dictationID: DictationID? = nil, listens: Bool = true) {
            self.session = session
            self.inner = inner
            (reports, reported) = AsyncStream.makeStream()
            let calls = calls, reported = reported
            let listener: (@Sendable (VoiceIsolationReport) -> Void)? = listens
                ? { @Sendable report in _ = reported.yield(report) } : nil
            engine = VoiceIsolatingSpeechEngine(
                inner: inner,
                activation: {
                    VoiceIsolationActivation(isEnabled: enabled, separateOverlaps: false, micID: "builtin",
                                             dictationID: dictationID)
                },
                sessionFactory: { micID, separate in
                    calls.list.withLock { $0.append("\(micID) \(separate)") }
                    return session
                },
                onReport: listener)
        }

        var factoryCalls: [String] { calls.list.withLock { $0 } }

        /// Every report so far, once no more can come.
        func allReports() async -> [VoiceIsolationReport] {
            reported.finish()
            return await reports.reduce(into: []) { $0.append($1) }
        }
    }

    @Test func whenOffOrUnavailableTheInnerStreamIsReturnedItself() {
        let off = Harness(enabled: false)
        let stream = off.engine.openStream(SpeechStreamOptions())
        #expect(stream as AnyObject === off.inner.streams.first)
        #expect(off.factoryCalls.isEmpty)

        let unavailable = Harness(session: nil)
        let passthrough = unavailable.engine.openStream(SpeechStreamOptions())
        #expect(passthrough as AnyObject === unavailable.inner.streams.first)
        #expect(unavailable.factoryCalls == ["builtin false"])
    }

    @Test func audioReachesTheSessionAndTheInnerEngineInOrder() async throws {
        let harness = Harness()
        let stream = harness.engine.openStream(SpeechStreamOptions())
        let chunks = (0..<40).map { [Float](repeating: Float($0), count: 1 + $0) }
        for chunk in chunks { stream.append(chunk) }
        let result = try await stream.finish()
        let inner = try #require(harness.inner.streams.first)
        #expect(await harness.session?.heard == chunks)
        #expect(inner.appended == chunks + [[9]])
        #expect(result.text == "heard \(chunks.joined().count + 1)")
        let reports = await harness.allReports()
        #expect(reports.map(\.decision) == [.passRaw])
    }

    @Test func aSuppressedDictationIsEmptyAndNeverTranscribed() async throws {
        let harness = Harness(session: FakeSession(decision: .suppressed(rawSpeechSeconds: 2)))
        let stream = harness.engine.openStream(SpeechStreamOptions())
        stream.append([0.5, 0.5])
        #expect(try await stream.finish().text == "")
        let inner = try #require(harness.inner.streams.first)
        #expect(inner.isCancelled && !inner.isFinished)
        #expect(await harness.allReports().map(\.decision) == [.suppressed(rawSpeechSeconds: 2)])
    }

    @Test func aDeferredReportArrivesAfterTheText() async throws {
        let harness = Harness(session: FakeSession(decision: .filtered, deferReport: true))
        let stream = harness.engine.openStream(SpeechStreamOptions())
        stream.append([1, 2, 3])
        #expect(try await stream.finish().text == "heard 4")
        var reports = harness.reports.makeAsyncIterator()
        #expect(await reports.next()?.decision == .filtered)
    }

    /// A caller that wants no reports, as a meeting, gets the text alone: a deferred report is never made, so the
    /// turn's audio is not kept and worked on after it.
    @Test func withoutAListenerNoReportIsMade() async throws {
        for listens in [true, false] {
            let session = FakeSession(decision: .filtered, deferReport: true)
            let harness = Harness(session: session, listens: listens)
            let stream = harness.engine.openStream(SpeechStreamOptions())
            stream.append([1, 2, 3])
            #expect(try await stream.finish().text == "heard 4")
            try await Task.sleep(for: .milliseconds(100))
            #expect(session.reportsMade.withLock { $0 } == (listens ? 1 : 0), "listens: \(listens)")
        }
    }

    @Test func cancellingStopsEverythingAndReportsNothing() async throws {
        let harness = Harness()
        let stream = harness.engine.openStream(SpeechStreamOptions())
        stream.append([1, 2])
        stream.cancel()
        stream.append([3])
        await #expect(throws: SpeechFailure.cancelled) { try await stream.finish() }
        let inner = try #require(harness.inner.streams.first)
        #expect(inner.isCancelled && !inner.isFinished)
        let session = try #require(harness.session)
        while await !session.cancelled { await Task.yield() }
        #expect(await harness.allReports().isEmpty)
    }

    @Test func everyReportCarriesTheActivationsDictation() async throws {
        for deferReport in [false, true] {
            let harness = Harness(session: FakeSession(decision: .filtered, deferReport: deferReport),
                                  dictationID: DictationID(7))
            let stream = harness.engine.openStream(SpeechStreamOptions())
            stream.append([1, 2])
            _ = try await stream.finish()
            var reports = harness.reports.makeAsyncIterator()
            let report = try #require(await reports.next())
            #expect(report.dictationID == DictationID(7), "deferred: \(deferReport)")
        }
        // Without one in the activation, the report carries none.
        let plain = Harness()
        let stream = plain.engine.openStream(SpeechStreamOptions())
        _ = try await stream.finish()
        #expect(await plain.allReports().map(\.dictationID) == [nil])
    }

    @Test func aFailedTranscriptionReportsNothing() async throws {
        for deferReport in [false, true] {
            for failure in [SpeechFailure.failed, .engineUnavailable(.modelMissing)] {
                let harness = Harness(session: FakeSession(deferReport: deferReport),
                                      inner: FakeInner(failure: failure))
                let stream = harness.engine.openStream(SpeechStreamOptions())
                stream.append([1, 2])
                await #expect(throws: failure) { try await stream.finish() }
                // A deferred report would have been started by now, as in `aDeferredReportArrivesAfterTheText`.
                try await Task.sleep(for: .milliseconds(50))
                #expect(await harness.allReports().isEmpty)
            }
        }
    }

    @Test func cancellingWhileTheSessionFinishesReportsNothing() async throws {
        for deferReport in [false, true] {
            let session = FakeSession(deferReport: deferReport, holdFinish: true)
            let harness = Harness(session: session)
            let stream = harness.engine.openStream(SpeechStreamOptions())
            stream.append([1, 2])
            let finishing = Task { try await stream.finish() }
            var started = session.finishing.makeAsyncIterator()
            _ = await started.next()
            stream.cancel()
            await session.releaseFinish()
            await #expect(throws: SpeechFailure.cancelled) { try await finishing.value }
            try await Task.sleep(for: .milliseconds(50))
            #expect(await harness.allReports().isEmpty)
        }
    }
}
