import DictationCore
import Foundation
import Persistence
import SorelloUI
import SpeechEngine
import Synchronization
import Testing
import VoiceIsolation
@testable import SorelloApp

// Labs' "Only my voice" through the whole graph (ARCHITECTURE.md, section 9, invariants 1 and 3): the models download
// only when asked, enrollment records once and keeps no audio, a suppressed dictation is offered back for 90 s from
// memory, the profile learns only from what was pasted, and only the session's dictations are isolated.

/// A runtime whose models are as the test says, and which counts what it was asked.
final class FakeVoiceRuntime: VoiceIsolationRuntimeProviding {
    struct Counts: Equatable {
        var reloads = 0, prepares = 0, warms = 0, evictions = 0
    }

    private let state: Mutex<(status: VoiceIsolationBundleStatus, afterReload: VoiceIsolationBundleStatus?, counts: Counts)>
    let modelsDirectory: URL

    init(_ status: VoiceIsolationBundleStatus, afterReload: VoiceIsolationBundleStatus? = nil, directory: URL) {
        state = Mutex((status, afterReload, Counts()))
        modelsDirectory = directory.appendingPathComponent("VoiceIsolationModels", isDirectory: true)
    }

    var status: VoiceIsolationBundleStatus { state.withLock { $0.status } }
    var counts: Counts { state.withLock { $0.counts } }

    func reload() {
        state.withLock { state in
            state.counts.reloads += 1
            if let next = state.afterReload { state.status = next }
        }
    }

    func prepareModels() async -> (segmenter: (any VoiceSegmenting)?, embedder: (any SpeakerEmbedding)?) {
        let ready = state.withLock { state in
            state.counts.prepares += 1
            if case .ready = state.status { return true }
            return false
        }
        return ready ? (FakeSegmenter(), FakeEmbedder()) : (nil, nil)
    }

    func warmOverlapSeparatorInBackground() { state.withLock { $0.counts.warms += 1 } }
    func evictOverlapSeparatorNow() async { state.withLock { $0.counts.evictions += 1 } }
    func makeSession(micID: String, separateOverlaps: Bool, profile: VoiceProfile) -> (any VoiceIsolationChunkSession)? {
        nil
    }
}

/// Hears one speaker throughout whatever it is given.
struct FakeSegmenter: VoiceSegmenting {
    func segment(_ samples: [Float]) throws -> SegmentationResult {
        let all = SpeechSpan(start: 0, end: samples.count), seconds = all.durationSeconds
        return SegmentationResult(
            sampleCount: samples.count, frameCount: samples.count / 270,
            speakers: [SpeakerTrack(id: 0, allSpans: [all], soloSpans: [all], allSeconds: seconds, soloSeconds: seconds)],
            overlapSpans: [], overlapSeconds: 0, speechSeconds: seconds)
    }
}

struct FakeEmbedder: SpeakerEmbedding {
    static let voice: [Float] = [1, 0, 0, 0]
    let embeddingDimension = 4
    func embed(_ samples: [Float]) throws -> [Float] { Self.voice }
}

/// Stands in for the isolating engine: records what the session opened through it, and sends the report the test
/// queued when a dictation's stream finishes, as the real one does.
final class IsolationProbe: Sendable {
    private struct State {
        var opened = 0
        var activation: (@Sendable () -> VoiceIsolationActivation)?
        var report: (@Sendable (VoiceIsolationReport) -> Void)?
        var next: VoiceIsolationReport?
    }

    private let state = Mutex(State())
    var opened: Int { state.withLock { $0.opened } }
    var activation: VoiceIsolationActivation? { state.withLock { $0.activation }?() }

    /// What the next dictation reports when it finishes.
    func queue(_ report: VoiceIsolationReport) { state.withLock { $0.next = report } }
    /// Reports now, as a dictation finishing would.
    func send(_ report: VoiceIsolationReport) { state.withLock { $0.report }?(report) }

    func wrap(_ inner: any SpeechTranscribing, _ activation: @escaping @Sendable () -> VoiceIsolationActivation,
              _ report: @escaping @Sendable (VoiceIsolationReport) -> Void) -> any SpeechTranscribing {
        state.withLock {
            $0.activation = activation
            $0.report = report
        }
        return Wrapped(inner: inner, probe: self)
    }

