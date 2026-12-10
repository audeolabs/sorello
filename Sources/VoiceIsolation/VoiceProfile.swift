import Accelerate
import DictationCore
import Foundation
import Synchronization

/// The enrolled user's voice. The Day-0 `anchor` never changes after enrollment; each microphone learns a prototype
/// from up to 16 clean dictations that match the anchor; a "That Was Me" confirmation becomes a 72-hour ephemeral
/// shift (a cold, a hoarse morning) that time undoes. Scores are AS-Norm z-scores against an impostor cohort.
public final class VoiceProfile: Sendable {
    static let enrollmentMinimumSpeech = 3.0
    static let enrollmentMaximumOverlap = 0.10
    static let cohortTopK = 16
    static let sigmaFloor: Float = 0.04
    /// The statistics used without a cohort: the score becomes the cosine over 0.1.
    static let emptyCohortStats = Stats(mean: 0, std: 0.1)
    static let ringCapacity = 16
    static let admitZ: Float = 2.2
    static let admitCosine: Float = 0.48
    static let blendMinimumCosine: Float = 0.45
    static let ephemeralLifetime: TimeInterval = 72 * 3600
    /// What anything scores before enrollment, or in another embedding width: a pass, so nothing is filtered.
    static let unenrolledScore: (z: Float, cosine: Float) = (10, 1)

    struct Stats: Equatable {
        var mean: Float
        var std: Float
    }

    private struct State {
        var cohort: [[Float]]
        var data: VoiceProfileData?
        /// The cohort statistics of every prototype in `data`, kept as `data` and `cohort` change.
        var prototypeStats: [[Float]: Stats] = [:]

        init(cohort: [[Float]], data: VoiceProfileData?) {
            self.cohort = cohort
            self.data = data
            refreshStats()
        }

        mutating func refreshStats() {
            let prototypes = (data.map { [$0.anchor] + $0.microphones.values.map(\.prototype) } ?? [])
                + (data?.ephemeralShift.map { [$0.embedding] } ?? [])
            prototypeStats = Dictionary(prototypes.map { ($0, VoiceProfile.cohortStats($0, cohort: cohort)) },
                                        uniquingKeysWith: { first, _ in first })
        }
    }

    private let state: Mutex<State>

    public init(cohort: [[Float]] = [], data: VoiceProfileData? = nil) {
        state = Mutex(State(cohort: cohort.map(VoiceMath.l2Normalize), data: data))
    }

    /// Replaces the AS-Norm cohort, for example once the model folder has loaded.
    public func updateCohort(_ cohort: [[Float]]) {
        let normalized = cohort.map(VoiceMath.l2Normalize)
        state.withLock { $0 = State(cohort: normalized, data: $0.data) }
    }

    public var snapshot: VoiceProfileData? { state.withLock { $0.data } }
    public var isEnrolled: Bool { snapshot != nil }
    public var microphoneCount: Int { snapshot.map { max(1, $0.microphones.count) } ?? 0 }
    public func hasActiveEphemeral(at now: Date) -> Bool { snapshot?.ephemeralShift?.isActive(at: now) ?? false }

    /// Enrolls from a clean single-speaker clip with at least 3 s of speech, replacing any earlier profile. The
    /// anchor is the embedding of the speaker's solo speech, silence left out.
    public func enroll(samples: [Float], micID: String, segmenter: any VoiceSegmenting,
                       embedder: any SpeakerEmbedding, at now: Date) throws -> VoiceProfileData {
        let segmentation = try segmenter.segment(samples)
        guard segmentation.speechSeconds >= Self.enrollmentMinimumSpeech else {
            throw VoiceIsolationError.enrollmentTooShort(speechSeconds: segmentation.speechSeconds)
        }
        guard segmentation.speakers.count == 1, segmentation.overlapSeconds <= Self.enrollmentMaximumOverlap else {
            throw VoiceIsolationError.enrollmentNotSingleSpeaker(speakerCount: segmentation.speakers.count,
                                                                 overlapSeconds: segmentation.overlapSeconds)
        }
        var speech: [Float] = []
        for span in segmentation.speakers[0].soloSpans { speech += samples.clamped(to: span) }
        // Too little solo speech to embed on its own (1.5 s): the whole clip is the better estimate.
        let anchor = VoiceMath.l2Normalize(try embedder.embed(speech.count >= 24_000 ? speech : samples))
        guard anchor.contains(where: { $0 != 0 }) else {
            throw VoiceIsolationError.inferenceFailed("The speaker embedding is empty.")
        }
        let data = VoiceProfileData(anchor: anchor,
                                    microphones: [micID: .init(embeddings: [anchor], prototype: anchor)])
        state.withLock { $0 = State(cohort: $0.cohort, data: data) }
        return data
    }

