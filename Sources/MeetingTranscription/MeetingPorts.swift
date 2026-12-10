import DictationCore
import Foundation

// The ports a meeting is heard and transcribed through (ARCHITECTURE.md, section 15). Each is small enough to fake in
// a test.

/// One speaker's audio, as the capture delivers it.
public struct MeetingAudio: Sendable, Equatable {
    public let speaker: MeetingSpeaker
    /// 16 kHz mono, -1...1.
    public let samples: [Float]
    /// When its first sample was heard, in seconds since the capture started. Both speakers are on this one clock.
    public let time: TimeInterval

    public init(speaker: MeetingSpeaker, samples: [Float], time: TimeInterval) {
        self.speaker = speaker
        self.samples = samples
        self.time = time
    }
}

/// What a capture is started with, read when Start is acted on and kept for that capture.
public struct MeetingCaptureRequest: Sendable, Equatable {
    /// The microphone's unique identifier, or nil for the system default.
    public var microphoneID: String?

    public init(microphoneID: String? = nil) {
        self.microphoneID = microphoneID
    }
}

/// Why a capture could not start.
public enum MeetingCaptureFailure: Error, Sendable, Equatable {
    /// Screen & System Audio Recording is not granted.
    case notPermitted
    case failed
}

/// Starts captures of the microphone and of what the Mac plays.
public protocol MeetingAudioCapturing: Sendable {
    /// Starts hearing the microphone and what the Mac plays, and returns once it is. Honours cancellation: it either
    /// throws having released everything, or returns one live capture.
    func start(_ request: MeetingCaptureRequest) async throws(MeetingCaptureFailure) -> any MeetingAudioCapture
}

/// One running capture. The microphone and the stream are held until `stop()` returns.
public protocol MeetingAudioCapture: Sendable {
    /// Each speaker's audio in order, for one consumer; nothing is dropped. Finishes after `stop()` has delivered what
    /// remained, or when the capture stops by itself.
    var audio: AsyncStream<MeetingAudio> { get }
    /// Stops and releases the microphone and the stream. Safe to call more than once.
    func stop() async
}

/// Transcribes one turn.
public protocol MeetingSpeech: Sendable {
    /// One turn's words, with the dictionary's casing, before any text rule; empty when nothing was said. Throws
    /// `cancelled` promptly when the calling task is cancelled.
    func transcribe(_ samples: [Float], speaker: MeetingSpeaker) async throws(SpeechFailure) -> String
}

/// The adapters a meeting works through. The app builds each once and hands them over together.
public struct MeetingPorts: Sendable {
    public var capture: any MeetingAudioCapturing
    public var speech: any MeetingSpeech
    /// Asks for what is missing (the app's part) and says whether a meeting can start. Honours cancellation: once its
    /// task is cancelled, it asks for nothing more and brings nothing forward.
    public var readiness: @MainActor @Sendable () async -> MeetingReadiness
    public var clock: any SessionClock
    /// The wall clock, for `Meeting.began`.
    public var date: @Sendable () -> Date

    public init(capture: any MeetingAudioCapturing, speech: any MeetingSpeech,
                readiness: @escaping @MainActor @Sendable () async -> MeetingReadiness, clock: any SessionClock,
                date: @escaping @Sendable () -> Date) {
        self.capture = capture
        self.speech = speech
        self.readiness = readiness
        self.clock = clock
        self.date = date
    }
}