    private final class Wrapped: SpeechTranscribing {
        let inner: any SpeechTranscribing, probe: IsolationProbe
        init(inner: any SpeechTranscribing, probe: IsolationProbe) {
            self.inner = inner
            self.probe = probe
        }

        func prepare() async { await inner.prepare() }
        func readiness() -> AsyncStream<EngineReadiness> { inner.readiness() }
        func openStream(_ options: SpeechStreamOptions) -> any SpeechStreaming {
            probe.state.withLock { $0.opened += 1 }
            return Stream(inner: inner.openStream(options), probe: probe)
        }
    }

    private final class Stream: SpeechStreaming {
        let inner: any SpeechStreaming, probe: IsolationProbe
        init(inner: any SpeechStreaming, probe: IsolationProbe) {
            self.inner = inner
            self.probe = probe
        }

        func append(_ samples: [Float]) { inner.append(samples) }
        func cancel() { inner.cancel() }
        func finish() async throws -> SpeechResult {
            let result = try await inner.finish()
            if let next = probe.state.withLock({ state in defer { state.next = nil }; return state.next }) {
                probe.send(next)
            }
            return result
        }
    }
}

/// The app with "Only my voice" over fakes, its runtime and download as given.
@MainActor
private final class VoiceRig {
    let harness: Harness
    let probe = IsolationProbe()
    let runtime: FakeVoiceRuntime
    let store: VoiceProfileStore
    let corrupt: AsyncStream<VoiceRuntimeEvent>.Continuation
    var voice: VoiceIsolationCoordinator { harness.app.voiceIsolation! }

    init(_ directory: URL, _ defaults: UserDefaults, status: VoiceIsolationBundleStatus = .ready(overlapAvailable: true),
         afterReload: VoiceIsolationBundleStatus? = nil, download: FakeDownload? = nil,
         microphone: any MicrophoneAuthorizing = GrantedMicrophone(), enrolled: Bool = false, on: Bool = true) throws {
        runtime = FakeVoiceRuntime(status, afterReload: afterReload, directory: directory)
        store = VoiceProfileStore(fileURL: AppPaths(root: directory).voiceProfileFile)
        if enrolled {
            try store.save(VoiceProfileData(anchor: FakeEmbedder.voice, microphones: [
                "built-in": .init(embeddings: [FakeEmbedder.voice], prototype: FakeEmbedder.voice)]))
        }
        let (events, corrupt) = AsyncStream<VoiceRuntimeEvent>.makeStream()
        self.corrupt = corrupt
        let probe = self.probe
        harness = Harness(directory: directory, defaults: defaults, microphone: microphone, voiceIsolation:
            VoiceIsolationDependencies(profile: VoiceProfile(), store: store, runtime: runtime, download: download,
                                       events: events, wrapSpeech: { probe.wrap($0, $1, $2) }))
        harness.app.settings.onlyMyVoice = on
        harness.app.start()
    }

    /// A suppressed dictation with `seconds` of speech, said by the enrolled voice.
    static func suppressed(_ seconds: Double = 1.5) -> VoiceIsolationReport {
        VoiceIsolationReport(rawSamples: [Float](repeating: 0.1, count: Int(seconds * AudioFormat.sampleRate)),
                             micID: "built-in", decision: .suppressed(rawSpeechSeconds: seconds),
                             candidateEmbedding: FakeEmbedder.voice, isPureForRecovery: true)
    }

    /// An isolated dictation, pure enough to learn from, heard on a second microphone.
    static let isolated = VoiceIsolationReport(rawSamples: [0.1, 0.2], micID: "usb-mic", decision: .passRaw,
                                               candidateEmbedding: FakeEmbedder.voice, isPureForAdaptation: true)

    func offer(_ report: VoiceIsolationReport = suppressed()) async throws -> UInt64 {
        probe.send(report)
        await eventually { voice.notice != nil }
        return try #require(voice.notice?.id)
    }
}

