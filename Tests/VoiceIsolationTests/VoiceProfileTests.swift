import DictationCore
import Foundation
import Synchronization
import Testing
@testable import VoiceIsolation

struct FixedSegmenter: VoiceSegmenting {
    var result: SegmentationResult
    func segment(_ samples: [Float]) throws -> SegmentationResult { result }
}

/// Embeds with a closure and records the length of every buffer it was given.
final class ClosureEmbedder: SpeakerEmbedding {
    let embeddingDimension = VoiceSpace.dimension
    private let body: @Sendable ([Float]) -> [Float]
    private let lengths = Mutex<[Int]>([])

    init(_ body: @escaping @Sendable ([Float]) -> [Float]) { self.body = body }

    var calls: [Int] { lengths.withLock { $0 } }

    func embed(_ samples: [Float]) throws -> [Float] {
        lengths.withLock { $0.append(samples.count) }
        return body(samples)
    }
}

@Suite struct VoiceProfileTests {
    let now = ProfileFixtures.start
    let hours: TimeInterval = 3_600

    static func segmentation(speech: Double, overlap: Double = 0, speakers: Int = 1,
                             solo: [SpeechSpan] = [SpeechSpan(start: 8_000, end: 72_000)]) -> SegmentationResult {
        let tracks = (0..<speakers).map {
            SpeakerTrack(id: $0, allSpans: solo, soloSpans: solo, allSeconds: speech, soloSeconds: speech)
        }
        return SegmentationResult(sampleCount: 80_000, frameCount: 296, speakers: tracks, overlapSpans: [],
                                  overlapSeconds: overlap, speechSeconds: speech)
    }

    static func genuine(_ index: Int) -> [Float] { VoiceSpace.voice(cosineToUser: 0.9, otherAxis: 5 + index % 3) }

    // MARK: Enrollment

