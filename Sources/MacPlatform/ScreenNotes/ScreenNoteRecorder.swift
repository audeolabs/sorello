import AppKit
import AVFoundation
import CoreMedia
import DictationCore
import Foundation
@preconcurrency import ScreenCaptureKit
import Synchronization

/// A display a note records: its identifier, its frame in the global AppKit space (points, from the bottom left of
/// the main screen) and its scale.
public struct NoteDisplay: Sendable, Equatable {
    public var id: CGDirectDisplayID
    public var frame: CGRect
    public var scale: CGFloat
    /// Whether it takes touch, so a finger can draw on it.
    public var takesTouch: Bool

    public init(id: CGDirectDisplayID, frame: CGRect, scale: CGFloat, takesTouch: Bool = false) {
        self.id = id
        self.frame = frame
        self.scale = scale
        self.takesTouch = takesTouch
    }

    /// The display the pointer is on now, or the main one.
    @MainActor
    public static func underPointer() -> NoteDisplay? {
        let location = NSEvent.mouseLocation
        let screen = NSScreen.screens.first { NSMouseInRect(location, $0.frame, false) } ?? NSScreen.main
        guard let screen,
              let number = screen.deviceDescription[NSDeviceDescriptionKey("NSScreenNumber")] as? NSNumber
        else { return nil }
        var takesTouch = false
        if #available(macOS 27, *) { takesTouch = screen.touchCapabilities.contains(.multiTouch) }
        return NoteDisplay(id: number.uint32Value, frame: screen.frame, scale: screen.backingScaleFactor,
                           takesTouch: takesTouch)
    }
}

/// Why a note's recording could not start or did not finish. Content-free.
public enum ScreenRecordingFailure: Error, Sendable, Equatable {
    /// Screen Recording is not granted, or the system refused the stream.
    case notPermitted
    /// The display is not there any more.
    case displayGone
    /// The stream or the file failed.
    case failed
}

/// Records one display into a movie with ScreenCaptureKit (ARCHITECTURE.md, section 14, "Recording"): the whole
/// display at most 2560 pixels on its long edge, up to 30 frames a second, with the pointer, without this app's own
/// windows, and with the microphone when asked.
public struct ScreenNoteRecorder: Sendable {
    /// The longest edge of the recording, in pixels.
    public static let longestEdge: Double = 2560

    public init() {}

    /// Starts recording `display` into `file`, a `.mov` that must not exist yet. With `microphone`, the narration is
    /// recorded into the same file from that device, or from the system default when it is nil and `narrate` is set.
    /// Returns once the file has started; throws if it does not within 5 s.
    public func start(display: NoteDisplay, file: URL, narrate: Bool, microphone: String?) async throws(ScreenRecordingFailure)
        -> ScreenNoteRecording {
        let content: SCShareableContent
        do {
            content = try await SCShareableContent.excludingDesktopWindows(false, onScreenWindowsOnly: true)
        } catch {
            throw .notPermitted
        }
        guard let target = content.displays.first(where: { $0.displayID == display.id }) else { throw .displayGone }
        // A note cancelled while the content was read never starts the stream.
        guard !Task.isCancelled else { throw .failed }
        let own = content.applications.filter { $0.processID == ProcessInfo.processInfo.processIdentifier }
        // The pill and the ink overlay are left out through the app; the overlay is also never shared.
        if own.isEmpty { Diagnostics.record("screenNote.ownWindowsNotFound") }
        let filter = SCContentFilter(display: target, excludingApplications: own, exceptingWindows: [])

        let configuration = SCStreamConfiguration()
        let width = Double(target.width) * Double(display.scale), height = Double(target.height) * Double(display.scale)
        let factor = min(1, Self.longestEdge / max(width, height, 1))
        configuration.width = Int((width * factor / 2).rounded()) * 2
        configuration.height = Int((height * factor / 2).rounded()) * 2
        configuration.minimumFrameInterval = CMTime(value: 1, timescale: 30)
        configuration.showsCursor = true
        configuration.capturesAudio = false
        configuration.captureMicrophone = narrate
        if narrate, let microphone { configuration.microphoneCaptureDeviceID = microphone }

        let recording = ScreenNoteRecording(file: file, display: display)
        let stream = SCStream(filter: filter, configuration: configuration, delegate: recording)
        let outputConfiguration = SCRecordingOutputConfiguration()
        outputConfiguration.outputURL = file
        outputConfiguration.outputFileType = .mov
        outputConfiguration.videoCodecType = .h264
        let output = SCRecordingOutput(configuration: outputConfiguration, delegate: recording)
        do {
            try stream.addRecordingOutput(output)
            try await stream.startCapture()
        } catch {
            throw .notPermitted
        }
        guard !Task.isCancelled else {
            try? await stream.stopCapture()
            throw .failed
        }
        recording.attach(stream)
        guard await recording.waitUntilStarted(timeout: 5) else {
            await recording.cancel()
            throw .failed
        }
        return recording
    }
}