@MainActor
@Suite struct VoiceIsolationDownloadTests {
    @Test func theModelsDownloadOnlyWhenAskedAndLoadWhenTheyArrive() async throws {
        let directory = try TemporaryDirectory(), suite = try TemporaryDefaults()
        let download = FakeDownload(.absent)
        let rig = try VoiceRig(directory.url, suite.defaults, status: .modelsMissing(directory: directory.url),
                               afterReload: .ready(overlapAvailable: true), download: download)
        try await Task.sleep(for: .milliseconds(50))
        #expect(download.starts == 0, "Turning the experiment on downloads nothing")
        #expect(rig.voice.labsUIState.models == .download(.notStarted(size: 138_084_519)))
        #expect(!rig.voice.labsUIState.modelsReady)

        rig.harness.windows.main.labs.perform(.download)
        #expect(download.starts == 1)
        download.publish(.downloading(received: 1000))
        await eventually { rig.voice.labsUIState.models == .download(.downloading(received: 1000, size: 138_084_519)) }
        rig.harness.windows.main.labs.perform(.cancelDownload)
        #expect(download.cancels == 1)

        download.publish(.installed)
        await eventually { rig.voice.labsUIState.models == .ready(overlapAvailable: true) }
        #expect(rig.runtime.counts.reloads == 1)
        await eventually { rig.runtime.counts.prepares >= 1 && rig.runtime.counts.warms >= 1 }
    }

    @Test func aDamagedBundleOffersTheDownloadAgain() async throws {
        let directory = try TemporaryDirectory(), suite = try TemporaryDefaults()
        let download = FakeDownload(.installed)
        let rig = try VoiceRig(directory.url, suite.defaults, status: .modelsMissing(directory: directory.url),
                               download: download)
        #expect(rig.voice.labsUIState.models == .preparing)
        rig.corrupt.yield(.bundleCorrupt)
        await eventually { download.refreshes == 1 }
        download.publish(.absent)
        await eventually { rig.voice.labsUIState.models == .download(.notStarted(size: 138_084_519)) }
        #expect(download.starts == 0)
    }

    @Test func aCopyWithNoDownloadShowsTheFolder() async throws {
        let directory = try TemporaryDirectory(), suite = try TemporaryDefaults()
        let rig = try VoiceRig(directory.url, suite.defaults, status: .modelsMissing(directory: directory.url))
        #expect(rig.voice.labsUIState.models == .missing)
        rig.harness.windows.main.labs.perform(.revealModelsFolder)
        #expect(rig.harness.system.opened == [rig.runtime.modelsDirectory])
    }
}

@MainActor
@Suite struct VoiceEnrollmentTests {
    @Test func tenSecondsMakeASavedProfileAndTheMicrophoneIsLetGo() async throws {
        let directory = try TemporaryDirectory(), suite = try TemporaryDefaults()
        let rig = try VoiceRig(directory.url, suite.defaults)
        #expect(rig.voice.labsUIState.enrollment == .notEnrolled)
        rig.voice.startEnrollment()
        await eventually { rig.harness.capture.starts == 1 }
        rig.harness.capture.deliver(seconds: 10, at: 0)
        await eventually { rig.voice.enrollment == .enrolled(micCount: 1, hasTemporaryShift: false) }
        await rig.voice.saved()
        #expect(rig.store.load() != nil)
        #expect(rig.voice.labsUIState.hasProfile)
    }

    @Test func finishEarlyNeedsFourSeconds() async throws {
        let directory = try TemporaryDirectory(), suite = try TemporaryDefaults()
        let rig = try VoiceRig(directory.url, suite.defaults)
        rig.voice.startEnrollment()
        await eventually { rig.harness.capture.starts == 1 }
        rig.harness.capture.deliver(seconds: 2, at: 0)
        await eventually { if case .recording(2, 10, _) = rig.voice.enrollment { true } else { false } }
        rig.voice.finishEnrollmentEarly()
        try await Task.sleep(for: .milliseconds(50))
        #expect(rig.store.load() == nil, "Two seconds is not enough to finish on")
        rig.harness.capture.deliver(seconds: 3, at: 2)
        await eventually { if case .recording(5, _, _) = rig.voice.enrollment { true } else { false } }
        rig.voice.finishEnrollmentEarly()
        await eventually { rig.voice.enrollment == .enrolled(micCount: 1, hasTemporaryShift: false) }
    }