    /// The best AS-Norm score of `embedding` against the anchor, `micID`'s prototype and an active ephemeral shift,
    /// and that prototype's cosine. The arithmetic runs outside the lock, so a reader never waits on another's.
    public func score(embedding: [Float], micID: String, at now: Date) -> (z: Float, cosine: Float) {
        let test = VoiceMath.l2Normalize(embedding)
        let (prototypes, cohort) = state.withLock { state in
            (Self.prototypes(for: test, micID: micID, at: now, in: state), state.cohort)
        }
        return Self.best(test, prototypes: prototypes, cohort: cohort)
    }

    /// Below this z a turn is someone else's.
    public func rejectFloor(shortUtterance: Bool) -> Float { shortUtterance ? 1.2 : 1.6 }

    /// Learns from a settled dictation when it was one clean voice that clearly matches the profile and the anchor,
    /// so the prototype cannot drift away from the enrolled voice. Returns whether the profile changed.
    @discardableResult
    public func observe(embedding: [Float], isPureForAdaptation: Bool, micID: String, at now: Date) -> Bool {
        let test = VoiceMath.l2Normalize(embedding)
        guard isPureForAdaptation, test.contains(where: { $0 != 0 }) else { return false }
        return state.withLock { state in
            guard let data = state.data, data.anchor.count == test.count else { return false }
            let testSide = Self.cohortStats(test, cohort: state.cohort)
            let best = Self.best(test, prototypes: Self.prototypes(for: test, micID: micID, at: now, in: state),
                                 cohort: state.cohort, testSide: testSide)
            let anchorSide = state.prototypeStats[data.anchor] ?? Self.cohortStats(data.anchor, cohort: state.cohort)
            let anchor = Self.asNorm(test, data.anchor, prototypeSide: anchorSide, testSide: testSide)
            guard best.z >= Self.admitZ, best.cosine >= Self.admitCosine, anchor.z >= Self.admitZ else { return false }
            var sub = data.microphones[micID] ?? .init()
            sub.embeddings = Array((sub.embeddings + [test]).suffix(Self.ringCapacity))
            sub.prototype = VoiceMath.l2Normalize(VoiceMath.mean(sub.embeddings))
            state.data?.microphones[micID] = sub
            state.refreshStats()
            return true
        }
    }

    /// The user says a suppressed dictation was theirs: a clean clip becomes, or is blended into, the 72-hour
    /// ephemeral shift. The anchor and the microphones' prototypes are never touched, so a mistaken tap expires.
    @discardableResult
    public func confirmThatWasMe(embedding: [Float], isPureForRecovery: Bool, at now: Date) -> Bool {
        let test = VoiceMath.l2Normalize(embedding)
        guard isPureForRecovery, test.contains(where: { $0 != 0 }) else { return false }
        return state.withLock { state in
            guard let data = state.data, data.anchor.count == test.count else { return false }
            var shift = test
            if let current = data.ephemeralShift, current.isActive(at: now), current.embedding.count == test.count,
               VoiceMath.dot(test, current.embedding) >= Self.blendMinimumCosine {
                shift = VoiceMath.l2Normalize(zip(test, current.embedding).map { 0.6 * $0 + 0.4 * $1 })
            }
            state.data?.ephemeralShift = .init(embedding: shift,
                                               expiresAt: now.addingTimeInterval(Self.ephemeralLifetime))
            state.refreshStats()
            return true
        }
    }

    public func clearEphemeral() { mutate { $0?.ephemeralShift = nil } }
    public func forgetAll() { mutate { $0 = nil } }
    public func replace(with next: VoiceProfileData?) { mutate { $0 = next } }

    private func mutate(_ change: (inout VoiceProfileData?) -> Void) {
        state.withLock { state in
            change(&state.data)
            state.refreshStats()
        }
    }

    /// The prototypes `test` is scored against, with their cohort statistics; nil before enrollment or in another
    /// embedding width.
    private static func prototypes(for test: [Float], micID: String, at now: Date,
                                   in state: State) -> [(vector: [Float], stats: Stats?)]? {
        guard let data = state.data, data.anchor.count == test.count else { return nil }
        var prototypes = [data.anchor]
        if let prototype = data.microphones[micID]?.prototype { prototypes.append(prototype) }
        if let shift = data.ephemeralShift, shift.isActive(at: now) { prototypes.append(shift.embedding) }
        return prototypes.filter { $0.count == test.count }.map { ($0, state.prototypeStats[$0]) }
    }