/// One note's recording in progress.
// Safe: every mutable field is behind `state`, a Mutex; the stream itself is only started, stopped and released.
public final class ScreenNoteRecording: NSObject, SCStreamDelegate, SCRecordingOutputDelegate, @unchecked Sendable {
    /// How long a stop may take to finish the movie before the movie is given up.
    static let finishTimeout: TimeInterval = 5

    public let file: URL
    public let display: NoteDisplay

    private typealias Waiter = CheckedContinuation<Bool, Never>

    /// Where the recording is. Each waiter is kept only in the phase that settles it, and every move out of that phase
    /// hands its waiters their answer, so no wait can outlive the phase it waits on.
    private enum Phase {
        /// The stream is capturing and the file has not started. `stream` is nil until it is attached.
        case starting(stream: SCStream?, waiters: [Int: Waiter])
        /// The file started at `startedAt` (`systemUptime`).
        case recording(stream: SCStream?, startedAt: TimeInterval)
        /// The movie finished or failed by itself, before `finish()` or `cancel()`; the stream is still to be stopped.
        case ended(stream: SCStream?, startedAt: TimeInterval?, completed: Bool)
        /// `finish()` is stopping the stream and waits for the movie. The stream is kept so a cancel stops it too.
        case finishing(stream: SCStream?, startedAt: TimeInterval?, waiters: [Waiter])
        /// `finish()` has its answer: whether the movie is complete.
        case finished(startedAt: TimeInterval?, completed: Bool)
        /// `cancel()` stopped the stream. Nothing that happens afterwards counts.
        case cancelled(startedAt: TimeInterval?)

        var startedAt: TimeInterval? {
            switch self {
            case .starting: nil
            case .recording(_, let startedAt): startedAt
            case .ended(_, let startedAt, _), .finishing(_, let startedAt, _), .finished(let startedAt, _),
                 .cancelled(let startedAt): startedAt
            }
        }

        /// Whether neither `finish()` nor `cancel()` has been called, so the movie ending is an interruption.
        var isLive: Bool {
            switch self {
            case .starting, .recording, .ended: true
            case .finishing, .finished, .cancelled: false
            }
        }
    }

    /// Whether the handler has been told that the recording stopped by itself.
    private enum Interruption {
        /// Nothing stopped by itself yet; the handler, once given, is kept for when it does.
        case none(handler: (@Sendable () -> Void)?)
        /// It stopped by itself before a handler was given.
        case pending
        /// The handler was told.
        case told
    }

    private struct State {
        var phase = Phase.starting(stream: nil, waiters: [:])
        var interruption = Interruption.none(handler: nil)
        /// The key of the next wait for the file to start.
        var nextWaiter = 0
    }

    private let state = Mutex(State())

    init(file: URL, display: NoteDisplay) {
        self.file = file
        self.display = display
    }

    /// Gives the recording the stream it stops. A stream attached after the recording stopped is not kept.
    func attach(_ stream: SCStream) {
        state.withLock { state in
            switch state.phase {
            case .starting(nil, let waiters): state.phase = .starting(stream: stream, waiters: waiters)
            case .recording(nil, let startedAt): state.phase = .recording(stream: stream, startedAt: startedAt)
            case .ended(nil, let startedAt, let completed):
                state.phase = .ended(stream: stream, startedAt: startedAt, completed: completed)
            case .starting, .recording, .ended, .finishing, .finished, .cancelled: break
            }
        }
    }