    @Test func cancellingKeepsNothing() async throws {
        let directory = try TemporaryDirectory(), suite = try TemporaryDefaults()
        let rig = try VoiceRig(directory.url, suite.defaults)
        rig.voice.startEnrollment()
        await eventually { rig.harness.capture.starts == 1 }
        rig.harness.capture.deliver(seconds: 5, at: 0)
        await eventually { if case .recording(5, _, _) = rig.voice.enrollment { true } else { false } }
        rig.harness.windows.main.labs.perform(.cancelEnrollment)
        #expect(rig.voice.enrollment == .notEnrolled)
        try await Task.sleep(for: .milliseconds(50))
        #expect(rig.store.load() == nil)
    }

    @Test func aDeniedMicrophoneOrMissingModelsRecordNothing() async throws {
        let directory = try TemporaryDirectory(), suite = try TemporaryDefaults()
        let denied = try VoiceRig(directory.url, suite.defaults, microphone: DeniedMicrophone())
        denied.voice.startEnrollment()
        await eventually { if case .failed = denied.voice.enrollment { true } else { false } }

        let other = try TemporaryDirectory(), otherSuite = try TemporaryDefaults()
        let missing = try VoiceRig(other.url, otherSuite.defaults, status: .modelsMissing(directory: other.url))
        missing.voice.startEnrollment()
        await eventually { if case .failed = missing.voice.enrollment { true } else { false } }
        #expect(denied.harness.capture.starts == 0 && missing.harness.capture.starts == 0)
    }

    @Test func aDictationTakesTheMicrophoneFromAnEnrollment() async throws {
        let directory = try TemporaryDirectory(), suite = try TemporaryDefaults()
        let rig = try VoiceRig(directory.url, suite.defaults)
        await eventually { rig.harness.app.runtime.state.engine == .ready }
        rig.voice.startEnrollment()
        await eventually { rig.harness.capture.starts == 1 }
        rig.harness.capture.deliver(seconds: 1, at: 0)
        await rig.harness.dictate()
        await eventually { rig.voice.enrollment == .notEnrolled }
        #expect(rig.store.load() == nil)
        // And an enrollment waits while a dictation records.
        rig.harness.app.relay.handle(.holdPressed, at: rig.harness.clock.now)
        await eventually { if case .recording = rig.harness.app.runtime.state.capture { true } else { false } }
        rig.voice.startEnrollment()
        #expect(rig.voice.enrollment == .notEnrolled)
    }
}

@MainActor
@Suite struct VoiceRecoveryTests {
    @Test func transcribeAnywayPastesWithTheEngineItselfAndLeavesTheProfile() async throws {
        let directory = try TemporaryDirectory(), suite = try TemporaryDefaults()
        let rig = try VoiceRig(directory.url, suite.defaults, enrolled: true)
        let id = try await rig.offer()
        #expect(rig.voice.holdsRecoveryAudio)
        #expect(rig.harness.pill.current == .notice(try #require(rig.voice.notice)))
        #expect(rig.voice.notice?.actions.map(\.title) == ["Transcribe Anyway", "That Was Me (72h)", "Dismiss"])

        rig.harness.pill.onNoticeAction(id, VoiceIsolationCoordinator.ActionID.transcribeAnyway)
        await eventually { rig.harness.inserter.composed.count == 1 }
        #expect(rig.harness.speech.retries == 1, "The unwrapped engine heard it")
        #expect(!rig.voice.holdsRecoveryAudio)
        #expect(rig.voice.enrollment == .enrolled(micCount: 1, hasTemporaryShift: false))
        await rig.voice.saved()
        #expect(rig.store.load()?.ephemeralShift == nil)
    }

