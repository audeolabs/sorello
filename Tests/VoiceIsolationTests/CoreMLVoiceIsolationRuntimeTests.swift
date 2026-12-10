import Dispatch
import Foundation
import Synchronization
import Testing
@testable import VoiceIsolation

/// The runtime without real models: folder resolution, failing open before anything has loaded, the cohort, and the
/// pinned download's verification. Empty `.mlmodelc` folders stand in for models, which Core ML then fails to load.
@Suite(.timeLimit(.minutes(1))) struct CoreMLVoiceIsolationRuntimeTests {
    static func placeModels(in directory: URL, overlap: Bool = false) throws {
        let names = ["pyannote_segmentation", "speaker_encoder"] + (overlap ? ["MossFormer2_SS_16K"] : [])
        for name in names {
            try FileManager.default.createDirectory(at: directory.appendingPathComponent("\(name).mlmodelc"),
                                                    withIntermediateDirectories: true)
        }
    }

    static func writeCohort(_ vectors: [[Float]], in directory: URL, extraBytes: Int = 0) throws {
        try Data(#"{"count":\#(vectors.count),"dimension":\#(vectors[0].count)}"#.utf8)
            .write(to: directory.appendingPathComponent("asnorm_cohort.json"))
        let floats = vectors.flatMap { $0 }
        try (floats.withUnsafeBufferPointer { Data(buffer: $0) } + Data(count: extraBytes))
            .write(to: directory.appendingPathComponent("asnorm_cohort.f32bin"))
    }

    @Test func withoutModelsNothingIsIsolated() async {
        let folder = TemporaryDirectory()
        let runtime = CoreMLVoiceIsolationRuntime(appModelsDirectory: folder.url, bundleResourcesDirectory: nil,
                                                  environment: [:])
        #expect(runtime.status == .modelsMissing(directory: folder.url))
        #expect(runtime.makeSession(micID: "builtin", separateOverlaps: true, profile: ProfileFixtures.enrolled())
                == nil)
        let prepared = await runtime.prepareModels()
        #expect(prepared.segmenter == nil && prepared.embedder == nil)
    }

    @Test func theModelsAreLookedForInOrder() throws {
        let app = TemporaryDirectory(), pinned = TemporaryDirectory(), bundle = TemporaryDirectory()
        let bundled = bundle.url.appendingPathComponent("VoiceIsolationModels", isDirectory: true)
        try Self.placeModels(in: bundled, overlap: true)
        func runtime(_ environment: [String: String] = [:]) -> CoreMLVoiceIsolationRuntime {
            CoreMLVoiceIsolationRuntime(appModelsDirectory: app.url, bundleResourcesDirectory: bundle.url,
                                        environment: environment, quickPinnedDirectory: { pinned.url })
        }
        #expect(runtime().modelsDirectory == bundled)
        #expect(runtime().status == .ready(overlapAvailable: true))
        try Self.placeModels(in: app.url)
        #expect(runtime().modelsDirectory == app.url)
        #expect(runtime().status == .ready(overlapAvailable: false))
        try Self.placeModels(in: pinned.url)
        #expect(runtime().modelsDirectory == pinned.url)
        // An override is taken at its word, so a developer sees what is missing there.
        let override = TemporaryDirectory()
        try FileManager.default.createDirectory(at: override.url, withIntermediateDirectories: true)
        let overridden = runtime(["SORELLO_VOICE_ISOLATION_DIR": override.url.path])
        #expect(overridden.status == .modelsMissing(directory: overridden.modelsDirectory))
        #expect(overridden.modelsDirectory.standardizedFileURL == override.url.standardizedFileURL)
    }

    @Test func sessionsFailOpenUntilTheModelsLoadAndAFailedLoadIsReported() async throws {
        let folder = TemporaryDirectory()
        try Self.placeModels(in: folder.url)
        let runtime = CoreMLVoiceIsolationRuntime(appModelsDirectory: folder.url, bundleResourcesDirectory: nil,
                                                  environment: [:])
        #expect(runtime.status == .ready(overlapAvailable: false))
        #expect(runtime.makeSession(micID: "builtin", separateOverlaps: false, profile: ProfileFixtures.enrolled())
                == nil)
        let prepared = await runtime.prepareModels()
        #expect(prepared.segmenter == nil && prepared.embedder == nil)
        guard case .failed = runtime.status else {
            Issue.record("expected a failed load, got \(runtime.status)")
            return
        }
        runtime.reload()
        #expect(runtime.status == .ready(overlapAvailable: false))
        _ = await runtime.prepareModels()
    }

    @Test func theCohortIsReadOffTheCallersThreadAndReported() async throws {
        let folder = TemporaryDirectory()
        try Self.placeModels(in: folder.url)
        try Self.writeCohort([[3, 0], [0, 2]], in: folder.url)
        let reported = Mutex<[[[Float]]]>([])
        let runtime = CoreMLVoiceIsolationRuntime(
            appModelsDirectory: folder.url, bundleResourcesDirectory: nil, environment: [:],
            onCohortReloaded: { cohort in reported.withLock { $0.append(cohort) } })
        #expect(runtime.cohort.isEmpty)
        _ = await runtime.prepareModels()
        #expect(runtime.cohort == [[1, 0], [0, 1]])
        #expect(reported.withLock { $0 } == [[[1, 0], [0, 1]]])
    }

    @Test func aMalformedCohortFailsTheLoad() async throws {
        let folder = TemporaryDirectory()
        try Self.placeModels(in: folder.url)
        try Self.writeCohort([[1, 0], [0, 1]], in: folder.url, extraBytes: 4)
        let reported = Mutex(0)
        let runtime = CoreMLVoiceIsolationRuntime(appModelsDirectory: folder.url, bundleResourcesDirectory: nil,
                                                  environment: [:],
                                                  onCohortReloaded: { _ in reported.withLock { $0 += 1 } })
        _ = await runtime.prepareModels()
        guard case .failed = runtime.status else {
            Issue.record("expected a failed load, got \(runtime.status)")
            return
        }
        #expect(reported.withLock { $0 } == 0)
    }

    @Test func aPinnedDownloadIsVerifiedInTheBackgroundAndACorruptOneIsReportedOnce() async throws {
        let app = TemporaryDirectory(), pinned = TemporaryDirectory()
        try Self.placeModels(in: pinned.url, overlap: true)
        try Self.writeCohort([[1, 0]], in: pinned.url)
        let verifying = DispatchSemaphore(value: 0)
        let events = Mutex<[String]>([])
        let runtime = CoreMLVoiceIsolationRuntime(
            appModelsDirectory: app.url, bundleResourcesDirectory: nil, environment: [:],
            quickPinnedDirectory: { pinned.url },
            verifyPinnedDirectory: {
                verifying.wait()
                events.withLock { $0.append("verify") }
                return nil
            },
            onCohortReloaded: { _ in events.withLock { $0.append("cohort") } },
            onPinnedBundleCorrupt: { events.withLock { $0.append("corrupt") } })
        #expect(runtime.status == .ready(overlapAvailable: true))
        // Neither reloading nor opening a session waits for the hashing.
        runtime.reload()
        #expect(runtime.makeSession(micID: "builtin", separateOverlaps: true, profile: ProfileFixtures.enrolled())
                == nil)
        #expect(runtime.status == .ready(overlapAvailable: true))
        #expect(events.withLock { $0 }.isEmpty)
        verifying.signal()
        _ = await runtime.prepareModels()
        #expect(runtime.status == .modelsMissing(directory: app.url))
        #expect(events.withLock { $0 } == ["verify", "corrupt"])
        _ = await runtime.prepareModels()
        #expect(events.withLock { $0 } == ["verify", "corrupt"])
    }

    @Test func aVerifiedPinnedDownloadIsLoaded() async throws {
        let app = TemporaryDirectory(), pinned = TemporaryDirectory()
        try Self.placeModels(in: pinned.url)
        let corrupt = Mutex(false)
        let runtime = CoreMLVoiceIsolationRuntime(
            appModelsDirectory: app.url, bundleResourcesDirectory: nil, environment: [:],
            quickPinnedDirectory: { pinned.url }, verifyPinnedDirectory: { pinned.url },
            onPinnedBundleCorrupt: { corrupt.withLock { $0 = true } })
        _ = await runtime.prepareModels()
        // The placeholder models then fail to load: a load failure, not a corrupt download.
        guard case .failed = runtime.status else {
            Issue.record("expected a failed load, got \(runtime.status)")
            return
        }
        #expect(!corrupt.withLock { $0 })
    }

    /// A verifier that announces each call on `started` and waits for a `release` before answering `answer`.
    final class HeldVerifier: Sendable {
        let started: AsyncStream<Void>
        private let start: AsyncStream<Void>.Continuation
        private let gate = DispatchSemaphore(value: 0)
        private let count = Mutex(0)
        private let answer: URL?

        init(answer: URL?) {
            self.answer = answer
            (started, start) = AsyncStream.makeStream()
        }

        var calls: Int { count.withLock { $0 } }
        func release() { gate.signal() }

        func verify() -> URL? {
            start.yield()
            gate.wait()
            count.withLock { $0 += 1 }
            return answer
        }
    }

    @Test func prepareModelsWaitsThroughAReloadForTheFreshLoad() async throws {
        let app = TemporaryDirectory(), pinned = TemporaryDirectory()
        try Self.placeModels(in: pinned.url)
        let verifier = HeldVerifier(answer: pinned.url)
        let runtime = CoreMLVoiceIsolationRuntime(
            appModelsDirectory: app.url, bundleResourcesDirectory: nil, environment: [:],
            quickPinnedDirectory: { pinned.url }, verifyPinnedDirectory: { verifier.verify() })
        let returned = Mutex(false)
        let preparing = Task {
            let prepared = await runtime.prepareModels()
            returned.withLock { $0 = true }
            return prepared
        }
        var started = verifier.started.makeAsyncIterator()
        _ = await started.next()
        runtime.reload()
        verifier.release()
        // The replaced load ends; the fresh one is verifying, and the caller is still waiting for it.
        _ = await started.next()
        try await Task.sleep(for: .milliseconds(50))
        #expect(!returned.withLock { $0 })
        verifier.release()
        let prepared = await preparing.value
        #expect(prepared.segmenter == nil && prepared.embedder == nil)
        guard case .failed = runtime.status else {
            Issue.record("expected the fresh load to have failed, got \(runtime.status)")
            return
        }
        #expect(verifier.calls == 2)
    }

    @Test func aTamperedPinnedDownloadFallsBackToTheAppsFolder() async throws {
        let app = TemporaryDirectory(), pinned = TemporaryDirectory()
        try Self.placeModels(in: pinned.url)
        try Self.writeCohort([[1, 0]], in: pinned.url)
        let corrupt = Mutex(0)
        let runtime = CoreMLVoiceIsolationRuntime(
            appModelsDirectory: app.url, bundleResourcesDirectory: nil, environment: [:],
            quickPinnedDirectory: { pinned.url }, verifyPinnedDirectory: { nil },
            onPinnedBundleCorrupt: { corrupt.withLock { $0 += 1 } })
        #expect(runtime.modelsDirectory == pinned.url)
        _ = await runtime.prepareModels()
        #expect(runtime.modelsDirectory == app.url)
        #expect(runtime.status == .modelsMissing(directory: app.url))
        #expect(runtime.cohort.isEmpty)
        #expect(corrupt.withLock { $0 } == 1)
    }

    @Test func aPinnedDownloadMissingAModelIsVerifiedAndReported() async throws {
        let app = TemporaryDirectory(), pinned = TemporaryDirectory()
        try FileManager.default.createDirectory(at: pinned.url, withIntermediateDirectories: true)
        let events = Mutex<[String]>([])
        let runtime = CoreMLVoiceIsolationRuntime(
            appModelsDirectory: app.url, bundleResourcesDirectory: nil, environment: [:],
            quickPinnedDirectory: { pinned.url },
            verifyPinnedDirectory: {
                events.withLock { $0.append("verify") }
                return nil
            },
            onPinnedBundleCorrupt: { events.withLock { $0.append("corrupt") } })
        #expect(runtime.status == .modelsMissing(directory: app.url))
        #expect(events.withLock { $0 }.isEmpty)
        _ = await runtime.prepareModels()
        #expect(events.withLock { $0 } == ["verify", "corrupt"])
        #expect(runtime.status == .modelsMissing(directory: app.url))
        _ = await runtime.prepareModels()
        #expect(events.withLock { $0 } == ["verify", "corrupt"])
    }

    @Test func evictingTheSeparatorStopsAWarmUpUnderWay() async throws {
        let app = TemporaryDirectory(), pinned = TemporaryDirectory()
        try Self.placeModels(in: pinned.url, overlap: true)
        let verifier = HeldVerifier(answer: pinned.url)
        let runtime = CoreMLVoiceIsolationRuntime(
            appModelsDirectory: app.url, bundleResourcesDirectory: nil, environment: [:],
            quickPinnedDirectory: { pinned.url }, verifyPinnedDirectory: { verifier.verify() })
        runtime.warmOverlapSeparatorInBackground()
        var started = verifier.started.makeAsyncIterator()
        _ = await started.next()
        #expect(runtime.isWarmingOverlapSeparator)
        await runtime.evictOverlapSeparatorNow()
        #expect(!runtime.isWarmingOverlapSeparator)
        // A reload stops one too.
        runtime.warmOverlapSeparatorInBackground()
        #expect(runtime.isWarmingOverlapSeparator)
        runtime.reload()
        #expect(!runtime.isWarmingOverlapSeparator)
        verifier.release()
        _ = await started.next()
        verifier.release()
        _ = await runtime.prepareModels()
    }

    @Test func aCohortDroppedByAReloadIsReportedEmpty() async throws {
        let folder = TemporaryDirectory()
        try Self.placeModels(in: folder.url)
        try Self.writeCohort([[1, 0]], in: folder.url)
        let reported = Mutex<[[[Float]]]>([])
        let runtime = CoreMLVoiceIsolationRuntime(
            appModelsDirectory: folder.url, bundleResourcesDirectory: nil, environment: [:],
            onCohortReloaded: { cohort in reported.withLock { $0.append(cohort) } })
        _ = await runtime.prepareModels()
        #expect(reported.withLock { $0 } == [[[1, 0]]])
        try FileManager.default.removeItem(at: folder.url.appendingPathComponent("speaker_encoder.mlmodelc"))
        runtime.reload()
        #expect(runtime.status == .modelsMissing(directory: folder.url))
        #expect(runtime.cohort.isEmpty)
        #expect(reported.withLock { $0 } == [[[1, 0]], []])
    }

    @Test(arguments: [(Int.max / 2, 4), (Int.max / 8, 2)])
    func aCohortHeaderTooLargeToAddressIsRefused(count: Int, dimension: Int) throws {
        let folder = TemporaryDirectory()
        try FileManager.default.createDirectory(at: folder.url, withIntermediateDirectories: true)
        try Data(#"{"count":\#(count),"dimension":\#(dimension)}"#.utf8)
            .write(to: folder.url.appendingPathComponent("asnorm_cohort.json"))
        try Data(count: 16).write(to: folder.url.appendingPathComponent("asnorm_cohort.f32bin"))
        let error = #expect(throws: VoiceIsolationError.self) { try loadASNormCohort(from: folder.url) }
        guard case .inferenceFailed = error else {
            Issue.record("expected inferenceFailed, got \(String(describing: error))")
            return
        }
    }
}
