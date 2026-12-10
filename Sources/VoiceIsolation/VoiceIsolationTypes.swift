import DictationCore
import Foundation

// Public contract for the experimental Mac Labs "Only My Voice" pipeline.
// Pure Foundation/DictationCore values and minimal adapter protocols; Core ML and DSP internals stay private.

public struct VoiceProfileData: Codable, Sendable, Equatable {
    public static let currentVersion = 1

    public struct MicSubProfile: Codable, Sendable, Equatable {
        public var embeddings: [[Float]]
        public var prototype: [Float]

        public init(embeddings: [[Float]] = [], prototype: [Float] = []) {
            self.embeddings = embeddings
            self.prototype = prototype
        }
    }

    public struct EphemeralShift: Codable, Sendable, Equatable {
        public var embedding: [Float]
        public var expiresAt: Date

        public static let lifetime: TimeInterval = 72 * 3600

        public func isActive(at now: Date) -> Bool {
            now <= expiresAt && now >= expiresAt.addingTimeInterval(-Self.lifetime)
        }
    }

    public var version: Int
    public var anchor: [Float]
    public var microphones: [String: MicSubProfile]
    public var ephemeralShift: EphemeralShift?

    public init(version: Int = Self.currentVersion, anchor: [Float],
                microphones: [String: MicSubProfile] = [:], ephemeralShift: EphemeralShift? = nil) {
        self.version = version
        self.anchor = anchor
        self.microphones = microphones
        self.ephemeralShift = ephemeralShift
    }
}

public struct SpeechSpan: Sendable, Equatable {
    public var start: Int
    public var end: Int

    public init(start: Int, end: Int) {
        self.start = start
        self.end = end
    }

    public var sampleCount: Int { max(0, end - start) }
    public var durationSeconds: Double { Double(sampleCount) / AudioFormat.sampleRate }
}

public struct SpeakerTrack: Sendable, Equatable {
    public var id: Int
    public var allSpans: [SpeechSpan]
    public var soloSpans: [SpeechSpan]
    public var allSeconds: Double
    public var soloSeconds: Double

    public init(id: Int, allSpans: [SpeechSpan], soloSpans: [SpeechSpan], allSeconds: Double, soloSeconds: Double) {
        self.id = id
        self.allSpans = allSpans
        self.soloSpans = soloSpans
        self.allSeconds = allSeconds
        self.soloSeconds = soloSeconds
    }
}

public struct SegmentationResult: Sendable, Equatable {
    public var sampleCount: Int
    public var frameCount: Int
    public var speakers: [SpeakerTrack]
    public var overlapSpans: [SpeechSpan]
    public var overlapSeconds: Double
    public var speechSeconds: Double

    public init(sampleCount: Int, frameCount: Int, speakers: [SpeakerTrack], overlapSpans: [SpeechSpan],
                overlapSeconds: Double, speechSeconds: Double) {
        self.sampleCount = sampleCount
        self.frameCount = frameCount
        self.speakers = speakers
        self.overlapSpans = overlapSpans
        self.overlapSeconds = overlapSeconds
        self.speechSeconds = speechSeconds
    }

    public static let empty = SegmentationResult(sampleCount: 0, frameCount: 0, speakers: [], overlapSpans: [],
                                                 overlapSeconds: 0, speechSeconds: 0)
}

public enum VoiceIsolationError: Error, Sendable, Equatable {
    case enrollmentTooShort(speechSeconds: Double)
    case enrollmentNotSingleSpeaker(speakerCount: Int, overlapSeconds: Double)
    case modelsUnavailable
    case inferenceFailed(String)
}

public enum VoiceIsolationDecision: Sendable, Equatable {
    case passRaw
    case filtered
    case suppressed(rawSpeechSeconds: Double)
}

public struct VoiceIsolationReport: Sendable, Equatable {
    public var dictationID: DictationID?
    public var rawSamples: [Float]
    public var micID: String
    public var decision: VoiceIsolationDecision
    public var candidateEmbedding: [Float]?
    public var isPureForAdaptation: Bool
    public var isPureForRecovery: Bool

    public init(dictationID: DictationID? = nil, rawSamples: [Float], micID: String, decision: VoiceIsolationDecision,
                candidateEmbedding: [Float]? = nil, isPureForAdaptation: Bool = false,
                isPureForRecovery: Bool = false) {
        self.dictationID = dictationID
        self.rawSamples = rawSamples
        self.micID = micID
        self.decision = decision
        self.candidateEmbedding = candidateEmbedding
        self.isPureForAdaptation = isPureForAdaptation
        self.isPureForRecovery = isPureForRecovery
    }
}

public struct VoiceIsolationFinish: Sendable {
    public enum Report: Sendable {
        case immediate(VoiceIsolationReport)
        case deferred(@Sendable () async -> VoiceIsolationReport)
    }

    public var decision: VoiceIsolationDecision
    public var tailSamples: [Float]
    public var report: Report?

    public init(decision: VoiceIsolationDecision, tailSamples: [Float], report: Report? = nil) {
        self.decision = decision
        self.tailSamples = tailSamples
        self.report = report
    }
}

public enum VoiceIsolationBundleStatus: Sendable, Equatable {
    case ready(overlapAvailable: Bool)
    case modelsMissing(directory: URL)
    case failed(String)
}

public struct VoiceIsolationActivation: Sendable, Equatable {
    public var isEnabled: Bool
    public var separateOverlaps: Bool
    public var micID: String
    public var dictationID: DictationID?

    public init(isEnabled: Bool, separateOverlaps: Bool, micID: String, dictationID: DictationID? = nil) {
        self.isEnabled = isEnabled
        self.separateOverlaps = separateOverlaps
        self.micID = micID
        self.dictationID = dictationID
    }
}

public protocol VoiceSegmenting: Sendable {
    func segment(_ samples: [Float]) throws -> SegmentationResult
}

public protocol SpeakerEmbedding: Sendable {
    func embed(_ samples: [Float]) throws -> [Float]
}

public protocol OverlapSeparating: Sendable {
    func separateChunk(_ chunk32776: [Float]) async throws -> (stem0: [Float], stem1: [Float])
}

public protocol VoiceIsolationChunkSession: Sendable {
    func appendAndDrain(_ samples: [Float]) async -> [Float]
    func finish() async -> VoiceIsolationFinish
    func cancel() async
}

public protocol VoiceIsolationRuntimeProviding: Sendable {
    var status: VoiceIsolationBundleStatus { get }
    var modelsDirectory: URL { get }
    func reload()
    func prepareModels() async -> (segmenter: (any VoiceSegmenting)?, embedder: (any SpeakerEmbedding)?)
    func warmOverlapSeparatorInBackground()
    func evictOverlapSeparatorNow() async
    func makeSession(micID: String, separateOverlaps: Bool, profile: VoiceProfile) -> (any VoiceIsolationChunkSession)?
}
