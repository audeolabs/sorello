import DictationCore
import Foundation
import Synchronization
@testable import VoiceIsolation

/// A synthetic embedding space. Speakers live on axes 0...7 and the AS-Norm cohort on axes 8...15, so every cohort
/// similarity of a speaker vector is 0, every cohort standard deviation is floored at 0.04, and the score of two
/// speaker vectors is exactly `25 × cosine`.
enum VoiceSpace {
    static let dimension = 16
    static let cohort = (8..<16).map { axis($0) }

    static func axis(_ index: Int) -> [Float] {
        var vector = [Float](repeating: 0, count: dimension)
        vector[index] = 1
        return vector
    }

    /// The unit-length sum of `weight × axis` terms.
    static func blend(_ terms: [(axis: Int, weight: Float)]) -> [Float] {
        var vector = [Float](repeating: 0, count: dimension)
        for term in terms { vector[term.axis] += term.weight }
        let norm = vector.reduce(0) { $0 + $1 * $1 }.squareRoot()
        return vector.map { $0 / norm }
    }

    /// A unit vector whose cosine with the user (axis 0) is `cosine`, the rest along `otherAxis`.
    static func voice(cosineToUser cosine: Float, otherAxis: Int) -> [Float] {
        var vector = [Float](repeating: 0, count: dimension)
        vector[0] = cosine
        vector[otherAxis] = (1 - cosine * cosine).squareRoot()
        return vector
    }

    static let user = axis(0)
    static let tv = axis(1)
    static let bystander = axis(2)

    static func cosine(_ a: [Float], _ b: [Float]) -> Float { zip(a, b).reduce(0) { $0 + $1.0 * $1.1 } }
}

enum ProfileFixtures {
    static let start = Date(timeIntervalSince1970: 1_800_000_000)

    /// Enrolled as the user axis, with the built-in microphone's prototype at the anchor.
    static func enrolled(micID: String = "builtin") -> VoiceProfile {
        VoiceProfile(cohort: VoiceSpace.cohort, data: VoiceProfileData(
            anchor: VoiceSpace.user,
            microphones: [micID: .init(embeddings: [VoiceSpace.user], prototype: VoiceSpace.user)]))
    }
}

/// Log-probabilities, seven a frame, whose arg-max in each frame is the given class.
func powersetLogProbs(_ classes: [Int]) -> [Float] {
    var values = [Float](repeating: -12, count: classes.count * PowersetDecoder.classCount)
    for (frame, label) in classes.enumerated() { values[frame * PowersetDecoder.classCount + label] = -0.01 }
    return values
}

/// Synthetic sources. Every sample's magnitude names its source (its sign alternates, so a source's RMS is its
/// level), which lets the fake segmenter, embedder and separator behave like the real models on what they are given.
enum Source: Float, CaseIterable {
    case user = 0.10
    /// The user buried in noise: still the user's direction, but only z 1.0, under both floors.
    case mumble = 0.15
    /// The user, as one half of an over-split separation.
    case userHalf = 0.175
    /// Someone a little like the user: z 1.875, over the 1.6 floor but under 1.6 + 0.5.
    case lookalike = 0.05
    case tv = 0.20
    case bystander = 0.40
    case userOverTV = 0.30
    case lookalikeOverTV = 0.25
    /// The user alone, which the segmenter mistakes for overlap.
    case misheardOverlap = 0.35
    case tvOverBystander = 0.60
    /// The user over a quiet hum the separator splits off: no real interferer, the raw chunk scores z 17.7.
    case userOverHum = 0.65
    /// The user with an echo the separator splits off: no real interferer, and the raw chunk already scores z 25.
    case userEcho = 0.70

    /// The powerset class the fake segmenter gives a frame of this source.
    var powersetClass: Int {
        switch self {
        case .user, .mumble, .userHalf, .lookalike: 1
        case .tv: 2
        case .bystander: 3
        case .userOverTV, .lookalikeOverTV, .misheardOverlap, .userOverHum, .userEcho: 4
        case .tvOverBystander: 6
        }
    }

    var embedding: [Float] {
        switch self {
        case .user, .userHalf, .misheardOverlap, .userEcho: VoiceSpace.user
        case .mumble: VoiceSpace.voice(cosineToUser: 0.04, otherAxis: 7)
        case .lookalike: VoiceSpace.voice(cosineToUser: 0.075, otherAxis: 3)
        case .tv: VoiceSpace.tv
        case .bystander: VoiceSpace.bystander
        case .userOverTV, .userOverHum: VoiceSpace.blend([(0, 1), (1, 1)])
        case .lookalikeOverTV: VoiceSpace.blend([(0, 0.075), (3, 0.997), (1, 1)])
        case .tvOverBystander: VoiceSpace.blend([(1, 1), (2, 1)])
        }
    }

