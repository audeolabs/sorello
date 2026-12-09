import Foundation
@testable import MacPlatform
import ScreenCaptureKit
import Synchronization
import Testing

/// A note's recording, driven through the calls ScreenCaptureKit makes on it, without recording anything
/// (ARCHITECTURE.md, section 14, "Recording"). Every wait here must end: a wait that would hang is reported as one.
@Suite("Screen note recording")
struct ScreenNoteRecordingTests {
    /// Long enough that a wait which ends did not end because of it.
    private static let never: TimeInterval = 3600
    /// Far more than a settled wait takes, and well under `finishTimeout`.
    private static let promptly: TimeInterval = 2

    private func recording() -> ScreenNoteRecording {
        ScreenNoteRecording(file: FileManager.default.temporaryDirectory.appending(path: "invented-note.mov"),
                            display: NoteDisplay(id: 1, frame: CGRect(x: 0, y: 0, width: 800, height: 600), scale: 2))
    }

    private func output(for recording: ScreenNoteRecording) -> SCRecordingOutput {
        SCRecordingOutput(configuration: SCRecordingOutputConfiguration(), delegate: recording)
    }

    private struct Failed: Error {}

    // MARK: - Waiting for the file to start

    @Test("A wait for the file to start that begins after cancel() ends false at once")
    func waitAfterCancel() async {
        let recording = recording()
        await recording.cancel()
        let started = await settled(within: Self.promptly) { await recording.waitUntilStarted(timeout: Self.never) }
        #expect(started == false)
    }

    @Test("A wait whose time is up before it begins ends false")
    func waitWithNoTime() async {
        for _ in 0..<200 {
            let recording = recording()
            let started = await settled(within: Self.promptly) { await recording.waitUntilStarted(timeout: 0) }
            #expect(started == false)
            if started != false { return }
        }
    }

    @Test("A wait for the file to start ends false when cancel() comes during it")
    func cancelDuringWait() async throws {
        let recording = recording()
        let wait = Task { await recording.waitUntilStarted(timeout: Self.never) }
        try await Task.sleep(for: .milliseconds(50))
        await recording.cancel()
        let started = await settled(within: Self.promptly) { await wait.value }
        #expect(started == false)
    }

    @Test("A wait whose task is cancelled ends false, before or after it begins")
    func waitingTaskCancelled() async throws {
        let recording = recording()
        let early = Task {
            withUnsafeCurrentTask { $0?.cancel() }
            return await recording.waitUntilStarted(timeout: Self.never)
        }
        #expect(await settled(within: Self.promptly) { await early.value } == false)

        let late = Task { await recording.waitUntilStarted(timeout: Self.never) }
        try await Task.sleep(for: .milliseconds(50))
        late.cancel()
        #expect(await settled(within: Self.promptly) { await late.value } == false)
    }

    @Test("A wait ends true once the file starts, whether it started before the wait or during it")
    func fileStarts() async throws {
        let during = recording()
        let wait = Task { await during.waitUntilStarted(timeout: Self.never) }
        try await Task.sleep(for: .milliseconds(50))
        #expect(during.startedAt == nil)
        let before = ProcessInfo.processInfo.systemUptime
        during.recordingOutputDidStartRecording(output(for: during))
        #expect(await settled(within: Self.promptly) { await wait.value } == true)
        let startedAt = try #require(during.startedAt)
        #expect(startedAt >= before && startedAt <= ProcessInfo.processInfo.systemUptime)

        let earlier = recording()
        earlier.recordingOutputDidStartRecording(output(for: earlier))
        #expect(await settled(within: Self.promptly) { await earlier.waitUntilStarted(timeout: Self.never) } == true)
    }

    @Test("A wait ends false when the file fails before it starts")
    func fileFailsBeforeStarting() async throws {
        let recording = recording()
        let wait = Task { await recording.waitUntilStarted(timeout: Self.never) }
        try await Task.sleep(for: .milliseconds(50))
        recording.recordingOutput(output(for: recording), didFailWithError: Failed())
        #expect(await settled(within: Self.promptly) { await wait.value } == false)
    }

    // MARK: - Finishing and cancelling

    @Test("finish() returns once the movie is finished")
    func finishCompletes() async throws {
        let recording = recording()
        recording.recordingOutputDidStartRecording(output(for: recording))
        let finish = Task { await finished(recording) }
        try await Task.sleep(for: .milliseconds(50))
        recording.recordingOutputDidFinishRecording(output(for: recording))
        #expect(await settled(within: Self.promptly) { await finish.value } == true)
    }

    @Test("finish() fails at once when the movie already failed")
    func finishAfterFailure() async {
        let recording = recording()
        recording.recordingOutputDidStartRecording(output(for: recording))
        recording.recordingOutput(output(for: recording), didFailWithError: Failed())
        // A movie that finishes after it failed keeps the first answer.
        recording.recordingOutputDidFinishRecording(output(for: recording))
        #expect(await settled(within: Self.promptly) { await finished(recording) } == false)
    }

