import DictationCore
import Foundation
import Synchronization

// Temporary compiling stubs replaced by the VoiceIsolation implementation workstream so SorelloApp can develop in parallel.

public final class VoiceProfile: Sendable {
    private let data: Mutex<VoiceProfileData?>

    public init(cohort: [[Float]] = [], data: VoiceProfileData? = nil) {
        self.data = Mutex(data)
    }

    public func updateCohort(_ cohort: [[Float]]) {}
    public var snapshot: VoiceProfileData? { data.withLock { $0 } }
    public var isEnrolled: Bool { snapshot != nil }
    public var microphoneCount: Int { max(snapshot == nil ? 0 : 1, snapshot?.microphones.count ?? 0) }
    public func hasActiveEphemeral(at now: Date) -> Bool { snapshot?.ephemeralShift?.isActive(at: now) ?? false }

    public func enroll(samples: [Float], micID: String, segmenter: any VoiceSegmenting,
                       embedder: any SpeakerEmbedding, at now: Date) throws -> VoiceProfileData {
        let seg = try segmenter.segment(samples)
        guard seg.speechSeconds >= 3.0 else { throw VoiceIsolationError.enrollmentTooShort(speechSeconds: seg.speechSeconds) }
        guard seg.speakers.count == 1, seg.overlapSeconds <= 0.10 else {
            throw VoiceIsolationError.enrollmentNotSingleSpeaker(speakerCount: seg.speakers.count,
                                                                 overlapSeconds: seg.overlapSeconds)
        }
        let anchor = try embedder.embed(samples)
        let profile = VoiceProfileData(anchor: anchor, microphones: [micID: .init(embeddings: [anchor], prototype: anchor)])
        data.withLock { $0 = profile }
        return profile
    }

    public func score(embedding: [Float], micID: String, at now: Date) -> (z: Float, cosine: Float) { (10, 1) }
    public func rejectFloor(shortUtterance: Bool) -> Float { shortUtterance ? 1.2 : 1.6 }

    @discardableResult
    public func observe(embedding: [Float], isPureForAdaptation: Bool, micID: String, at now: Date) -> Bool {
        guard isPureForAdaptation else { return false }
        return data.withLock { current in
            guard var profile = current else { return false }
            var sub = profile.microphones[micID] ?? .init()
            sub.embeddings.append(embedding)
            sub.prototype = embedding
            profile.microphones[micID] = sub
            current = profile
            return true
        }
    }

    @discardableResult
    public func confirmThatWasMe(embedding: [Float], isPureForRecovery: Bool, at now: Date) -> Bool {
        guard isPureForRecovery else { return false }
        return data.withLock { current in
            guard var profile = current else { return false }
            profile.ephemeralShift = .init(embedding: embedding, expiresAt: now.addingTimeInterval(72 * 3600))
            current = profile
            return true
        }
    }

    public func clearEphemeral() { data.withLock { $0?.ephemeralShift = nil } }
    public func forgetAll() { data.withLock { $0 = nil } }
    public func replace(with next: VoiceProfileData?) { data.withLock { $0 = next } }
}

public struct VoiceProfileStore: Sendable {
    public let fileURL: URL

    public init(fileURL: URL) { self.fileURL = fileURL }

    public func load() -> VoiceProfileData? {
        guard let bytes = try? Data(contentsOf: fileURL) else { return nil }
        return try? JSONDecoder().decode(VoiceProfileData.self, from: bytes)
    }

    public func save(_ profile: VoiceProfileData) throws {
        try FileManager.default.createDirectory(at: fileURL.deletingLastPathComponent(), withIntermediateDirectories: true)
        try JSONEncoder().encode(profile).write(to: fileURL, options: .atomic)
    }

    public func delete() throws {
        if FileManager.default.fileExists(atPath: fileURL.path) {
            try FileManager.default.removeItem(at: fileURL)
        }
    }
}

public final class VoiceIsolatingSpeechEngine: SpeechTranscribing {
    private let inner: any SpeechTranscribing

    public init(inner: any SpeechTranscribing, activation: @escaping @Sendable () -> VoiceIsolationActivation,
                sessionFactory: @escaping @Sendable (String, Bool) -> (any VoiceIsolationChunkSession)?,
                onReport: @escaping @Sendable (VoiceIsolationReport) -> Void) {
        self.inner = inner
    }

    public func prepare() async { await inner.prepare() }
    public func readiness() -> AsyncStream<EngineReadiness> { inner.readiness() }
    public func openStream(_ options: SpeechStreamOptions) -> any SpeechStreaming { inner.openStream(options) }
}

public final class CoreMLVoiceIsolationRuntime: VoiceIsolationRuntimeProviding, Sendable {
    public let status: VoiceIsolationBundleStatus
    public let modelsDirectory: URL
    public let cohort: [[Float]] = []

    public init(appModelsDirectory: URL, bundleResourcesDirectory: URL? = Bundle.main.resourceURL,
                environment: [String: String] = ProcessInfo.processInfo.environment,
                quickPinnedDirectory: (@Sendable () -> URL?)? = nil,
                verifyPinnedDirectory: (@Sendable () -> URL?)? = nil,
                onCohortReloaded: (@Sendable ([[Float]]) -> Void)? = nil,
                onPinnedBundleCorrupt: (@Sendable () -> Void)? = nil) {
        self.modelsDirectory = appModelsDirectory
        self.status = .modelsMissing(directory: appModelsDirectory)
    }

    public func reload() {}
    public func prepareModels() async -> (segmenter: (any VoiceSegmenting)?, embedder: (any SpeakerEmbedding)?) { (nil, nil) }
    public func makeSession(micID: String, separateOverlaps: Bool, profile: VoiceProfile) -> (any VoiceIsolationChunkSession)? { nil }
}
