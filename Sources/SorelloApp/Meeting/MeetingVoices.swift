import DictationCore
import MeetingTranscription
import Synchronization
import VoiceIsolation

/// A meeting's speech (ARCHITECTURE.md, section 15, "Lines"): each turn transcribed whole, as a Run Log retry is.
///
/// While "Only my voice" is on, Me's turns go through it first: through an isolating engine of the meeting's own, over
/// the same models and profile, whose activation names no dictation and which makes no report, so a meeting teaches
/// the profile nothing, offers nothing on the pill, and lets each turn's audio go with its text. A turn that is not the user's voice comes back empty,
/// and so leaves no line. This is the only place a meeting touches voice isolation.
nonisolated struct MeetingVoices: MeetingSpeech {
    private let speech: any AppSpeech
    private let activation: @Sendable () -> VoiceIsolationActivation
    private let isolating: VoiceIsolatingSpeechEngine?

    /// `isolation`: "Only my voice", or nil in a graph without it. `activation`: whether it is on, read each turn.
    init(speech: any AppSpeech, isolation: VoiceIsolationDependencies?,
         activation: @escaping @Sendable () -> VoiceIsolationActivation) {
        self.speech = speech
        self.activation = activation
        isolating = isolation.map { deps in
            let runtime = deps.runtime, profile = deps.profile
            return VoiceIsolatingSpeechEngine(
                inner: RetryStreams(speech: speech),
                activation: {
                    var now = activation()
                    now.dictationID = nil
                    return now
                },
                sessionFactory: { runtime.makeSession(micID: $0, separateOverlaps: $1, profile: profile) },
                onReport: nil)
        }
    }

    func transcribe(_ samples: [Float], speaker: MeetingSpeaker) async throws(SpeechFailure) -> String {
        guard speaker == .me, let isolating, activation().isEnabled else {
            return try await speech.transcribe(samples, appBundleID: nil)
        }
        // Fed as a dictation feeds its stream: a tenth of a second at a time, then finished.
        let stream = isolating.openStream(SpeechStreamOptions())
        let piece = Int(AudioFormat.sampleRate) / 10
        for start in stride(from: 0, to: samples.count, by: piece) {
            stream.append(Array(samples[start..<min(start + piece, samples.count)]))
        }
        do {
            return try await stream.finish().text
        } catch let failure as SpeechFailure {
            throw failure
        } catch {
            throw .failed
        }
    }
}

/// The engine behind a meeting's isolating engine. Its streams gather their audio and transcribe it whole as a Run Log
/// retry does, so no dictation's stream is opened and no dictation's kept audio is released (section 15, "Lines").
nonisolated private struct RetryStreams: SpeechTranscribing {
    let speech: any AppSpeech

    func prepare() async { await speech.prepare() }
    func readiness() -> AsyncStream<EngineReadiness> { speech.readiness() }
    func openStream(_ options: SpeechStreamOptions) -> any SpeechStreaming { Gathered(speech: speech) }

    final class Gathered: SpeechStreaming {
        private let speech: any AppSpeech
        /// Nil once finished or cancelled.
        private let samples = Mutex<[Float]?>([])

        init(speech: any AppSpeech) { self.speech = speech }

        func append(_ more: [Float]) { samples.withLock { $0?.append(contentsOf: more) } }

        func finish() async throws -> SpeechResult {
            guard let all = samples.withLock({ samples in
                defer { samples = nil }
                return samples
            }) else { throw SpeechFailure.cancelled }
            return SpeechResult(text: try await speech.transcribe(all, appBundleID: nil))
        }

        func cancel() { samples.withLock { $0 = nil } }
    }
}