    @Test("finish() waiting for the movie fails at once when cancel() comes during it")
    func cancelDuringFinish() async throws {
        let recording = recording()
        recording.recordingOutputDidStartRecording(output(for: recording))
        let finish = Task { await finished(recording) }
        try await Task.sleep(for: .milliseconds(50))
        await recording.cancel()
        #expect(await settled(within: Self.promptly) { await finish.value } == false)
    }

    @Test("finish() after cancel() fails at once, even if the movie then finishes")
    func finishAfterCancel() async {
        let recording = recording()
        recording.recordingOutputDidStartRecording(output(for: recording))
        await recording.cancel()
        recording.recordingOutputDidFinishRecording(output(for: recording))
        #expect(await settled(within: Self.promptly) { await finished(recording) } == false)
    }

    @Test("finish() gives up on a movie that does not finish within finishTimeout")
    func finishTimesOut() async {
        let recording = recording()
        recording.recordingOutputDidStartRecording(output(for: recording))
        let result = await settled(within: ScreenNoteRecording.finishTimeout + Self.promptly) {
            await finished(recording)
        }
        #expect(result == false)
    }

    // MARK: - Interruptions

    @Test("A movie that fails by itself is told to the handler once")
    func interruptionToldOnce() async {
        let recording = recording()
        let told = Mutex(0)
        recording.onInterrupted { told.withLock { $0 += 1 } }
        recording.recordingOutputDidStartRecording(output(for: recording))
        recording.recordingOutput(output(for: recording), didFailWithError: Failed())
        recording.recordingOutput(output(for: recording), didFailWithError: Failed())
        #expect(told.withLock { $0 } == 1)
    }

    @Test("An interruption before the handler is given is told as it is given, once")
    func interruptionToldLate() async {
        let recording = recording()
        recording.recordingOutputDidStartRecording(output(for: recording))
        recording.recordingOutput(output(for: recording), didFailWithError: Failed())
        let told = Mutex(0)
        recording.onInterrupted { told.withLock { $0 += 1 } }
        recording.onInterrupted { told.withLock { $0 += 1 } }
        #expect(told.withLock { $0 } == 1)
    }

    @Test("A movie that fails after finish() or cancel() is no interruption")
    func noInterruptionOnceStopped() async throws {
        for stop in [true, false] {
            let recording = recording()
            let told = Mutex(0)
            recording.onInterrupted { told.withLock { $0 += 1 } }
            if stop {
                // A wait for the file to start ends only when finish() has taken effect, so the failure comes after it.
                let wait = Task { await recording.waitUntilStarted(timeout: Self.never) }
                let finish = Task { await finished(recording) }
                #expect(await settled(within: Self.promptly) { await wait.value } == false)
                recording.recordingOutput(output(for: recording), didFailWithError: Failed())
                #expect(await settled(within: Self.promptly) { await finish.value } == false)
            } else {
                recording.recordingOutputDidStartRecording(output(for: recording))
                await recording.cancel()
                recording.recordingOutput(output(for: recording), didFailWithError: Failed())
            }
            #expect(told.withLock { $0 } == 0)
        }
    }

    @Test("cancel() after finish() has answered is final")
    func cancelAfterFinish() async throws {
        let recording = recording()
        recording.recordingOutputDidStartRecording(output(for: recording))
        recording.recordingOutputDidFinishRecording(output(for: recording))
        #expect(await settled(within: Self.promptly) { await finished(recording) } == true)
        await recording.cancel()
        #expect(await settled(within: Self.promptly) { await finished(recording) } == false)
    }
}

/// Whether `finish()` completed the movie.
private func finished(_ recording: ScreenNoteRecording) async -> Bool {
    do {
        try await recording.finish()
        return true
    } catch {
        return false
    }
}

/// What `operation` returns, or nil if it has not returned within `seconds`. An operation that never returns is left
/// waiting, so a hang fails its test instead of stopping the suite.
private func settled<Value: Sendable>(within seconds: TimeInterval,
                                      _ operation: @escaping @Sendable () async -> Value) async -> Value? {
    let first = First<Value?>()
    let timeout = Task {
        do { try await Task.sleep(for: .seconds(seconds)) } catch { return }
        first.resume(returning: nil)
    }
    defer { timeout.cancel() }
    return await withCheckedContinuation { continuation in
        first.set(continuation)
        Task { first.resume(returning: await operation()) }
    }
}

/// Resumes a continuation with the first value it is given.
private final class First<Value: Sendable>: Sendable {
    private let slot = Mutex<(continuation: CheckedContinuation<Value, Never>?, value: Value?)>((nil, nil))

    func set(_ continuation: CheckedContinuation<Value, Never>) {
        let value = slot.withLock { slot -> Value? in
            if let value = slot.value { return value }
            slot.continuation = continuation
            return nil
        }
        if let value { continuation.resume(returning: value) }
    }

    func resume(returning value: Value) {
        let continuation = slot.withLock { slot -> CheckedContinuation<Value, Never>? in
            guard slot.value == nil else { return nil }
            slot.value = value
            defer { slot.continuation = nil }
            return slot.continuation
        }
        continuation?.resume(returning: value)
    }
}