    @Test func enrollmentNeedsThreeSecondsOfOneVoice() throws {
        let profile = VoiceProfile(cohort: VoiceSpace.cohort)
        let embedder = ClosureEmbedder { _ in VoiceSpace.user }
        let samples = [Float](repeating: 0.1, count: 80_000)
        #expect(throws: VoiceIsolationError.enrollmentTooShort(speechSeconds: 2.9)) {
            try profile.enroll(samples: samples, micID: "builtin", segmenter: FixedSegmenter(result:
                Self.segmentation(speech: 2.9)), embedder: embedder, at: now)
        }
        #expect(throws: VoiceIsolationError.enrollmentNotSingleSpeaker(speakerCount: 2, overlapSeconds: 0)) {
            try profile.enroll(samples: samples, micID: "builtin", segmenter: FixedSegmenter(result:
                Self.segmentation(speech: 4, speakers: 2)), embedder: embedder, at: now)
        }
        #expect(throws: VoiceIsolationError.enrollmentNotSingleSpeaker(speakerCount: 1, overlapSeconds: 0.2)) {
            try profile.enroll(samples: samples, micID: "builtin", segmenter: FixedSegmenter(result:
                Self.segmentation(speech: 4, overlap: 0.2)), embedder: embedder, at: now)
        }
        #expect(!profile.isEnrolled)
        #expect(embedder.calls.isEmpty)
    }

    @Test func enrollmentEmbedsTheSoloSpeechAndStartsTheMicrophoneAtTheAnchor() throws {
        let profile = VoiceProfile(cohort: VoiceSpace.cohort, data: VoiceProfileData(
            anchor: VoiceSpace.tv, ephemeralShift: .init(embedding: VoiceSpace.tv, expiresAt: now)))
        let embedder = ClosureEmbedder { _ in VoiceSpace.user.map { $0 * 3 } }
        let solo = [SpeechSpan(start: 8_000, end: 40_000), SpeechSpan(start: 50_000, end: 72_000)]
        let data = try profile.enroll(samples: [Float](repeating: 0.1, count: 80_000), micID: "builtin",
                                      segmenter: FixedSegmenter(result: Self.segmentation(speech: 3.4, solo: solo)),
                                      embedder: embedder, at: now)
        #expect(embedder.calls == [54_000])
        #expect(data == VoiceProfileData(anchor: VoiceSpace.user,
                                         microphones: ["builtin": .init(embeddings: [VoiceSpace.user],
                                                                        prototype: VoiceSpace.user)]))
        #expect(profile.snapshot == data)
        #expect(profile.microphoneCount == 1)
        #expect(!profile.hasActiveEphemeral(at: now))
    }

    @Test func enrollmentWithLittleSoloSpeechEmbedsTheWholeClip() throws {
        let embedder = ClosureEmbedder { _ in VoiceSpace.user }
        let segmentation = Self.segmentation(speech: 3.2, solo: [SpeechSpan(start: 0, end: 16_000)])
        _ = try VoiceProfile().enroll(samples: [Float](repeating: 0.1, count: 80_000), micID: "builtin",
                                      segmenter: FixedSegmenter(result: segmentation), embedder: embedder, at: now)
        #expect(embedder.calls == [80_000])
    }

    // MARK: Scoring

    @Test func anUnenrolledProfileOrAnotherWidthPassesEverything() {
        for score in [VoiceProfile().score(embedding: VoiceSpace.tv, micID: "builtin", at: now),
                      ProfileFixtures.enrolled().score(embedding: [1, 0], micID: "builtin", at: now)] {
            #expect(score.z == 10 && score.cosine == 1)
        }
    }

    @Test func asNormIsSymmetricOverTheSixteenClosestCohortVoices() {
        // Prototype side: similarities [1, 0], μ 0.5, σ 0.5. Test side: [0.6, 0.8], μ 0.7, σ 0.1.
        let small = VoiceProfile(cohort: [[1, 0], [0, 1]], data: VoiceProfileData(anchor: [1, 0]))
        let score = small.score(embedding: [0.6, 0.8], micID: "builtin", at: now)
        #expect(abs(score.cosine - 0.6) < 1e-6)
        #expect(abs(score.z - 0.5 * ((0.6 - 0.5) / 0.5 + (0.6 - 0.7) / 0.1)) < 1e-5)
        // Sixteen copies of the anchor's direction outrank four others: σ floors at 0.04 and z is 0. Over all twenty
        // it would be 0.5.
        let cohort = [[Float]](repeating: [1, 0], count: 16) + [[Float]](repeating: [0, 1], count: 4)
        let topK = VoiceProfile(cohort: cohort, data: VoiceProfileData(anchor: [1, 0]))
        #expect(abs(topK.score(embedding: [1, 0], micID: "builtin", at: now).z) < 1e-5)
    }

    @Test func withoutACohortTheScoreIsTheCosineOverATenth() {
        let profile = VoiceProfile(data: VoiceProfileData(anchor: VoiceSpace.user))
        let score = profile.score(embedding: VoiceSpace.voice(cosineToUser: 0.3, otherAxis: 4), micID: "m", at: now)
        #expect(abs(score.z - 3) < 1e-5)
        profile.updateCohort(VoiceSpace.cohort)
        #expect(abs(profile.score(embedding: VoiceSpace.voice(cosineToUser: 0.3, otherAxis: 4), micID: "m", at: now).z
                    - 7.5) < 1e-5)
    }

    @Test func theClosestOfAnchorMicrophoneAndActiveShiftIsScored() {
        let profile = VoiceProfile(cohort: VoiceSpace.cohort, data: VoiceProfileData(
            anchor: VoiceSpace.user, microphones: ["airpods": .init(embeddings: [], prototype: VoiceSpace.axis(4))],
            ephemeralShift: .init(embedding: VoiceSpace.axis(5), expiresAt: now.addingTimeInterval(hours))))
        #expect(abs(profile.score(embedding: VoiceSpace.axis(4), micID: "airpods", at: now).z - 25) < 1e-4)
        #expect(abs(profile.score(embedding: VoiceSpace.axis(4), micID: "builtin", at: now).z) < 1e-4)
        #expect(abs(profile.score(embedding: VoiceSpace.axis(5), micID: "builtin", at: now).z - 25) < 1e-4)
        #expect(abs(profile.score(embedding: VoiceSpace.axis(5), micID: "builtin", at: now + 2 * hours).z) < 1e-4)
        #expect(profile.hasActiveEphemeral(at: now) && !profile.hasActiveEphemeral(at: now + 2 * hours))
    }

    @Test func theBestNormalizedScoreWinsNotTheClosestCosine() {
        // Sixteen cohort voices crowd the anchor (cosine 0.9) and none is near the microphone's prototype. The test
        // voice is closer to the anchor (0.8) than to the prototype (0.6), yet scores far higher against the latter:
        // against the anchor 0.5 × ((0.8 − 0.9) / 0.04 + (0.8 − 0.72) / 0.04) = −0.25, against the prototype
        // 0.5 × ((0.6 − 0) / 0.04 + (0.6 − 0.72) / 0.04) = 6.
        let cohort = [[Float]](repeating: [0.9, 0, (1 - 0.81 as Float).squareRoot()], count: 16)
        let profile = VoiceProfile(cohort: cohort, data: VoiceProfileData(
            anchor: [1, 0, 0], microphones: ["builtin": .init(embeddings: [], prototype: [0, 1, 0])]))
        let score = profile.score(embedding: [0.8, 0.6, 0], micID: "builtin", at: now)
        #expect(abs(score.z - 6) < 1e-3)
        #expect(abs(score.cosine - 0.6) < 1e-5)
        // On a microphone without a prototype only the anchor is left.
        #expect(abs(profile.score(embedding: [0.8, 0.6, 0], micID: "usb", at: now).z + 0.25) < 1e-3)
    }

    @Test func enrollmentRefusesAnEmptyEmbedding() {
        let profile = VoiceProfile(cohort: VoiceSpace.cohort)
        let embedder = ClosureEmbedder { _ in [Float](repeating: 0, count: VoiceSpace.dimension) }
        #expect(throws: VoiceIsolationError.self) {
            try profile.enroll(samples: [Float](repeating: 0.1, count: 80_000), micID: "builtin",
                               segmenter: FixedSegmenter(result: Self.segmentation(speech: 4)), embedder: embedder,
                               at: now)
        }
        #expect(!profile.isEnrolled)
    }

    @Test func theRejectFloorIsLowerForShortUtterances() {
        #expect(VoiceProfile().rejectFloor(shortUtterance: false) == 1.6)
        #expect(VoiceProfile().rejectFloor(shortUtterance: true) == 1.2)
    }

    // MARK: Learning

    @Test func aCleanGenuineDictationJoinsTheMicrophoneAndNeverTheAnchor() throws {
        let profile = ProfileFixtures.enrolled()
        #expect(profile.observe(embedding: Self.genuine(0).map { $0 * 2 }, isPureForAdaptation: true,
                                micID: "builtin", at: now))
        let data = try #require(profile.snapshot)
        #expect(data.anchor == VoiceSpace.user)
        let builtin = try #require(data.microphones["builtin"])
        #expect(builtin.embeddings.count == 2)
        #expect(close(builtin.embeddings[1], Self.genuine(0)))
        #expect(close(builtin.prototype, VoiceMath.l2Normalize(zip(VoiceSpace.user, Self.genuine(0)).map { $0 + $1 })))
        // A new microphone starts its own.
        #expect(profile.observe(embedding: Self.genuine(1), isPureForAdaptation: true, micID: "airpods", at: now))
        #expect(profile.microphoneCount == 2)
    }

    @Test func onlyPureStrongMatchesOfTheAnchorAreLearned() {
        let profile = ProfileFixtures.enrolled()
        let before = profile.snapshot
        #expect(!profile.observe(embedding: Self.genuine(0), isPureForAdaptation: false, micID: "builtin", at: now))
        #expect(!profile.observe(embedding: [Float](repeating: 0, count: 16), isPureForAdaptation: true,
                                 micID: "builtin", at: now))
        // z 2.0, under 2.2.
        #expect(!profile.observe(embedding: VoiceSpace.voice(cosineToUser: 0.08, otherAxis: 4),
                                 isPureForAdaptation: true, micID: "builtin", at: now))
        #expect(!VoiceProfile().observe(embedding: Self.genuine(0), isPureForAdaptation: true, micID: "b", at: now))
        #expect(profile.snapshot == before)
        // Without a cohort, z 4.5 but cosine 0.45, under 0.48.
        let cohortless = VoiceProfile(cohort: [], data: VoiceProfileData(anchor: VoiceSpace.user))
        #expect(!cohortless.observe(embedding: VoiceSpace.voice(cosineToUser: 0.45, otherAxis: 4),
                                    isPureForAdaptation: true, micID: "builtin", at: now))
    }

    @Test func aMicrophoneCannotDriftAwayFromTheAnchor() {
        // The microphone's prototype has wandered to axis 4. A voice right on it, but far from the anchor (z 1.25),
        // is not learned.
        let profile = VoiceProfile(cohort: VoiceSpace.cohort, data: VoiceProfileData(
            anchor: VoiceSpace.user, microphones: ["builtin": .init(embeddings: [], prototype: VoiceSpace.axis(4))]))
        #expect(!profile.observe(embedding: VoiceSpace.blend([(4, 0.9987), (0, 0.05)]), isPureForAdaptation: true,
                                 micID: "builtin", at: now))
    }

    @Test func eachMicrophoneKeepsItsSixteenLatestDictations() throws {
        let profile = ProfileFixtures.enrolled()
        let voices = (0..<20).map { VoiceSpace.voice(cosineToUser: 0.9 - Float($0) * 0.01, otherAxis: 5) }
        for voice in voices { #expect(profile.observe(embedding: voice, isPureForAdaptation: true, micID: "builtin",
                                                      at: now)) }
        let builtin = try #require(profile.snapshot?.microphones["builtin"])
        #expect(builtin.embeddings.count == 16)
        #expect(close(builtin.embeddings.flatMap { $0 }, voices.suffix(16).flatMap { $0 }))
    }

    // MARK: That Was Me

    @Test func thatWasMeHoldsAShiftForSeventyTwoHoursAndLeavesTheRestAlone() throws {
        let profile = ProfileFixtures.enrolled()
        let hoarse = VoiceSpace.axis(6)
        #expect(!profile.confirmThatWasMe(embedding: hoarse, isPureForRecovery: false, at: now))
        #expect(!VoiceProfile().confirmThatWasMe(embedding: hoarse, isPureForRecovery: true, at: now))
        #expect(profile.score(embedding: hoarse, micID: "builtin", at: now).z < 1.6)

        #expect(profile.confirmThatWasMe(embedding: hoarse.map { $0 * 4 }, isPureForRecovery: true, at: now))
        let data = try #require(profile.snapshot)
        #expect(data.ephemeralShift == .init(embedding: hoarse, expiresAt: now + 72 * hours))
        #expect(data.anchor == VoiceSpace.user)
        #expect(data.microphones == ProfileFixtures.enrolled().snapshot?.microphones)
        #expect(profile.score(embedding: hoarse, micID: "builtin", at: now + 71 * hours).z > 20)
        #expect(profile.score(embedding: hoarse, micID: "builtin", at: now + 73 * hours).z < 1.6)
    }

    @Test func aSimilarConfirmationBlendsSixtyFortyAndADifferentOneReplaces() throws {
        let profile = ProfileFixtures.enrolled()
        let first = VoiceSpace.axis(6), similar = VoiceSpace.blend([(6, 1), (7, 1)])
        _ = profile.confirmThatWasMe(embedding: first, isPureForRecovery: true, at: now)
        _ = profile.confirmThatWasMe(embedding: similar, isPureForRecovery: true, at: now + hours)
        let blended = VoiceMath.l2Normalize(zip(similar, first).map { 0.6 * $0 + 0.4 * $1 })
        let shift = try #require(profile.snapshot?.ephemeralShift)
        #expect(close(shift.embedding, blended))
        #expect(shift.expiresAt == now + 73 * hours)
        _ = profile.confirmThatWasMe(embedding: VoiceSpace.axis(5), isPureForRecovery: true, at: now + 2 * hours)
        #expect(profile.snapshot?.ephemeralShift?.embedding == VoiceSpace.axis(5))
        // An expired shift is replaced, not blended.
        _ = profile.confirmThatWasMe(embedding: VoiceSpace.blend([(5, 1), (7, 1)]), isPureForRecovery: true,
                                     at: now + 80 * hours)
        #expect(close(profile.snapshot?.ephemeralShift?.embedding ?? [], VoiceSpace.blend([(5, 1), (7, 1)])))
    }

    @Test func clearingForgettingAndReplacing() {
        let profile = ProfileFixtures.enrolled()
        _ = profile.confirmThatWasMe(embedding: VoiceSpace.axis(6), isPureForRecovery: true, at: now)
        profile.clearEphemeral()
        #expect(profile.snapshot?.ephemeralShift == nil)
        #expect(profile.score(embedding: VoiceSpace.axis(6), micID: "builtin", at: now).z < 1.6)
        profile.forgetAll()
        #expect(!profile.isEnrolled && profile.microphoneCount == 0)
        profile.replace(with: VoiceProfileData(anchor: VoiceSpace.tv))
        #expect(profile.microphoneCount == 1)
        #expect(profile.score(embedding: VoiceSpace.tv, micID: "builtin", at: now).z > 20)
    }
}