    /// The highest AS-Norm score over `prototypes`, the test side's cohort statistics computed once.
    private static func best(_ test: [Float], prototypes: [(vector: [Float], stats: Stats?)]?, cohort: [[Float]],
                             testSide: Stats? = nil) -> (z: Float, cosine: Float) {
        guard let prototypes, !prototypes.isEmpty else { return unenrolledScore }
        let testSide = testSide ?? cohortStats(test, cohort: cohort)
        return prototypes.map {
            asNorm(test, $0.vector, prototypeSide: $0.stats ?? cohortStats($0.vector, cohort: cohort),
                   testSide: testSide)
        }.max { $0.z < $1.z } ?? unenrolledScore
    }

    /// The symmetric normalized score `0.5 × ((raw − μp)/σp + (raw − μt)/σt)` and the raw cosine.
    static func asNorm(_ test: [Float], _ prototype: [Float], prototypeSide: Stats,
                       testSide: Stats) -> (z: Float, cosine: Float) {
        let raw = VoiceMath.dot(test, prototype)
        let z = 0.5 * ((raw - prototypeSide.mean) / prototypeSide.std + (raw - testSide.mean) / testSide.std)
        return (z.isFinite ? z : 0, raw)
    }

    /// Mean and floored population standard deviation of the 16 highest cohort similarities of `embedding`.
    /// Cohort entries of another width are ignored.
    static func cohortStats(_ embedding: [Float], cohort: [[Float]]) -> Stats {
        let similarities = cohort.filter { $0.count == embedding.count }.map { VoiceMath.dot($0, embedding) }
        guard !embedding.isEmpty, !similarities.isEmpty else { return emptyCohortStats }
        let top = similarities.sorted(by: >).prefix(cohortTopK)
        let mean = top.reduce(0, +) / Float(top.count)
        let std = (top.reduce(0) { $0 + ($1 - mean) * ($1 - mean) } / Float(top.count)).squareRoot()
        guard mean.isFinite, std.isFinite else { return emptyCohortStats }
        return Stats(mean: mean, std: max(std, sigmaFloor))
    }
}

/// Keeps the voice profile in one local JSON file only the user can read, which backups skip and every save replaces
/// whole and atomically.
public struct VoiceProfileStore: Sendable {
    public let fileURL: URL

    public init(fileURL: URL) { self.fileURL = fileURL }

    /// The stored profile; nil when there is none, it is not this version's, or its anchor is empty or all zeros.
    public func load() -> VoiceProfileData? {
        guard let bytes = try? Data(contentsOf: fileURL),
              let profile = try? JSONDecoder().decode(VoiceProfileData.self, from: bytes),
              profile.version == VoiceProfileData.currentVersion,
              profile.anchor.contains(where: { $0 != 0 }) else { return nil }
        return profile
    }

    public func save(_ profile: VoiceProfileData) throws {
        let manager = FileManager.default
        let directory = fileURL.deletingLastPathComponent()
        try manager.createDirectory(at: directory, withIntermediateDirectories: true,
                                    attributes: [.posixPermissions: 0o700])
        let encoder = JSONEncoder()
        encoder.outputFormatting = .sortedKeys
        let temporary = directory.appendingPathComponent(".\(fileURL.lastPathComponent).\(UUID().uuidString).tmp")
        guard manager.createFile(atPath: temporary.path, contents: try encoder.encode(profile),
                                 attributes: [.posixPermissions: 0o600]) else { throw CocoaError(.fileWriteUnknown) }
        do {
            var excluded = URLResourceValues()
            excluded.isExcludedFromBackup = true
            var staged = temporary
            try staged.setResourceValues(excluded)
            guard rename(temporary.path, fileURL.path) == 0 else { throw CocoaError(.fileWriteUnknown) }
        } catch {
            try? manager.removeItem(at: temporary)
            throw error
        }
    }

    public func delete() throws {
        guard FileManager.default.fileExists(atPath: fileURL.path) else { return }
        try FileManager.default.removeItem(at: fileURL)
    }
}

/// Vector helpers shared by scoring and isolation.
enum VoiceMath {
    /// `vector` at unit length; a zero or non-finite vector becomes all zeros.
    static func l2Normalize(_ vector: [Float]) -> [Float] {
        guard !vector.isEmpty else { return vector }
        let norm = vDSP.sumOfSquares(vector).squareRoot()
        return norm > 1e-9 && norm.isFinite ? vDSP.divide(vector, norm) : [Float](repeating: 0, count: vector.count)
    }

    /// The dot product, or 0 when the lengths differ.
    static func dot(_ a: [Float], _ b: [Float]) -> Float { a.count == b.count && !a.isEmpty ? vDSP.dot(a, b) : 0 }

    static func mean(_ vectors: [[Float]]) -> [Float] {
        guard let first = vectors.first else { return [] }
        let sum = vectors.dropFirst().reduce(first) { $1.count == $0.count ? vDSP.add($0, $1) : $0 }
        return vDSP.divide(sum, Float(vectors.count))
    }
}