    @Test func thatWasMePastesAndAdjustsTheProfileFor72Hours() async throws {
        let directory = try TemporaryDirectory(), suite = try TemporaryDefaults()
        let rig = try VoiceRig(directory.url, suite.defaults, enrolled: true)
        let id = try await rig.offer()
        rig.voice.noticeAction(id, action: VoiceIsolationCoordinator.ActionID.thatWasMe)
        await eventually { rig.harness.inserter.composed.count == 1 }
        #expect(!rig.voice.holdsRecoveryAudio)
        #expect(rig.voice.enrollment == .enrolled(micCount: 1, hasTemporaryShift: true))
        await rig.voice.saved()
        #expect(rig.store.load()?.ephemeralShift != nil)

        rig.harness.windows.main.labs.perform(.clearTemporaryShift)
        #expect(rig.voice.enrollment == .enrolled(micCount: 1, hasTemporaryShift: false))
        await rig.voice.saved()
        #expect(rig.store.load()?.ephemeralShift == nil)
    }

    @Test func dismissingOrWaiting90SecondsDropsTheAudio() async throws {
        let directory = try TemporaryDirectory(), suite = try TemporaryDefaults()
        let rig = try VoiceRig(directory.url, suite.defaults, enrolled: true)
        let id = try await rig.offer()
        rig.voice.noticeAction(id, action: VoiceIsolationCoordinator.ActionID.dismiss)
        #expect(rig.voice.notice == nil && !rig.voice.holdsRecoveryAudio)
        rig.voice.noticeAction(id, action: VoiceIsolationCoordinator.ActionID.transcribeAnyway)

        _ = try await rig.offer()
        rig.harness.clock.advance(by: 89)
        try await Task.sleep(for: .milliseconds(20))
        #expect(rig.voice.holdsRecoveryAudio)
        rig.harness.clock.advance(by: 1)
        await eventually { rig.voice.notice == nil && !rig.voice.holdsRecoveryAudio }
        #expect(rig.harness.inserter.composed.isEmpty && rig.harness.speech.retries == 0)
    }

    @Test func aNewDictationWithdrawsTheOffer() async throws {
        let directory = try TemporaryDirectory(), suite = try TemporaryDefaults()
        let rig = try VoiceRig(directory.url, suite.defaults, enrolled: true)
        await eventually { rig.harness.app.runtime.state.engine == .ready }
        _ = try await rig.offer()
        await rig.harness.dictate()
        await eventually { !rig.voice.holdsRecoveryAudio && rig.voice.notice == nil }
    }

    @Test func briefOrDisabledSuppressionsAreNotOffered() async throws {
        let directory = try TemporaryDirectory(), suite = try TemporaryDefaults()
        let rig = try VoiceRig(directory.url, suite.defaults, enrolled: true)
        rig.voice.handleReport(VoiceRig.suppressed(0.5))
        #expect(rig.voice.notice == nil)
        _ = try await rig.offer()
        rig.harness.app.settings.onlyMyVoice = false
        await eventually { rig.voice.notice == nil && !rig.voice.holdsRecoveryAudio }
        await eventually { rig.runtime.counts.evictions == 1 }
        rig.voice.handleReport(VoiceRig.suppressed())
        #expect(rig.voice.notice == nil)
    }

    /// A dictation the filter emptied would say "Nothing heard"; the offer takes its place.
    @Test func theOfferReplacesNothingHeard() async throws {
        let directory = try TemporaryDirectory(), suite = try TemporaryDefaults()
        let rig = try VoiceRig(directory.url, suite.defaults, enrolled: true)
        await eventually { rig.harness.app.runtime.state.engine == .ready }
        rig.harness.speech.transcript = ""
        rig.probe.queue(VoiceRig.suppressed())
        await rig.harness.dictate()
        await eventually { rig.voice.notice != nil }
        await eventually { rig.harness.pill.current == .notice(rig.voice.notice!) }
    }
}

@MainActor
@Suite struct VoiceLearningTests {
    @Test func aPastedDictationTeachesTheProfile() async throws {
        let directory = try TemporaryDirectory(), suite = try TemporaryDefaults()
        let rig = try VoiceRig(directory.url, suite.defaults, enrolled: true)
        await eventually { rig.harness.app.runtime.state.engine == .ready }
        rig.probe.queue(VoiceRig.isolated)
        await rig.harness.dictate()
        await eventually { rig.voice.enrollment == .enrolled(micCount: 2, hasTemporaryShift: false) }
        await rig.voice.saved()
        #expect(rig.store.load()?.microphones.keys.sorted() == ["built-in", "usb-mic"])
    }

