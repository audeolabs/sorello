#if SORELLO_KEYBOARD_DICTATION
import Foundation

/// Process-wide ownership of the shared in-keyboard `SpeechEngine` across `KeyboardViewController` instances
/// (ARCHITECTURE.md, "In-keyboard dictation (experiment)", Transcription). Pure, tested.
///
/// iOS can keep an outgoing keyboard controller alive while creating the next across app switches. Sharing one
/// `KeyboardSpeech` prevents concurrent `SpeechEngine` preparations, while this tracker ensures:
/// - a late or repeated `hide()` from an outgoing controller never releases an engine another controller holds;
/// - an idle `didReceiveMemoryWarning()` delivered to a hidden controller never cools or releases a running dictation;
/// - once the last holding controller hides (or a warning arrives with no dictation running), the engine is released.
struct KeyboardSpeechOwnership: Equatable, Sendable {
    /// Controllers that have started an attempt since they last hid or were cleared by an idle memory warning.
    private(set) var holders: Set<UUID> = []
    /// Controllers with a dictation attempt actively using the shared engine.
    private(set) var running: Set<UUID> = []

    init() {}

    /// `owner` started a dictation attempt: holds the engine and marks an attempt active.
    mutating func beginAttempt(owner: UUID) {
        holders.insert(owner)
        running.insert(owner)
    }

    /// `owner`'s dictation attempt ended (finished, failed or cancelled), while `owner` remains visible so the engine
    /// stays warm for its next tap.
    mutating func endAttempt(owner: UUID) {
        running.remove(owner)
    }

    /// `owner` hid (or deallocated): drops its claim and returns true if it held a claim and no other controller still
    /// holds the engine, so the engine should be released. A repeated hide for an owner that no longer holds returns
    /// false.
    @discardableResult
    mutating func relinquish(owner: UUID) -> Bool {
        running.remove(owner)
        guard holders.remove(owner) != nil else { return false }
        return holders.isEmpty
    }

    /// A memory warning arrived: returns true if no controller is running a dictation, clearing idle holders so the
    /// engine can be released once its work drains. Returns false while any controller has an active attempt.
    @discardableResult
    mutating func releaseIfIdle() -> Bool {
        guard running.isEmpty else { return false }
        holders.removeAll()
        return true
    }
}

/// Coordinates one process-wide speech engine instance across `KeyboardViewController` instances using
/// `KeyboardSpeechOwnership`, `KeyboardEngineWarmth`, and `KeyboardWorkLine`. Parameterized over `Engine` so host
/// tests drive the exact production lifecycle without a model file.
@MainActor
final class KeyboardSpeechCoordinator<Engine: AnyObject> {
    private let makeEngine: () -> Engine
    private let waitForModelWork: (Engine) async -> Void

    private(set) var engine: Engine?
    private var warmth = KeyboardEngineWarmth()
    private var ownership = KeyboardSpeechOwnership()
    private let work = KeyboardWorkLine()
    /// Identity of the engine whose release is already queued on `work`, so repeated memory warnings queue nothing.
    private var releasingEngine: ObjectIdentifier?

    init(makeEngine: @escaping () -> Engine, waitForModelWork: @escaping (Engine) async -> Void) {
        self.makeEngine = makeEngine
        self.waitForModelWork = waitForModelWork
    }

    /// An engine is loaded and prepared, and not on its way out: an attempt now starts warm.
    var isWarm: Bool { warmth.isWarm }

    /// Whether any controller currently has an active dictation attempt on this coordinator.
    var isAttemptRunning: Bool { !ownership.running.isEmpty }

    /// `owner` started a dictation attempt.
    func beginAttempt(owner: UUID) {
        ownership.beginAttempt(owner: owner)
    }

    /// `owner`'s dictation attempt ended without a transcription task to drain.
    func endAttempt(owner: UUID) {
        ownership.endAttempt(owner: owner)
    }

    /// The engine for `owner`'s attempt, once every earlier attempt's model work and every queued release have ended:
    /// the loaded one, or a new one. Returns nil (making nothing) if the calling task was cancelled or `owner` is no
    /// longer running an attempt (e.g. hid or deallocated while waiting).
    func engineWhenFree(for owner: UUID) async -> Engine? {
        guard await work.waitUntilFree(), !Task.isCancelled, ownership.running.contains(owner) else { return nil }
        if let engine { return engine }
        let created = makeEngine()
        engine = created
        releasingEngine = nil
        warmth.made(ObjectIdentifier(created))
        return created
    }

    /// `engine` prepared successfully.
    func prepared(_ engine: Engine) {
        warmth.prepared(ObjectIdentifier(engine))
    }

    /// `owner`'s attempt ended: the next waits until `ended` is done and the engine's model work has drained.
    func attemptEnding(after ended: Task<Void, Never>, owner: UUID) {
        ownership.endAttempt(owner: owner)
        let engine = self.engine
        let waitForModelWork = self.waitForModelWork
        work.then {
            await ended.value
            if let engine { await waitForModelWork(engine) }
        }
    }

    /// `owner` hid or deallocated: releases the engine once its work has ended if no other controller holds it.
    func relinquish(owner: UUID) {
        guard ownership.relinquish(owner: owner) else { return }
        release()
    }

    /// A memory warning arrived: releases the engine once its work has ended if no controller is running a dictation.
    func releaseIfIdle() {
        guard ownership.releaseIfIdle() else { return }
        release()
    }

    /// Queues one release of the current engine once any preparation or model work has ended. Idempotent per engine.
    private func release() {
        guard let engine = self.engine else { return }
        let identity = ObjectIdentifier(engine)
        guard releasingEngine != identity else { return }
        releasingEngine = identity
        warmth.releaseRequested(identity)
        let waitForModelWork = self.waitForModelWork
        work.then { [weak self] in
            await waitForModelWork(engine)
            guard let self else { return }
            if self.releasingEngine == identity { self.releasingEngine = nil }
            // Only the engine this release was asked for; one made since stays.
            if self.warmth.released(identity) { self.engine = nil }
        }
    }
}
#endif
