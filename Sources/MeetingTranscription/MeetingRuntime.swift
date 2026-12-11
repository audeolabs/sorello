import DictationCore
import Foundation
import Observation
import Synchronization
import TextRules

/// Owns a meeting's state and does what `MeetingState.reduce` decides (ARCHITECTURE.md, section 15, "The runtime").
///
/// It feeds events to `reduce`, performs the effects that come back, and turns what the ports report into events.
/// Audio never passes through the state, and is read off the main actor. Decisions are the reducer's; cleanup is the
/// runtime's: no path leaves the microphone or the stream held.
@MainActor
@Observable
public final class MeetingRuntime {
    /// All of the meeting's state. Observable, so the app can follow it.
    public private(set) var state = MeetingState()

    @ObservationIgnored private let ports: MeetingPorts
    @ObservationIgnored private let request: @MainActor () -> MeetingCaptureRequest
    @ObservationIgnored private let rules: @MainActor () -> TextRuleOptions
    /// Each attempt's readiness check, until it answers.
    @ObservationIgnored private var checks: [UInt64: Task<Void, Never>] = [:]
    /// One task per attempt whose capture was asked for: it starts the capture, reads it, and releases it.
    @ObservationIgnored private var captures: [UInt64: Task<Void, Never>] = [:]
    /// The captures that came back and are being read.
    @ObservationIgnored private var running: [UInt64: any MeetingAudioCapture] = [:]
    @ObservationIgnored private var stops: [UInt64: Task<Void, Never>] = [:]
    @ObservationIgnored private var limits: [UInt64: Task<Void, Never>] = [:]
    @ObservationIgnored private let transcriptions = Transcriptions()
    @ObservationIgnored private var lastTurn: UInt64 = 0

    /// The app chooses whether to keep a draft. A nil value retires the previous draft.
    @ObservationIgnored public var checkpoint: @MainActor (Meeting?) -> Void = { _ in }

    public func restore(_ draft: MeetingDraft) {
        send(.restore(draft, at: ports.clock.now, date: ports.date()))
        lastTurn = max(lastTurn, UInt64(state.meeting?.lines.count ?? 0))
    }

    public func exported(_ snapshot: Meeting) { send(.exported(snapshot)) }

    /// - Parameters:
    ///   - request: The capture request; read once when each capture starts, and kept for it.
    ///   - rules: The user's text rules; read once when each capture starts, and kept for its lines.
    public init(ports: MeetingPorts, request: @escaping @MainActor () -> MeetingCaptureRequest,
                rules: @escaping @MainActor () -> TextRuleOptions) {
        self.ports = ports
        self.request = request
        self.rules = rules
    }

    /// Start, or Resume: asks the app whether a meeting can start, and starts hearing it if it can.
    public func start() { send(.startPressed) }

    /// Stops hearing. Turns in progress end and are still transcribed.
    public func stop() { send(.stopPressed) }

    /// Forgets the meeting and cancels every transcription under way. Does nothing while starting or listening.
    public func clear() { send(.clearPressed) }

    /// The session was locked or switched away, or the Mac is going to sleep: stops hearing, and nothing resumes by
    /// itself.
    public func systemInterrupted() { send(.systemInterrupted) }

    /// Stops hearing and returns once the microphone and the stream of every capture there was when it was called are
    /// released, a capture still starting included. A capture started after that is not waited for. For quitting.
    public func shutdown() async {
        send(.stopPressed)
        for capture in Array(captures.values) { await capture.value }
    }

    // MARK: Events and effects

    private func send(_ event: MeetingEvent) {
        for effect in MeetingState.reduce(&state, event) { perform(effect) }
    }

    private func perform(_ effect: MeetingEffect) {
        switch effect {
        case .checkReadiness(let attempt):
            checks[attempt] = Task {
                let readiness = await ports.readiness()
                checks[attempt] = nil
                if !Task.isCancelled { send(.readiness(attempt: attempt, readiness)) }
            }
        case .startCapture(let attempt):
            let request = request(), rules = rules()
            captures[attempt] = Task { await capture(attempt, request: request, rules: rules) }
        case .stopCapture(let attempt):
            limits.removeValue(forKey: attempt)?.cancel()
            if let capture = running[attempt] {
                if stops[attempt] == nil { stops[attempt] = Task { await capture.stop() } }
            } else {
                // The attempt is abandoned: its check, or its start (see `capture(_:request:rules:)`), is cancelled.
                checks.removeValue(forKey: attempt)?.cancel()
                captures[attempt]?.cancel()
            }
        case .armLimit(let attempt):
            let clock = ports.clock
            limits[attempt] = Task {
                do { try await clock.sleep(for: MeetingLimits.longest) } catch { return }
                send(.limitReached(attempt: attempt))
            }
        case .forget:
            transcriptions.cancelAll()
            checkpoint(nil)
        case .checkpoint:
            checkpoint(state.meeting?.isSaved == false ? state.meeting : nil)
        }
    }

