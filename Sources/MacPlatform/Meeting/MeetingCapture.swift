@preconcurrency import AVFoundation
import CoreMedia
import DictationCore
import Foundation
import MeetingTranscription
@preconcurrency import ScreenCaptureKit
import Synchronization

/// Hears a meeting through one ScreenCaptureKit stream (ARCHITECTURE.md, section 15, "What is heard"): the microphone
/// as Me, and what the Mac plays, without Sorello's own sound, as Them. The stream needs a display even for sound, so
/// it has a picture of 2 by 2 pixels at most once a second, without the pointer, and no frame of it is ever read.
public struct MeetingCapture: MeetingAudioCapturing {
    public init() {}

    public func start(_ request: MeetingCaptureRequest) async throws(MeetingCaptureFailure)
        -> any MeetingAudioCapture {
        guard !Task.isCancelled else { throw .failed }
        let display: SCDisplay?
        do {
            // Read only to find a display. Nothing else in it is kept.
            display = try await SCShareableContent.excludingDesktopWindows(true, onScreenWindowsOnly: true)
                .displays.first
        } catch {
            throw Self.failure(error)
        }
        guard let display, !Task.isCancelled else { throw .failed }

        let configuration = SCStreamConfiguration()
        configuration.width = 2
        configuration.height = 2
        configuration.minimumFrameInterval = CMTime(value: 1, timescale: 1)
        configuration.showsCursor = false
        configuration.capturesAudio = true
        configuration.excludesCurrentProcessAudio = true
        configuration.captureMicrophone = true
        configuration.microphoneCaptureDeviceID = request.microphoneID

        let delivery = MeetingAudioDelivery()
        let receiver = StreamReceiver(delivery: delivery)
        let stream = SCStream(filter: SCContentFilter(display: display, excludingWindows: []),
                              configuration: configuration, delegate: receiver)
        do {
            // The picture has an output too, which drops every frame unread: without one, the stream logs each frame
            // it has nowhere to send.
            for type in [SCStreamOutputType.screen, .audio, .microphone] {
                try stream.addStreamOutput(receiver, type: type, sampleHandlerQueue: receiver.queue)
            }
            try await stream.startCapture()
        } catch {
            throw Self.failure(error)
        }
        guard !Task.isCancelled else {
            try? await stream.stopCapture()
            throw .failed
        }
        return LiveMeetingCapture(stream: stream, receiver: receiver, delivery: delivery)
    }

    /// The system refusing the capture (`SCStreamError.userDeclined`) is `notPermitted`; anything else is `failed`.
    static func failure(_ error: any Error) -> MeetingCaptureFailure {
        let error = error as NSError
        return error.domain == SCStreamErrorDomain && error.code == SCStreamError.Code.userDeclined.rawValue
            ? .notPermitted : .failed
    }
}

/// The stream's outputs and its delegate. Every sound buffer arrives on `queue`, one at a time, in the order the
/// stream sends them.
private final class StreamReceiver: NSObject, SCStreamOutput, SCStreamDelegate, Sendable {
    let queue = DispatchQueue(label: "sorello.meeting.capture", qos: .userInitiated)
    private let delivery: MeetingAudioDelivery

    init(delivery: MeetingAudioDelivery) {
        self.delivery = delivery
    }

    func stream(_ stream: SCStream, didOutputSampleBuffer sampleBuffer: CMSampleBuffer, of type: SCStreamOutputType) {
        let speaker: MeetingSpeaker
        switch type {
        case .microphone: speaker = .me
        case .audio: speaker = .them
        case .screen: return  // never read
        @unknown default: return
        }
        guard sampleBuffer.isValid, CMSampleBufferGetNumSamples(sampleBuffer) > 0 else { return }
        guard let buffer = AVAudioPCMBuffer.copying(sampleBuffer) else {
            Diagnostics.record("meeting.unreadableBuffer")
            delivery.finish()
            return
        }
        delivery.receive(buffer, from: speaker, at: sampleBuffer.presentationTimeStamp)
    }

    func stream(_ stream: SCStream, didStopWithError error: any Error) {
        Diagnostics.record("meeting.streamStopped", ["code": Double((error as NSError).code)])
        // After the buffers already on the queue.
        queue.async { [delivery] in delivery.finish() }
    }
}

/// One running capture. The stream is held until the first `stop()` has stopped it; every `stop()` returns once
/// that has happened and `audio` has finished.
private final class LiveMeetingCapture: MeetingAudioCapture {
    private enum Phase {
        case running(SCStream)
        case stopping(Task<Void, Never>)
    }

    var audio: AsyncStream<MeetingAudio> { delivery.audio }

    private let receiver: StreamReceiver
    private let delivery: MeetingAudioDelivery
    private let phase: Mutex<Phase>

    init(stream: SCStream, receiver: StreamReceiver, delivery: MeetingAudioDelivery) {
        self.receiver = receiver
        self.delivery = delivery
        phase = Mutex(.running(stream))
    }

    deinit {
        // Dropped without `stop()`: the stream must still be let go of.
        phase.withLock { phase in
            if case .running(let stream) = phase { stream.stopCapture(completionHandler: nil) }
        }
        delivery.finish()
    }

    func stop() async {
        let stopping = phase.withLock { phase -> Task<Void, Never> in
            switch phase {
            case .stopping(let task):
                return task
            case .running(let stream):
                let task = Task { [receiver, delivery] in
                    do {
                        try await stream.stopCapture()
                    } catch {
                        // Also when the stream had already stopped by itself.
                        Diagnostics.record("meeting.stopFailed")
                    }
                    // The buffers already on the queue are delivered before the tails.
                    await withCheckedContinuation { (done: CheckedContinuation<Void, Never>) in
                        receiver.queue.async {
                            delivery.finish()
                            done.resume()
                        }
                    }
                }
                phase = .stopping(task)
                return task
            }
        }
        await stopping.value
    }
}
