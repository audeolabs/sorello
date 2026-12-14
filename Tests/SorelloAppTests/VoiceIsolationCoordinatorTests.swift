import DictationCore
import Foundation
import MacPlatform
import Persistence
import SorelloUI
import SpeechEngine
import Synchronization
import Testing
import VoiceIsolation
@testable import SorelloApp

// Labs' "Only my voice" through the whole graph (ARCHITECTURE.md, section 9, invariants 1 and 3): the models download
// only when asked, enrollment records once and keeps no audio, a suppressed dictation is offered back for 90 s from
// memory, the profile learns only from what its own dictation pasted, and only the session's dictations are isolated.

/// A runtime whose models are as the test says, and which counts what it was asked. Its sessions pass the audio
/// through and finish with the report the test queued, so the real isolating engine runs in front of the session.
final class FakeVoiceRuntime: VoiceIsolationRuntimeProviding {
    struct Counts: Equatable {
        var reloads = 0, prepares = 0, warms = 0, evictions = 0
    }

    /// What a session was made for.
    struct SessionRequest: Equatable {
        var micID: String
        var separateOverlaps: Bool
    }

    private struct State {
        var status: VoiceIsolationBundleStatus
        var afterReload: VoiceIsolationBundleStatus?
        var counts = Counts()
        var sessions: [SessionRequest] = []
        var queued: (report: VoiceIsolationReport, deferred: Bool)?
        var held: [CheckedContinuation<Void, Never>] = []
    }

    private let state: Mutex<State>
    private let segmenter: any VoiceSegmenting
    let modelsDirectory: URL

    init(_ status: VoiceIsolationBundleStatus, afterReload: VoiceIsolationBundleStatus? = nil, directory: URL,
         segmenter: any VoiceSegmenting = FakeSegmenter()) {
        state = Mutex(State(status: status, afterReload: afterReload))
        self.segmenter = segmenter
        modelsDirectory = directory.appendingPathComponent("VoiceIsolationModels", isDirectory: true)
    }

    var status: VoiceIsolationBundleStatus { state.withLock { $0.status } }
    var counts: Counts { state.withLock { $0.counts } }
    /// The sessions made, one for each isolated dictation, in order.
    var sessions: [SessionRequest] { state.withLock { $0.sessions } }
    /// Deferred reports waiting for `sendHeld()`.
    var held: Int { state.withLock { $0.held.count } }

    /// What the next session reports when its dictation finishes; `deferred` holds it until `sendHeld()`, as one
    /// whose embedding is still being made would be. The engine stamps it with its dictation's id.
    func queue(_ report: VoiceIsolationReport, deferred: Bool = false) {
        state.withLock { $0.queued = (report, deferred) }
    }

    /// Lets the deferred reports go, oldest first.
    func sendHeld() {
        let held = state.withLock { state in
            defer { state.held = [] }
            return state.held
        }
        for waiting in held { waiting.resume() }
    }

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
        return ready ? (segmenter, FakeEmbedder()) : (nil, nil)
    }

    func warmOverlapSeparatorInBackground() { state.withLock { $0.counts.warms += 1 } }
    func evictOverlapSeparatorNow() async { state.withLock { $0.counts.evictions += 1 } }
    func makeSession(micID: String, separateOverlaps: Bool, profile: VoiceProfile) -> (any VoiceIsolationChunkSession)? {
        let queued = state.withLock { state in
            state.sessions.append(SessionRequest(micID: micID, separateOverlaps: separateOverlaps))
            defer { state.queued = nil }
            return state.queued
        }
        guard let queued else { return PassingSession(finish: VoiceIsolationFinish(decision: .passRaw, tailSamples: [])) }
        let report: VoiceIsolationFinish.Report = !queued.deferred ? .immediate(queued.report) : .deferred { [self] in
            await withCheckedContinuation { waiting in state.withLock { $0.held.append(waiting) } }
            return queued.report
        }
        return PassingSession(finish: VoiceIsolationFinish(decision: queued.report.decision, tailSamples: [],
                                                           report: report))
    }
}

/// Keeps every sample and finishes as it was told.
private struct PassingSession: VoiceIsolationChunkSession {
    let finish: VoiceIsolationFinish
    func appendAndDrain(_ samples: [Float]) async -> [Float] { samples }
    func finish() async -> VoiceIsolationFinish { finish }
    func cancel() async {}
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

/// Hears as `FakeSegmenter` does, but only once the test lets it, so a profile can be caught being made.
final class HeldSegmenter: VoiceSegmenting {
    private let gate = DispatchSemaphore(value: 0)
    private let progress = Mutex((entered: 0, left: 0))
    var entered: Int { progress.withLock { $0.entered } }
    var left: Int { progress.withLock { $0.left } }