    /// `ProcessInfo.systemUptime` when the movie's first moment was recorded, the zero of the note's times.
    public var startedAt: TimeInterval? { state.withLock { $0.phase.startedAt } }

    /// Told once if the stream or its file stops by itself (the display went away, the system stopped it, the file
    /// failed): the note should finish with what was recorded. An interruption before the handler is given is told
    /// as it is given.
    public func onInterrupted(_ handler: @escaping @Sendable () -> Void) {
        let tellNow = state.withLock { state -> Bool in
            switch state.interruption {
            case .none: state.interruption = .none(handler: handler); return false
            case .pending: state.interruption = .told; return true
            case .told: return false
            }
        }
        if tellNow { handler() }
    }

    private func interrupt() {
        let handler = state.withLock { state -> (@Sendable () -> Void)? in
            guard state.phase.isLive, case .none(let handler) = state.interruption else { return nil }
            state.interruption = handler == nil ? .pending : .told
            return handler
        }
        handler?()
    }

    /// Whether the file starts within `timeout`. Answered at once once the recording has stopped: true if the file had
    /// started, false if it had not or the recording was cancelled. False when the calling task is cancelled.
    func waitUntilStarted(timeout: TimeInterval) async -> Bool {
        let key = state.withLock { state in
            defer { state.nextWaiter += 1 }
            return state.nextWaiter
        }
        var timer: Task<Void, Never>?
        defer { timer?.cancel() }
        // A cancelled caller stops waiting at once, and `start` then stops the stream before it returns.
        let started = await withTaskCancellationHandler {
            await withCheckedContinuation { (continuation: Waiter) in
                let ready = state.withLock { state -> Bool? in
                    // Read under the lock that `onCancel` takes, so a cancellation is seen here or settles the waiter.
                    if Task.isCancelled { return false }
                    switch state.phase {
                    case .starting(let stream, var waiters):
                        waiters[key] = continuation
                        state.phase = .starting(stream: stream, waiters: waiters)
                        return nil
                    case .cancelled: return false
                    case .recording, .ended, .finishing, .finished: return state.phase.startedAt != nil
                    }
                }
                if let ready {
                    continuation.resume(returning: ready)
                } else {
                    // The time runs from here, once the waiter is registered, so it cannot run out before it.
                    timer = Task { [weak self] in
                        do { try await Task.sleep(for: .seconds(timeout)) } catch { return }
                        self?.settleStartWaiter(key)
                    }
                }
            }
        } onCancel: {
            settleStartWaiter(key)
        }
        return started && !Task.isCancelled
    }

    /// Ends one wait for the file to start, false, if it is still waiting.
    private func settleStartWaiter(_ key: Int) {
        let waiter = state.withLock { state -> Waiter? in
            guard case .starting(let stream, var waiters) = state.phase,
                  let waiter = waiters.removeValue(forKey: key) else { return nil }
            state.phase = .starting(stream: stream, waiters: waiters)
            return waiter
        }
        waiter?.resume(returning: false)
    }