@Suite struct VoiceProfileStoreTests {
    static let profile = VoiceProfileData(
        anchor: VoiceSpace.user,
        microphones: ["builtin": .init(embeddings: [VoiceSpace.user], prototype: VoiceSpace.user)],
        ephemeralShift: .init(embedding: VoiceSpace.tv, expiresAt: ProfileFixtures.start))

    @Test func savesAnOwnerOnlyFileThatBackupsSkip() throws {
        let folder = TemporaryDirectory()
        let store = VoiceProfileStore(fileURL: folder.url.appendingPathComponent("profile/voice-profile.json"))
        #expect(store.load() == nil)
        try store.save(Self.profile)
        #expect(store.load() == Self.profile)
        let manager = FileManager.default
        let file = try manager.attributesOfItem(atPath: store.fileURL.path)
        let directory = try manager.attributesOfItem(atPath: store.fileURL.deletingLastPathComponent().path)
        #expect((file[.posixPermissions] as? NSNumber)?.intValue == 0o600)
        #expect((directory[.posixPermissions] as? NSNumber)?.intValue == 0o700)
        #expect(try store.fileURL.resourceValues(forKeys: [.isExcludedFromBackupKey]).isExcludedFromBackup == true)

        var next = Self.profile
        next.ephemeralShift = nil
        try store.save(next)
        #expect(store.load() == next)
        #expect(try manager.contentsOfDirectory(atPath: store.fileURL.deletingLastPathComponent().path)
                == ["voice-profile.json"])
    }

    @Test func anUnreadableOrOtherVersionFileLoadsAsNoProfile() throws {
        let folder = TemporaryDirectory()
        let store = VoiceProfileStore(fileURL: folder.url.appendingPathComponent("voice-profile.json"))
        try FileManager.default.createDirectory(at: folder.url, withIntermediateDirectories: true)
        try Data("{not json".utf8).write(to: store.fileURL)
        #expect(store.load() == nil)
        var future = Self.profile
        future.version = 2
        try JSONEncoder().encode(future).write(to: store.fileURL)
        #expect(store.load() == nil)
    }

    @Test func aProfileWithoutAnAnchorLoadsAsNoProfile() throws {
        let folder = TemporaryDirectory()
        let store = VoiceProfileStore(fileURL: folder.url.appendingPathComponent("voice-profile.json"))
        for anchor in [[], [Float](repeating: 0, count: VoiceSpace.dimension)] {
            var damaged = Self.profile
            damaged.anchor = anchor
            try store.save(damaged)
            #expect(store.load() == nil)
        }
    }

    @Test func deleteRemovesTheFileAndIsSafeWithoutOne() throws {
        let folder = TemporaryDirectory()
        let store = VoiceProfileStore(fileURL: folder.url.appendingPathComponent("voice-profile.json"))
        try store.delete()
        try store.save(Self.profile)
        try store.delete()
        #expect(!FileManager.default.fileExists(atPath: store.fileURL.path))
        #expect(store.load() == nil)
    }
}