    func release() { gate.signal() }

    func segment(_ samples: [Float]) throws -> SegmentationResult {
        progress.withLock { $0.entered += 1 }
        gate.wait()
        defer { progress.withLock { $0.left += 1 } }
        return try FakeSegmenter().segment(samples)
    }
}

struct FakeEmbedder: SpeakerEmbedding {
    static let voice: [Float] = [1, 0, 0, 0]
    func embed(_ samples: [Float]) throws -> [Float] { Self.voice }
}

/// The app with "Only my voice" over fakes, its runtime and download as given.
@MainActor
private final class VoiceRig {
    let harness: Harness
    let runtime: FakeVoiceRuntime
    let store: VoiceProfileStore
    let corrupt: AsyncStream<Void>.Continuation
    /// The screen notes' fakes, when the rig has them.
    let notes: NoteFakes?
    var voice: VoiceIsolationCoordinator { harness.app.voiceIsolation! }

    init(_ directory: URL, _ defaults: UserDefaults, status: VoiceIsolationBundleStatus = .ready(overlapAvailable: true),
         afterReload: VoiceIsolationBundleStatus? = nil, download: FakeDownload? = nil,
         microphone: any MicrophoneAuthorizing = GrantedMicrophone(), enrolled: Bool = false, on: Bool = true,
         segmenter: any VoiceSegmenting = FakeSegmenter(), screenNotes: Bool = false) throws {
        runtime = FakeVoiceRuntime(status, afterReload: afterReload, directory: directory, segmenter: segmenter)
        store = VoiceProfileStore(fileURL: AppPaths(root: directory).voiceProfileFile)
        if enrolled {
            try store.save(VoiceProfileData(anchor: FakeEmbedder.voice, microphones: [
                "built-in": .init(embeddings: [FakeEmbedder.voice], prototype: FakeEmbedder.voice)]))
        }
        let (bundleCorrupt, corrupt) = AsyncStream<Void>.makeStream()
        self.corrupt = corrupt
        let clock = ManualClock()
        notes = screenNotes ? NoteFakes(clock: clock) : nil
        harness = Harness(directory: directory, defaults: defaults, microphone: microphone,
                          screenNotes: notes?.platform, clock: clock, voiceIsolation:
            VoiceIsolationDependencies(profile: VoiceProfile(), store: store, runtime: runtime, download: download,
                                       bundleCorrupt: bundleCorrupt))
        harness.app.settings.onlyMyVoice = on
        harness.app.settings.screenNotes = screenNotes
        harness.app.start()
    }

    /// A suppressed dictation with `seconds` of speech, said by the enrolled voice.
    static func suppressed(_ seconds: Double = 1.5, id: DictationID? = nil) -> VoiceIsolationReport {
        VoiceIsolationReport(dictationID: id,
                             rawSamples: [Float](repeating: 0.1, count: Int(seconds * AudioFormat.sampleRate)),
                             micID: "built-in", decision: .suppressed(rawSpeechSeconds: seconds),
                             candidateEmbedding: FakeEmbedder.voice, isPureForRecovery: true)
    }

    /// An isolated dictation, pure enough to learn from, heard on `micID`, a second microphone by default.
    static func isolated(_ id: DictationID? = nil, micID: String = "usb-mic") -> VoiceIsolationReport {
        VoiceIsolationReport(dictationID: id, rawSamples: [0.1, 0.2], micID: micID, decision: .passRaw,
                             candidateEmbedding: FakeEmbedder.voice, isPureForAdaptation: true)
    }

    func offer(_ report: VoiceIsolationReport = suppressed()) async throws -> UInt64 {
        let before = voice.notice?.id
        voice.handleReport(report)
        await eventually { voice.notice != nil && voice.notice?.id != before }
        return try #require(voice.notice?.id)
    }

    /// The microphones the saved profile has learned, once every save asked for has finished.
    func savedMicrophones() async -> [String]? {
        await voice.saved()
        return store.load()?.microphones.keys.sorted()
    }

    /// Waits until the experiment's switch has reached the coordinator.
    func turn(_ on: Bool) async {
        harness.app.settings.onlyMyVoice = on
        await eventually { voice.activation.withLock { $0.isEnabled } == on }
    }