    /// Stops the stream and returns once the movie is complete. Throws if the file could not be finished, including
    /// when the stop does not finish it within `finishTimeout`, and when the recording is cancelled.
    public func finish() async throws(ScreenRecordingFailure) {
        let (stream, starting) = state.withLock { state -> (SCStream?, [Waiter]) in
            switch state.phase {
            case .starting(let stream, let waiters):
                state.phase = .finishing(stream: stream, startedAt: nil, waiters: [])
                return (stream, Array(waiters.values))
            case .recording(let stream, let startedAt):
                state.phase = .finishing(stream: stream, startedAt: startedAt, waiters: [])
                return (stream, [])
            case .ended(let stream, let startedAt, let completed):
                state.phase = .finished(startedAt: startedAt, completed: completed)
                return (stream, [])
            case .finishing, .finished, .cancelled:
                return (nil, [])
            }
        }
        for waiter in starting { waiter.resume(returning: false) }
        // The stream is kept until the movie is finished, so its output stays to report it.
        defer { withExtendedLifetime(stream) {} }
        do {
            try await stream?.stopCapture()
        } catch {
            Diagnostics.record("screenNote.stopFailed")
        }
        // The phase keeps the answer, so a timer that fires before the waiter is registered is not lost.
        let timer = Task { [weak self] in
            do { try await Task.sleep(for: .seconds(Self.finishTimeout)) } catch { return }
            self?.ended(successfully: false)
        }
        defer { timer.cancel() }
        let completed = await withCheckedContinuation { (continuation: Waiter) in
            let done = state.withLock { state -> Bool? in
                switch state.phase {
                case .finishing(let stream, let startedAt, let waiters):
                    state.phase = .finishing(stream: stream, startedAt: startedAt, waiters: waiters + [continuation])
                    return nil
                case .finished(_, let completed): return completed
                case .cancelled: return false
                // Unreachable: `finish()` moved the phase past these, and nothing moves it back.
                case .starting, .recording, .ended: return false
                }
            }
            if let done { continuation.resume(returning: done) }
        }
        guard completed else { throw .failed }
    }

    /// Stops the stream and returns once it has stopped; whatever was written is the caller's to delete. It is final:
    /// every wait on the recording ends, failing, and so does any `finish()` after it.
    public func cancel() async {
        let (stream, waiting) = state.withLock { state -> (SCStream?, [Waiter]) in
            switch state.phase {
            case .starting(let stream, let waiters):
                state.phase = .cancelled(startedAt: nil)
                return (stream, Array(waiters.values))
            case .recording(let stream, let startedAt):
                state.phase = .cancelled(startedAt: startedAt)
                return (stream, [])
            case .ended(let stream, let startedAt, _):
                state.phase = .cancelled(startedAt: startedAt)
                return (stream, [])
            case .finishing(let stream, let startedAt, let waiters):
                state.phase = .cancelled(startedAt: startedAt)
                return (stream, waiters)
            case .finished(let startedAt, _):
                state.phase = .cancelled(startedAt: startedAt)
                return (nil, [])
            case .cancelled:
                return (nil, [])
            }
        }
        for waiter in waiting { waiter.resume(returning: false) }
        try? await stream?.stopCapture()
    }

    // MARK: - ScreenCaptureKit

    public func recordingOutputDidStartRecording(_ recordingOutput: SCRecordingOutput) {
        let now = ProcessInfo.processInfo.systemUptime
        let waiting = state.withLock { state -> [Waiter] in
            guard case .starting(let stream, let waiters) = state.phase else { return [] }
            state.phase = .recording(stream: stream, startedAt: now)
            return Array(waiters.values)
        }
        for waiter in waiting { waiter.resume(returning: true) }
    }

    public func recordingOutput(_ recordingOutput: SCRecordingOutput, didFailWithError error: any Error) {
        Diagnostics.record("screenNote.recordingFailed")
        interrupt()
        ended(successfully: false)
    }

    public func recordingOutputDidFinishRecording(_ recordingOutput: SCRecordingOutput) {
        ended(successfully: true)
    }

    public func stream(_ stream: SCStream, didStopWithError error: any Error) {
        Diagnostics.record("screenNote.streamStopped")
        interrupt()
    }

    /// The movie is finished, or will never be: every waiter hears it once, with the first answer.
    private func ended(successfully: Bool) {
        let (waiting, answer) = state.withLock { state -> ([Waiter], Bool) in
            switch state.phase {
            case .starting(let stream, let waiters):
                state.phase = .ended(stream: stream, startedAt: nil, completed: successfully)
                return (Array(waiters.values), false)
            case .recording(let stream, let startedAt):
                state.phase = .ended(stream: stream, startedAt: startedAt, completed: successfully)
                return ([], successfully)
            case .finishing(_, let startedAt, let waiters):
                state.phase = .finished(startedAt: startedAt, completed: successfully)
                return (waiters, successfully)
            case .ended, .finished, .cancelled:
                return ([], successfully)
            }
        }
        for waiter in waiting { waiter.resume(returning: answer) }
    }
}