    /// One capture's life: start it, read it until its audio finishes, release it, and report its end. The task is
    /// cancelled only when its attempt is abandoned while starting: then what comes back is released, and reported to
    /// no one.
    private func capture(_ attempt: UInt64, request: MeetingCaptureRequest, rules: TextRuleOptions) async {
        defer { captures[attempt] = nil }
        let capture: any MeetingAudioCapture
        do throws(MeetingCaptureFailure) {
            capture = try await ports.capture.start(request)
        } catch {
            if !Task.isCancelled { send(.captureFailed(attempt: attempt, error)) }
            return
        }
        guard !Task.isCancelled else {
            await capture.stop()
            return
        }
        running[attempt] = capture
        send(.captureStarted(attempt: attempt, at: ports.clock.now, date: ports.date()))
        await Self.read(capture, attempt: attempt, rules: rules, speech: ports.speech, transcriptions: transcriptions,
                        runtime: self)
        if let stop = stops[attempt] { await stop.value } else { await capture.stop() }
        running[attempt] = nil
        stops[attempt] = nil
        limits.removeValue(forKey: attempt)?.cancel()
        send(.captureEnded(attempt: attempt))
    }

    /// Reads a capture's audio off the main actor, cuts each side into turns, and transcribes each turn. Returns once
    /// the audio has finished and every turn's beginning has been reported.
    @concurrent
    private nonisolated static func read(_ capture: any MeetingAudioCapture, attempt: UInt64, rules: TextRuleOptions,
                                         speech: any MeetingSpeech, transcriptions: Transcriptions,
                                         runtime: MeetingRuntime) async {
        var detectors: [MeetingSpeaker: TurnDetector] = [.me: TurnDetector(), .them: TurnDetector()]
        var open: [MeetingSpeaker: UInt64] = [:]

        func handle(_ events: [TurnEvent], of speaker: MeetingSpeaker) async {
            for event in events {
                switch event {
                case .began(let time):
                    open[speaker] = await runtime.begin(attempt: attempt, speaker: speaker, at: time)
                case .ended(let turn):
                    guard let id = open.removeValue(forKey: speaker) else { continue }
                    transcriptions.start(id) {
                        let result: Result<String, SpeechFailure>
                        do throws(SpeechFailure) {
                            let heard = try await speech.transcribe(turn.samples, speaker: speaker)
                            result = .success(MeetingText.line(heard, rules: rules))
                        } catch {
                            result = .failure(error)
                        }
                        await runtime.heard(id, result)
                    }
                }
            }
        }

        for await audio in capture.audio {
            let other: MeetingSpeaker = audio.speaker == .me ? .them : .me
            let end = audio.time + Double(audio.samples.count) / AudioFormat.sampleRate
            await handle(detectors[audio.speaker]!.append(audio.samples, at: audio.time), of: audio.speaker)
            await handle(detectors[other]!.advance(to: end - 1), of: other)
        }
        for speaker in MeetingSpeaker.allCases { await handle(detectors[speaker]!.finish(), of: speaker) }
    }

    private func begin(attempt: UInt64, speaker: MeetingSpeaker, at time: TimeInterval) -> UInt64 {
        lastTurn += 1
        send(.turnBegan(id: lastTurn, attempt: attempt, speaker: speaker, at: time))
        return lastTurn
    }

    private func heard(_ id: UInt64, _ result: Result<String, SpeechFailure>) {
        transcriptions.finished(id)
        switch result {
        case .success(let text): send(.turnHeard(id: id, text: text))
        case .failure(let failure): send(.turnFailed(id: id, failure))
        }
    }
}

/// The transcriptions under way, so `forget` can cancel them. Each is registered under the lock before it can finish.
private final class Transcriptions: Sendable {
    private let tasks = Mutex<[UInt64: Task<Void, Never>]>([:])

    func start(_ id: UInt64, _ work: @escaping @Sendable () async -> Void) {
        tasks.withLock { $0[id] = Task.detached(operation: work) }
    }

    func finished(_ id: UInt64) {
        _ = tasks.withLock { $0.removeValue(forKey: id) }
    }

    func cancelAll() {
        tasks.withLock { tasks in
            for task in tasks.values { task.cancel() }
            tasks.removeAll()
        }
    }
}