    /// Records until the recording shows `seconds`.
    func record(_ seconds: Double) async {
        await eventually { harness.capture.starts >= 1 }
        harness.capture.deliver(seconds: seconds, at: 0)
        await eventually {
            if case .recording(let elapsed, _, _) = voice.enrollment { elapsed >= seconds } else { false }
        }
    }
}

@MainActor
@Suite struct VoiceIsolationDownloadTests {
    @Test func theModelsDownloadOnlyWhenAskedAndLoadWhenTheyArrive() async throws {
        let directory = try TemporaryDirectory(), suite = try TemporaryDefaults()
        let download = FakeDownload(.absent)
        let rig = try VoiceRig(directory.url, suite.defaults, status: .modelsMissing(directory: directory.url),
                               afterReload: .ready(overlapAvailable: true), download: download)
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

    /// The download says the models are here, but the runtime finds none: at launch the runtime is asked to verify
    /// them and the download looks again, rather than Labs preparing for ever.
    @Test func anInstalledDownloadTheRuntimeCannotFindIsCheckedAtLaunch() async throws {
        let directory = try TemporaryDirectory(), suite = try TemporaryDefaults()
        let download = FakeDownload(.installed)
        let rig = try VoiceRig(directory.url, suite.defaults, status: .modelsMissing(directory: directory.url),
                               download: download)
        #expect(rig.voice.labsUIState.models == .preparing)
        await eventually { download.refreshes == 1 && rig.runtime.counts.prepares >= 1 }
        download.publish(.absent)
        await eventually { rig.voice.labsUIState.models == .download(.notStarted(size: 138_084_519)) }
        #expect(download.starts == 0)
    }

    /// The runtime discarded a damaged bundle: Labs says so, with Reload, until the download offers itself again.
    @Test func aDamagedBundleShowsTheFailureThenOffersTheDownloadAgain() async throws {
        let directory = try TemporaryDirectory(), suite = try TemporaryDefaults()
        let download = FakeDownload(.installed)
        let rig = try VoiceRig(directory.url, suite.defaults, status: .modelsMissing(directory: directory.url),
                               download: download)
        await eventually { download.refreshes == 1 }
        rig.corrupt.yield()
        await eventually { download.refreshes == 2 }
        await eventually { if case .failed = rig.voice.labsUIState.models { true } else { false } }

        rig.harness.windows.main.labs.perform(.reloadModels)
        await eventually { rig.runtime.counts.reloads == 1 && download.refreshes == 3 }
        download.publish(.absent)
        await eventually { rig.voice.labsUIState.models == .download(.notStarted(size: 138_084_519)) }
        #expect(download.starts == 0)
    }

    @Test func aCopyWithNoDownloadShowsTheFolderOnlyItsOwnerCanRead() async throws {
        let directory = try TemporaryDirectory(), suite = try TemporaryDefaults()
        let rig = try VoiceRig(directory.url, suite.defaults, status: .modelsMissing(directory: directory.url))
        #expect(rig.voice.labsUIState.models == .missing)
        rig.harness.windows.main.labs.perform(.revealModelsFolder)
        #expect(rig.harness.system.opened == [rig.runtime.modelsDirectory])
        let attributes = try FileManager.default.attributesOfItem(atPath: rig.runtime.modelsDirectory.path)
        #expect((attributes[.posixPermissions] as? NSNumber)?.intValue == 0o700)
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
        #expect(rig.voice.labsUIState.controls == [.reEnroll, .forgetVoice])
    }

    /// The passage to read appears only once the microphone records it.
    @Test func thePassageWaitsForTheMicrophone() async throws {
        let directory = try TemporaryDirectory(), suite = try TemporaryDefaults()
        let rig = try VoiceRig(directory.url, suite.defaults)
        rig.voice.startEnrollment()
        #expect(rig.voice.enrollment == .processing && rig.voice.labsUIState.recording == nil)
        await eventually { rig.harness.capture.starts == 1 }
        await eventually { rig.voice.enrollment == .recording(elapsedSeconds: 0, targetSeconds: 10, level: 0) }
    }

    @Test func finishEarlyNeedsFourSeconds() async throws {
        let directory = try TemporaryDirectory(), suite = try TemporaryDefaults()
        let rig = try VoiceRig(directory.url, suite.defaults)
        rig.voice.startEnrollment()
        await rig.record(2)
        rig.voice.finishEnrollmentEarly()
        #expect(rig.voice.enrollment.isRecording, "Two seconds is not enough to finish on")
        rig.harness.capture.deliver(seconds: 3, at: 2)
        await eventually {
            if case .recording(let elapsed, _, _) = rig.voice.enrollment { elapsed >= 5 } else { false }
        }
        rig.voice.finishEnrollmentEarly()
        await eventually { rig.voice.enrollment == .enrolled(micCount: 1, hasTemporaryShift: false) }
    }

    @Test func cancellingKeepsNothing() async throws {
        let directory = try TemporaryDirectory(), suite = try TemporaryDefaults()
        let rig = try VoiceRig(directory.url, suite.defaults)
        rig.voice.startEnrollment()
        await rig.record(5)
        rig.harness.windows.main.labs.perform(.cancelEnrollment)
        #expect(rig.voice.enrollment == .notEnrolled)
        rig.harness.capture.deliver(seconds: 5, at: 5)
        await rig.voice.saved()
        #expect(rig.store.load() == nil && rig.voice.enrollment == .notEnrolled)
    }

    /// Escape, the Mac locking or sleeping, and closing the window Labs is in each throw the recording away.
    @Test func escapeAnInterruptionOrClosingTheWindowCancelsTheRecording() async throws {
        let ends: [(String, @MainActor (Harness) -> Void)] = [
            ("Escape", { $0.app.relay.handle(.cancelPressed, at: $0.clock.now) }),
            ("system interruption", { $0.app.relay.handle(.systemInterrupted, at: $0.clock.now) }),
            ("main window closed", { $0.windows.windowClosed(.main) }),
        ]
        for (name, end) in ends {
            let directory = try TemporaryDirectory(), suite = try TemporaryDefaults()
            let rig = try VoiceRig(directory.url, suite.defaults)
            rig.voice.startEnrollment()
            await rig.record(5)
            end(rig.harness)
            #expect(rig.voice.enrollment == .notEnrolled, "\(name)")
            rig.harness.capture.deliver(seconds: 5, at: 5)
            await rig.voice.saved()
            #expect(rig.store.load() == nil, "\(name)")
        }
    }

    /// The profile is labelled with the microphone that recorded it, even if another is chosen while it records.
    @Test func theMicrophoneChosenAsRecordingStartsLabelsTheProfile() async throws {
        let directory = try TemporaryDirectory(), suite = try TemporaryDefaults()
        let rig = try VoiceRig(directory.url, suite.defaults)
        rig.voice.startEnrollment()
        await rig.record(3)
        rig.harness.app.live.microphones = FakeMicrophones.desk
            + [AudioInputDevice(id: "usb-mic", name: "Desk USB", isDefault: false, transport: .wired)]
        rig.harness.app.settings.microphoneID = "usb-mic"
        await eventually { rig.voice.activation.withLock { $0.micID } == "usb-mic" }
        rig.harness.capture.deliver(seconds: 7, at: 3)
        await eventually { rig.voice.enrollment == .enrolled(micCount: 1, hasTemporaryShift: false) }
        #expect(await rig.savedMicrophones() == ["built-in"])
    }

    /// A recording the microphone stopped partway through is not enrolled on.
    @Test func anInterruptedRecordingFailsAndKeepsNothing() async throws {
        for event in [CaptureEvent.interrupted(.deviceRemoved), .failed(.deviceUnavailable)] {
            let directory = try TemporaryDirectory(), suite = try TemporaryDefaults()
            let rig = try VoiceRig(directory.url, suite.defaults)
            rig.voice.startEnrollment()
            await rig.record(5)
            rig.harness.capture.send(event)
            await eventually { if case .failed = rig.voice.enrollment { true } else { false } }
            await rig.voice.saved()
            #expect(rig.store.load() == nil, "\(event)")
            #expect(rig.voice.labsUIState.controls == [.enroll], "No profile was kept: \(event)")
        }
    }

    /// A re-enrollment that fails keeps the profile made before it, and Labs offers it again beside Forget.
    @Test func aFailedReEnrollmentKeepsTheProfile() async throws {
        let directory = try TemporaryDirectory(), suite = try TemporaryDefaults()
        let rig = try VoiceRig(directory.url, suite.defaults, microphone: DeniedMicrophone(), enrolled: true)
        rig.voice.startEnrollment()
        await eventually { if case .failed(_, keptProfile: true) = rig.voice.enrollment { true } else { false } }
        #expect(rig.voice.labsUIState.controls == [.reEnroll, .forgetVoice])
        #expect(rig.voice.labsUIState.enrollmentStatus == "Enrolled \u{00B7} previous profile kept")
        rig.harness.windows.main.labs.perform(.forgetVoice)
        #expect(rig.voice.labsUIState.enrollment == .notEnrolled)
    }

    /// Forgetting the voice while the profile is being made wins: the profile that was being made is never kept.
    @Test func forgettingWhileTheProfileIsMadeWins() async throws {
        let directory = try TemporaryDirectory(), suite = try TemporaryDefaults()
        let segmenter = HeldSegmenter()
        let rig = try VoiceRig(directory.url, suite.defaults, enrolled: true, segmenter: segmenter)
        rig.voice.startEnrollment()
        await eventually { rig.harness.capture.starts == 1 }
        rig.harness.capture.deliver(seconds: 10, at: 0)
        await eventually { segmenter.entered == 1 && rig.voice.enrollment == .processing }
        rig.harness.windows.main.labs.perform(.cancelEnrollment)
        #expect(rig.voice.enrollment == .processing, "The microphone is free; only a forget stops it now")

        rig.harness.windows.main.labs.perform(.forgetVoice)
        #expect(rig.voice.enrollment == .notEnrolled)
        segmenter.release()
        await eventually { segmenter.left == 1 }
        for _ in 0..<20 { await Task.yield() }
        await rig.voice.saved()
        #expect(rig.voice.labsUIState.enrollment == .notEnrolled)
        #expect(!FileManager.default.fileExists(atPath: rig.store.fileURL.path))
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

    @Test func aScreenNoteTakesTheMicrophoneFromAnEnrollment() async throws {
        let directory = try TemporaryDirectory(), suite = try TemporaryDefaults()
        let rig = try VoiceRig(directory.url, suite.defaults, screenNotes: true)
        let notes = try #require(rig.harness.app.notes)
        rig.voice.startEnrollment()
        await rig.record(2)
        rig.harness.app.relay.handle(.screenNotePressed, at: rig.harness.clock.now)
        await eventually { notes.phase != .idle }
        await eventually { rig.voice.enrollment == .notEnrolled }
        // And an enrollment waits while a screen note records.
        rig.voice.startEnrollment()
        #expect(rig.voice.enrollment == .notEnrolled && rig.harness.capture.starts == 1)
        notes.cancel()
    }
}

@MainActor
@Suite struct VoiceRecoveryTests {
    @Test func transcribeAnywayPastesWithTheEngineItselfAndLeavesTheProfile() async throws {
        let directory = try TemporaryDirectory(), suite = try TemporaryDefaults()
        let rig = try VoiceRig(directory.url, suite.defaults, enrolled: true)
        let id = try await rig.offer()
        #expect(rig.voice.holdsRecoveryAudio)
        let shown = try #require(rig.voice.notice)
        await eventually { rig.harness.pill.current == .notice(shown) }
        #expect(rig.voice.notice?.text == "Filtered by Only my voice")
        #expect(rig.voice.notice?.actions.map(\.title) == ["Transcribe Anyway", "That Was Me (72 h)", "Dismiss"])

        rig.harness.pill.onNoticeAction(id, VoiceIsolationCoordinator.ActionID.transcribeAnyway)
        await eventually { rig.harness.inserter.composed.count == 1 }
        #expect(rig.harness.inserter.composed.first?.isDictation == true)
        #expect(rig.harness.speech.retries == 1, "The unwrapped engine heard it")
        await eventually { !rig.voice.holdsRecoveryAudio }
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
        #expect(rig.harness.inserter.composed.first?.isDictation == true)
        await eventually { !rig.voice.holdsRecoveryAudio }
        #expect(rig.voice.enrollment == .enrolled(micCount: 1, hasTemporaryShift: true))
        #expect(rig.voice.labsUIState.enrollment == .enrolled(micCount: 1, hasTemporaryShift: true))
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

        let sleeping = rig.harness.clock.sleeperCount
        _ = try await rig.offer()
        await eventually { rig.harness.clock.sleeperCount > sleeping }
        rig.harness.clock.advance(by: 89)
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

    /// A suppressed report that arrives after a newer dictation has started is not offered: it is not the dictation
    /// the user is looking at.
    @Test func aSuppressedReportFromAnEarlierDictationIsNotOffered() async throws {
        let directory = try TemporaryDirectory(), suite = try TemporaryDefaults()
        let rig = try VoiceRig(directory.url, suite.defaults, enrolled: true)
        let first = DictationID(1), second = DictationID(2)
        rig.voice.onDictationStarted(first)
        rig.voice.onDictationStarted(second)
        rig.voice.handleReport(VoiceRig.suppressed(id: first))
        #expect(rig.voice.notice == nil && !rig.voice.holdsRecoveryAudio)
        rig.voice.handleReport(VoiceRig.suppressed(id: second))
        #expect(rig.voice.notice != nil && rig.voice.holdsRecoveryAudio)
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

    /// A recovery being transcribed is the suppressed dictation's audio too: turning the experiment off or quitting
    /// cancels it, and nothing is pasted or learned.
    @Test func turningOffOrStoppingCancelsARecoveryUnderWay() async throws {
        let ends: [(String, @MainActor (VoiceRig) async -> Void)] = [
            ("off", { await $0.turn(false) }),
            ("stop", { $0.voice.stop() }),
            ("run log cleared", { $0.harness.windows.main.runLog.actions.clearAll() }),
        ]
        for (name, end) in ends {
            let directory = try TemporaryDirectory(), suite = try TemporaryDefaults()
            let rig = try VoiceRig(directory.url, suite.defaults, enrolled: true)
            rig.harness.speech.holdRetries()
            let id = try await rig.offer()
            rig.voice.noticeAction(id, action: VoiceIsolationCoordinator.ActionID.thatWasMe)
            await eventually { rig.harness.speech.retries == 1 }
            #expect(rig.voice.holdsRecoveryAudio, "\(name)")
            await end(rig)
            #expect(!rig.voice.holdsRecoveryAudio, "\(name)")
            rig.harness.speech.releaseRetries()
            await eventually { rig.harness.speech.retriesReturned == 1 }
            for _ in 0..<20 { await Task.yield() }
            #expect(rig.harness.inserter.composed.isEmpty, "\(name)")
            #expect(rig.voice.notice == nil, "\(name)")
            await rig.voice.saved()
            #expect(rig.store.load()?.ephemeralShift == nil, "\(name)")
        }
    }

    @Test func aRecoveryThatCannotBePastedSaysSo() async throws {
        let directory = try TemporaryDirectory(), suite = try TemporaryDefaults()
        let rig = try VoiceRig(directory.url, suite.defaults, enrolled: true)
        rig.harness.inserter.failure = .eventPostFailed
        let id = try await rig.offer()
        rig.voice.noticeAction(id, action: VoiceIsolationCoordinator.ActionID.transcribeAnyway)
        await eventually { rig.voice.notice?.tone == .error }
        #expect(rig.voice.notice?.text == "Couldn\u{2019}t paste that recording")
        #expect(rig.harness.inserter.composed.count == 1)
    }

    /// An error notice's expiry is its own: an offer still held keeps its 90 s, and its audio goes when they end.
    @Test func anErrorNoticeLeavesAnOffersExpiryAlone() async throws {
        let directory = try TemporaryDirectory(), suite = try TemporaryDefaults()
        let rig = try VoiceRig(directory.url, suite.defaults, enrolled: true)
        let clock = rig.harness.clock
        rig.harness.speech.holdRetries()
        rig.harness.speech.retryFailure = .failed
        let first = try await rig.offer()
        rig.voice.noticeAction(first, action: VoiceIsolationCoordinator.ActionID.transcribeAnyway)
        await eventually { rig.harness.speech.retries == 1 }
        let sleeping = clock.sleeperCount
        _ = try await rig.offer()
        await eventually { clock.sleeperCount > sleeping }
        rig.harness.speech.releaseRetries()
        await eventually { rig.voice.notice?.tone == .error }
        #expect(rig.voice.notice?.text == "Couldn\u{2019}t transcribe that recording")
        await eventually { clock.sleeperCount > sleeping + 1 }
        clock.advance(by: NoticeKind.error.lifetime)
        await eventually { rig.voice.notice == nil }
        #expect(rig.voice.holdsRecoveryAudio, "The second offer's audio is still within its 90 s")
        clock.advance(by: VoiceIsolationCoordinator.recoveryLifetime)
        await eventually { !rig.voice.holdsRecoveryAudio }
    }

    @Test func clearingTheRunLogDropsTheOffersAudio() async throws {
        let directory = try TemporaryDirectory(), suite = try TemporaryDefaults()
        let rig = try VoiceRig(directory.url, suite.defaults, enrolled: true)
        _ = try await rig.offer()
        rig.harness.windows.main.runLog.actions.clearAll()
        #expect(rig.voice.notice == nil && !rig.voice.holdsRecoveryAudio)
    }

    /// A dictation the filter emptied would say "Nothing heard"; the offer takes its place.
    @Test func theOfferReplacesNothingHeard() async throws {
        let directory = try TemporaryDirectory(), suite = try TemporaryDefaults()
        let rig = try VoiceRig(directory.url, suite.defaults, enrolled: true)
        await eventually { rig.harness.app.runtime.state.engine == .ready }
        rig.harness.speech.transcript = ""
        rig.runtime.queue(VoiceRig.suppressed())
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
        rig.runtime.queue(VoiceRig.isolated())
        await rig.harness.dictate()
        await eventually { rig.voice.enrollment == .enrolled(micCount: 2, hasTemporaryShift: false) }
        #expect(await rig.savedMicrophones() == ["built-in", "usb-mic"])
    }

    /// The report is still being made when the dictation is pasted: it teaches the profile when it arrives.
    @Test func aReportArrivingAfterThePasteStillTeaches() async throws {
        let directory = try TemporaryDirectory(), suite = try TemporaryDefaults()
        let rig = try VoiceRig(directory.url, suite.defaults, enrolled: true)
        await eventually { rig.harness.app.runtime.state.engine == .ready }
        rig.runtime.queue(VoiceRig.isolated(), deferred: true)
        await rig.harness.dictate()
        await eventually { rig.harness.inserter.composed.count == 1 && rig.runtime.held == 1 }
        await eventually { rig.harness.app.runtime.state.dictationCount == 0 }
        rig.runtime.sendHeld()
        await eventually { rig.voice.enrollment == .enrolled(micCount: 2, hasTemporaryShift: false) }
        #expect(rig.runtime.sessions.count == 1)
    }

    @Test func aReportArrivingAfterADiscardTeachesNothing() async throws {
        let directory = try TemporaryDirectory(), suite = try TemporaryDefaults()
        let rig = try VoiceRig(directory.url, suite.defaults, enrolled: true)
        let id = DictationID(1)
        rig.voice.onDictationStarted(id)
        rig.voice.onDictationCompleted(id, pasted: false)
        rig.voice.handleReport(VoiceRig.isolated(id))
        #expect(await rig.savedMicrophones() == ["built-in"])
        #expect(rig.voice.enrollment == .enrolled(micCount: 1, hasTemporaryShift: false))
    }

    @Test func aDiscardedDictationTeachesNothing() async throws {
        let directory = try TemporaryDirectory(), suite = try TemporaryDefaults()
        let rig = try VoiceRig(directory.url, suite.defaults, enrolled: true)
        let id = DictationID(1)
        rig.voice.onDictationStarted(id)
        rig.voice.handleReport(VoiceRig.isolated(id))
        rig.voice.onDictationCompleted(id, pasted: false)
        rig.voice.onDictationCompleted(id, pasted: true)
        // A report that names no dictation teaches nothing, whichever dictation is pasted after it.
        rig.voice.onDictationStarted(DictationID(2))
        rig.voice.handleReport(VoiceRig.isolated())
        rig.voice.onDictationCompleted(DictationID(2), pasted: true)
        #expect(await rig.savedMicrophones() == ["built-in"])
        #expect(rig.voice.enrollment == .enrolled(micCount: 1, hasTemporaryShift: false))
    }

    /// Two dictations in flight at once, their reports and endings interleaved: each report is judged by its own
    /// dictation's ending, never the other's.
    @Test func overlappingDictationsNeverTeachEachOthersVoices() async throws {
        let directory = try TemporaryDirectory(), suite = try TemporaryDefaults()
        let rig = try VoiceRig(directory.url, suite.defaults, enrolled: true)
        let a = DictationID(1), b = DictationID(2)
        rig.voice.onDictationStarted(a)
        rig.voice.onDictationStarted(b)
        rig.voice.onDictationCompleted(a, pasted: false)
        rig.voice.handleReport(VoiceRig.isolated(b, micID: "b-mic"))
        rig.voice.onDictationCompleted(b, pasted: true)
        rig.voice.handleReport(VoiceRig.isolated(a, micID: "a-mic"))
        #expect(await rig.savedMicrophones() == ["b-mic", "built-in"])
    }

    /// Nothing heard before the voice was forgotten, the experiment turned off or the Run Log cleared teaches the
    /// profile after it.
    @Test func nothingFromBeforeATurningOffOrAClearTeaches() async throws {
        let directory = try TemporaryDirectory(), suite = try TemporaryDefaults()
        let rig = try VoiceRig(directory.url, suite.defaults, enrolled: true)
        let a = DictationID(1), b = DictationID(2)
        rig.voice.onDictationStarted(a)
        rig.voice.onDictationCompleted(a, pasted: true)
        await rig.turn(false)
        await rig.turn(true)
        rig.voice.handleReport(VoiceRig.isolated(a, micID: "a-mic"))

        rig.voice.onDictationStarted(b)
        rig.voice.handleReport(VoiceRig.isolated(b, micID: "b-mic"))
        rig.harness.windows.main.runLog.actions.clearAll()
        rig.voice.onDictationCompleted(b, pasted: true)
        #expect(await rig.savedMicrophones() == ["built-in"])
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
        #expect(rig.runtime.sessions.count == 1 && rig.harness.speech.opened.count == 1)

        #expect(app.speech as AnyObject === rig.harness.speech)
        #expect(app.files as AnyObject === rig.harness.speech.files)
        await eventually { rig.harness.windows.main.runLog.items.count == 1 }
        let id = try #require(rig.harness.windows.main.runLog.items.first?.id)
        rig.harness.windows.main.runLog.actions.retry(id)
        await eventually { rig.harness.speech.retries == 1 }
        #expect(rig.runtime.sessions.count == 1, "A retry did not open an isolated stream")
    }

    @Test func aScreenNoteIsNotIsolated() async throws {
        let directory = try TemporaryDirectory(), suite = try TemporaryDefaults()
        let rig = try VoiceRig(directory.url, suite.defaults, screenNotes: true)
        let notes = try #require(rig.harness.app.notes)
        rig.harness.app.relay.handle(.screenNotePressed, at: rig.harness.clock.now)
        await eventually { notes.phase == .recording }
        rig.harness.clock.advance(by: 1)
        rig.harness.app.relay.handle(.screenNotePressed, at: rig.harness.clock.now)
        await eventually { notes.phase == .idle }
        #expect(rig.harness.speech.wordRequests == 1, "The engine itself heard the narration")
        #expect(rig.runtime.sessions.isEmpty)
    }

    /// Each dictation's stream opens knowing which dictation it is, so its report teaches only by its own ending.
    @Test func eachStreamCarriesItsDictationsID() async throws {
        let directory = try TemporaryDirectory(), suite = try TemporaryDefaults()
        let rig = try VoiceRig(directory.url, suite.defaults, enrolled: true)
        await eventually { rig.harness.app.runtime.state.engine == .ready }
        rig.runtime.queue(VoiceRig.isolated(micID: "first-mic"))
        await rig.harness.dictate()
        await eventually { rig.harness.inserter.composed.count == 1 }
        rig.harness.clock.advance(by: 5)
        rig.runtime.queue(VoiceRig.isolated(micID: "second-mic"))
        await rig.harness.dictate()
        await eventually { rig.harness.inserter.composed.count == 2 }
        await eventually { rig.voice.enrollment == .enrolled(micCount: 3, hasTemporaryShift: false) }
        #expect(await rig.savedMicrophones() == ["built-in", "first-mic", "second-mic"])
    }

    /// The engine reads the experiment's settings and microphone when a stream opens.
    @Test func theEngineReadsTheSettingsAsTheyAre() async throws {
        let directory = try TemporaryDirectory(), suite = try TemporaryDefaults()
        let rig = try VoiceRig(directory.url, suite.defaults, on: false)
        await eventually { rig.harness.app.runtime.state.engine == .ready }
        await rig.harness.dictate()
        await eventually { rig.harness.inserter.composed.count == 1 }
        #expect(rig.runtime.sessions.isEmpty, "Off, the engine's own stream is used")

        rig.harness.windows.main.labs.set(LabsVoiceIsolationState.experimentID, true)
        rig.harness.windows.main.labs.perform(.separateOverlaps(false))
        await eventually {
            let now = rig.voice.activation.withLock { $0 }
            return now.isEnabled && !now.separateOverlaps
        }
        await eventually { rig.runtime.counts.evictions == 1 }
        rig.harness.clock.advance(by: 5)
        await rig.harness.dictate()
        await eventually { rig.harness.inserter.composed.count == 2 }
        #expect(rig.runtime.sessions == [.init(micID: "built-in", separateOverlaps: false)])
    }

    @Test func theExperimentIsOffAndOverlapSeparationOnUntilChanged() throws {
        let suite = try TemporaryDefaults()
        let settings = SettingsStore(defaults: suite.defaults)
        #expect(!settings.onlyMyVoice)
        #expect(settings.separateOverlappingVoices)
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

private extension LabsVoiceIsolationState.Enrollment {
    var isRecording: Bool { if case .recording = self { true } else { false } }
}