    @Test func aDiscardedDictationTeachesNothing() async throws {
        let directory = try TemporaryDirectory(), suite = try TemporaryDefaults()
        let rig = try VoiceRig(directory.url, suite.defaults, enrolled: true)
        rig.voice.handleReport(VoiceRig.isolated)
        rig.voice.onDictationDiscarded()
        rig.voice.onDictationPasted()
        await rig.voice.saved()
        #expect(rig.store.load()?.microphones.keys.sorted() == ["built-in"])
        #expect(rig.voice.enrollment == .enrolled(micCount: 1, hasTemporaryShift: false))
    }

    @Test func forgettingDeletesTheProfile() async throws {
        let directory = try TemporaryDirectory(), suite = try TemporaryDefaults()
        let rig = try VoiceRig(directory.url, suite.defaults, enrolled: true)
        #expect(rig.voice.enrollment == .enrolled(micCount: 1, hasTemporaryShift: false))
        _ = try await rig.offer()
        rig.harness.windows.main.labs.perform(.forgetVoice)
        #expect(rig.voice.enrollment == .notEnrolled && !rig.voice.holdsRecoveryAudio)
        await rig.voice.saved()
        #expect(!FileManager.default.fileExists(atPath: rig.store.fileURL.path))
    }
}

@MainActor
@Suite struct VoiceIsolationWiringTests {
    /// Only the session's stream goes through the isolating engine. Files, screen notes, Run Log retries and a
    /// recovered dictation use the engine itself, which is a different object with nothing wrapped around it.
    @Test func onlyLiveDictationIsIsolated() async throws {
        let directory = try TemporaryDirectory(), suite = try TemporaryDefaults()
        let rig = try VoiceRig(directory.url, suite.defaults)
        let app = rig.harness.app
        await eventually { app.runtime.state.engine == .ready }
        await rig.harness.dictate()
        await eventually { rig.harness.inserter.composed.count == 1 }
        #expect(rig.probe.opened == 1 && rig.harness.speech.opened.count == 1)

        #expect(app.speech as AnyObject === rig.harness.speech)
        #expect(app.files as AnyObject === rig.harness.speech.files)
        await eventually { rig.harness.windows.main.runLog.items.count == 1 }
        let id = try #require(rig.harness.windows.main.runLog.items.first?.id)
        rig.harness.windows.main.runLog.actions.retry(id)
        await eventually { rig.harness.speech.retries == 1 }
        #expect(rig.probe.opened == 1, "A retry did not open an isolated stream")
    }

    /// The engine reads the experiment's settings and microphone when a stream opens.
    @Test func theEngineReadsTheSettingsAsTheyAre() async throws {
        let directory = try TemporaryDirectory(), suite = try TemporaryDefaults()
        let rig = try VoiceRig(directory.url, suite.defaults, on: false)
        #expect(rig.probe.activation == VoiceIsolationActivation(isEnabled: false, separateOverlaps: true,
                                                                  micID: "built-in"))
        rig.harness.windows.main.labs.set(LabsVoiceIsolationState.experimentID, true)
        rig.harness.windows.main.labs.perform(.separateOverlaps(false))
        await eventually { rig.probe.activation?.isEnabled == true && rig.probe.activation?.separateOverlaps == false }
        await eventually { rig.runtime.counts.evictions == 1 }
    }

    @Test func labsShowsTheCardOnlyWithTheExperimentOn() async throws {
        let directory = try TemporaryDirectory(), suite = try TemporaryDefaults()
        let rig = try VoiceRig(directory.url, suite.defaults, on: false)
        let labs = rig.harness.windows.main.labs
        await eventually { labs.voiceIsolation != nil }
        #expect(labs.voiceIsolationPanel == nil)
        labs.set(LabsVoiceIsolationState.experimentID, true)
        await eventually { labs.voiceIsolationPanel?.models == .ready(overlapAvailable: true) }

        let plain = try TemporaryDirectory(), plainSuite = try TemporaryDefaults()
        let without = Harness(directory: plain.url, defaults: plainSuite.defaults)
        without.app.start()
        #expect(without.app.voiceIsolation == nil && without.windows.main.labs.voiceIsolation == nil)
    }
}