    /// What the separator makes of this source, as (stem 0, stem 1) levels, already at the input's scale.
    var separated: (Float, Float) {
        switch self {
        case .userOverTV: (0.10, 0.20)
        case .lookalikeOverTV: (0.05, 0.20)
        case .misheardOverlap: (0.175, 0.175)
        case .tvOverBystander: (0.20, 0.40)
        case .userOverHum, .userEcho: (0.10, 0.01)
        // The TV alone leaks a little into the user's stem; 0.02 is no source, so it embeds as nobody.
        case .tv: (0.02, 0.18)
        case .bystander: (0, 0.40)
        case .user, .mumble, .userHalf, .lookalike: (rawValue, 0)
        }
    }

    static func of(_ sample: Float) -> Source? {
        allCases.first { abs($0.rawValue - abs(sample)) < 0.004 }
    }
}

func audio(_ source: Source?, samples: Int) -> [Float] {
    let level = source?.rawValue ?? 0
    return (0..<samples).map { $0 % 2 == 0 ? level : -level }
}

func audio(_ source: Source?, seconds: Double) -> [Float] {
    audio(source, samples: Int(seconds * AudioFormat.sampleRate))
}

/// Labels each 270-sample frame with its most common source and decodes the frames with the real powerset decoder.
final class SourceSegmenter: VoiceSegmenting {
    private let lengths = Mutex<[Int]>([])
    var calls: [Int] { lengths.withLock { $0 } }

    func segment(_ samples: [Float]) throws -> SegmentationResult {
        lengths.withLock { $0.append(samples.count) }
        let shift = PowersetDecoder.frameShift
        let frameCount = (samples.count + shift - 1) / shift
        let classes = (0..<frameCount).map { frame -> Int in
            var counts = [Int: Int]()
            for sample in samples[(frame * shift)..<min(samples.count, (frame + 1) * shift)] {
                counts[Source.of(sample)?.powersetClass ?? 0, default: 0] += 1
            }
            return counts.max { $0.value == $1.value ? $0.key > $1.key : $0.value < $1.value }?.key ?? 0
        }
        return PowersetDecoder.decodeWindow(logProbs: powersetLogProbs(classes), frameCount: frameCount,
                                            sampleCount: samples.count)
    }
}

/// Embeds a buffer as the mix of its sources' embeddings, weighted by how many samples each has. It fails on a
/// buffer whose sources are all in `failsOn`, as Core ML can.
final class SourceEmbedder: SpeakerEmbedding {
    let embeddingDimension = VoiceSpace.dimension
    private let failsOn: Set<Source>

    init(failsOn: Set<Source> = []) { self.failsOn = failsOn }

    func embed(_ samples: [Float]) throws -> [Float] {
        let present = Set(samples.compactMap { Source.of($0) })
        if !present.isEmpty, present.isSubset(of: failsOn) {
            throw VoiceIsolationError.inferenceFailed("embedder")
        }
        var counts = [Source: Int]()
        for sample in samples { if let source = Source.of(sample) { counts[source, default: 0] += 1 } }
        var sum = [Float](repeating: 0, count: VoiceSpace.dimension)
        for (source, count) in counts {
            for index in sum.indices { sum[index] += Float(count) * source.embedding[index] }
        }
        return VoiceMath.l2Normalize(sum)
    }
}

/// Splits each sample by its source; can wait to be cancelled or released, or fail.
final class SourceSeparator: OverlapSeparating {
    enum Behaviour { case separate, waitForCancellation, waitForRelease, fail }

    private let behaviour: Behaviour
    private let state = Mutex<(calls: Int, cancelled: Bool, released: Bool)>((0, false, false))
    let started: AsyncStream<Void>
    private let startedContinuation: AsyncStream<Void>.Continuation

    init(_ behaviour: Behaviour = .separate) {
        self.behaviour = behaviour
        (started, startedContinuation) = AsyncStream.makeStream(of: Void.self)
    }

    var calls: Int { state.withLock { $0.calls } }
    var wasCancelled: Bool { state.withLock { $0.cancelled } }
    /// Lets every separation waiting for release, and every later one, go ahead.
    func release() { state.withLock { $0.released = true } }

    func separateChunk(_ chunk32776: [Float]) async throws -> (stem0: [Float], stem1: [Float]) {
        state.withLock { $0.calls += 1 }
        startedContinuation.yield()
        switch behaviour {
        case .fail:
            throw VoiceIsolationError.inferenceFailed("separator")
        case .waitForCancellation:
            do {
                try await Task.sleep(for: .seconds(60))
            } catch {
                state.withLock { $0.cancelled = true }
                throw error
            }
        case .waitForRelease:
            while !state.withLock({ $0.released }) { try await Task.sleep(for: .milliseconds(2)) }
        case .separate:
            break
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

/// Whether two vectors have the same length and agree to within `tolerance` everywhere.
func close(_ a: [Float], _ b: [Float], tolerance: Float = 1e-5) -> Bool {
    a.count == b.count && zip(a, b).allSatisfy { abs($0 - $1) <= tolerance }
}

/// A temporary folder, removed when the value is.
final class TemporaryDirectory: Sendable {
    let url = FileManager.default.temporaryDirectory.appendingPathComponent("sorello-vi-\(UUID().uuidString)",
                                                                             isDirectory: true)
    deinit { try? FileManager.default.removeItem(at: url) }
}
