@preconcurrency import AVFoundation
import CoreMedia
import DictationCore
import MeetingTranscription
import Synchronization

/// Turns a meeting's sound buffers into `MeetingAudio` (ARCHITECTURE.md, section 15, "What is heard"). Each speaker's
/// sound goes through its own `AudioConversion` to 16 kHz mono, and is stamped with its buffer's presentation time
/// less that of the first buffer of either speaker, so both are on one clock that starts at zero.
///
/// The stream's callbacks hand it buffers; `finish` flushes each converter's tail into `audio` and ends it. After that
/// nothing more is delivered.
final class MeetingAudioDelivery: Sendable {
    /// For one consumer. It buffers without limit, so nothing is dropped.
    let audio: AsyncStream<MeetingAudio>

    private struct State {
        var finished = false
        /// The presentation time of the first buffer of either speaker: the clock's zero.
        var zero: CMTime?
        let conversions: [MeetingSpeaker: AudioConversion] = [.me: AudioConversion(), .them: AudioConversion()]
        /// Where each speaker's delivered sound ends, on the clock: where a buffer without a time, or the tail, goes.
        var ends: [MeetingSpeaker: TimeInterval] = [:]
    }

    private let continuation: AsyncStream<MeetingAudio>.Continuation
    private let state = Mutex(State())

    init() {
        (audio, continuation) = AsyncStream.makeStream(of: MeetingAudio.self, bufferingPolicy: .unbounded)
    }

    /// A capture output's sample buffer of `speaker`'s sound. One with no samples, or whose data is not ready yet (Core
    /// Media copies nothing out of it then), is passed over; one that is ready and still cannot be read ends the
    /// audio, as one that cannot be converted does.
    func receive(_ sampleBuffer: CMSampleBuffer, from speaker: MeetingSpeaker) {
        guard sampleBuffer.isValid, CMSampleBufferDataIsReady(sampleBuffer),
              CMSampleBufferGetNumSamples(sampleBuffer) > 0 else { return }
        guard let buffer = AVAudioPCMBuffer.copying(sampleBuffer) else {
            Diagnostics.record("meeting.unreadableBuffer")
            finish()
            return
        }
        receive(buffer, from: speaker, at: sampleBuffer.presentationTimeStamp)
    }

    /// One buffer of `speaker`'s sound, presented at `presentation` on the stream's clock. A buffer that cannot be
    /// converted ends the audio, as the stream stopping by itself does: a side that can no longer be heard is not
    /// left silent unnoticed.
    func receive(_ buffer: AVAudioPCMBuffer, from speaker: MeetingSpeaker, at presentation: CMTime) {
        let converted = state.withLock { state -> Bool in
            guard !state.finished else { return true }
            if state.zero == nil, presentation.isNumeric { state.zero = presentation }
            let time = if let zero = state.zero, presentation.isNumeric {
                (presentation - zero).seconds
            } else {
                state.ends[speaker] ?? 0
            }
            do {
                deliver(try state.conversions[speaker]!.convert(buffer), from: speaker, at: time, in: &state)
                return true
            } catch {
                return false
            }
        }
        if !converted {
            Diagnostics.record("meeting.conversionFailed")
            finish()
        }
    }

    /// Delivers what each converter still holds, where that speaker's sound ended, then ends `audio`. Only the first
    /// call does anything.
    func finish() {
        state.withLock { state in
            guard !state.finished else { return }
            for speaker in MeetingSpeaker.allCases {
                let tail = (try? state.conversions[speaker]!.flush()) ?? []
                deliver(tail, from: speaker, at: state.ends[speaker] ?? 0, in: &state)
            }
            state.finished = true
            continuation.finish()
        }
    }

    /// Under the lock. An empty conversion yields nothing.
    private func deliver(_ samples: [Float], from speaker: MeetingSpeaker, at time: TimeInterval,
                         in state: inout State) {
        guard !samples.isEmpty else { return }
        continuation.yield(MeetingAudio(speaker: speaker, samples: samples, time: time))
        state.ends[speaker] = time + Double(samples.count) / AudioFormat.sampleRate
    }
}
