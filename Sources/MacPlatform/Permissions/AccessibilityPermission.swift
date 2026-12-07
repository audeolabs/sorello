import AppKit
import ApplicationServices
import DictationCore
import Synchronization

/// Whether Sorello is trusted for Accessibility, which the shortcuts and the paste need. Trust is granted by the
/// user in System Settings (with the drag card, `PermissionPanel.Controller`); nothing here ever prompts.
public struct AccessibilityPermission: Sendable {
    /// How often `changes()` reads the trust while Accessibility is not yet granted. Once granted, polling stops so
    /// macOS App Nap can engage, and changes are driven by `com.apple.accessibility.api` and app activation.
    public static let pollInterval: TimeInterval = 1
    /// Short follow-up check after `com.apple.accessibility.api`, which macOS can post slightly before
    /// `AXIsProcessTrusted()` reflects the updated TCC state.
    static let notificationSettleDelay: TimeInterval = 0.25

    enum WakeReason: Sendable {
        case distributed
        case active
    }

    typealias WakeObserver = @Sendable (@escaping @Sendable (WakeReason) -> Void) -> @Sendable () -> Void

    static let accessibilityNotificationName = Notification.Name("com.apple.accessibility.api")

    private let clock: any SessionClock
    private let trusted: @Sendable () -> Bool
    private let observeWakeups: WakeObserver
    private let manualWakeups = ManualWakeHub()

    public init(clock: any SessionClock = SystemSessionClock()) {
        self.init(clock: clock, isTrusted: { AXIsProcessTrusted() }, observeWakeups: Self.systemWakeups())
    }

    init(clock: any SessionClock, isTrusted: @escaping @Sendable () -> Bool,
         observeWakeups: @escaping WakeObserver = AccessibilityPermission.systemWakeups()) {
        self.clock = clock
        trusted = isTrusted
        self.observeWakeups = observeWakeups
    }

    /// Whether the process is trusted now.
    public var isTrusted: Bool { trusted() }

    /// Wakes any active `changes()` stream to re-read trust immediately (for example after an on-demand check when
    /// a menu or window opens), so a missed revocation notification still puts the stream back into untrusted polling.
    public func recheck() {
        manualWakeups.signal()
    }

    /// The trust now, then each time it changes. Polls while untrusted so a grant made in System Settings takes
    /// effect at once; once granted, stops polling and listens for `com.apple.accessibility.api` and app activation
    /// so the idle app can enter App Nap. Stops observing when the consumer stops iterating.
    public func changes() -> AsyncStream<Bool> {
        let (clock, trusted, observeWakeups, manualWakeups) = (clock, trusted, observeWakeups, manualWakeups)
        let (stream, continuation) = AsyncStream.makeStream(of: Bool.self, bufferingPolicy: .bufferingNewest(1))
        let channel = WakeChannel()
        let stopObserving = observeWakeups { reason in
            channel.signal(reason)
        }
        let manualToken = manualWakeups.register {
            channel.signal(.active)
        }
        let task = Task {
            defer {
                manualWakeups.unregister(manualToken)
                stopObserving()
                channel.finish()
            }
            var last = trusted()
            continuation.yield(last)
            while !Task.isCancelled {
                // Trusted: no periodic timer so macOS App Nap stays active; wake only on notifications.
                // Untrusted: poll at `pollInterval`, waking early if a notification arrives first.
                let timeout: TimeInterval? = last ? nil : Self.pollInterval
                let outcome = await channel.next(timeout: timeout, clock: clock)
                guard !Task.isCancelled, case .woke(let reason) = outcome else { break }
                let now = trusted()
                if now != last {
                    last = now
                    continuation.yield(now)
                    continue
                }
                if reason == .distributed {
                    do { try await clock.sleep(for: Self.notificationSettleDelay) } catch { break }
                    let settled = trusted()
                    if settled != last {
                        last = settled
                        continuation.yield(settled)
                    }
                }
            }
            continuation.finish()
        }
        continuation.onTermination = { _ in
            task.cancel()
            manualWakeups.unregister(manualToken)
            stopObserving()
            channel.finish()
        }
        return stream
    }

    /// Opens the Accessibility pane of System Settings.
    @MainActor
    public func openSettings() {
        PrivacyPermission.accessibility.openSettings()
    }

    /// Shows this copy of the app in Finder, for adding it to the list by hand after a stale entry was removed.
    @MainActor
    public func revealAppInFinder(_ appURL: URL = Bundle.main.bundleURL) {
        NSWorkspace.shared.activateFileViewerSelecting([appURL])
    }

    static func systemWakeups(notificationName: Notification.Name = accessibilityNotificationName) -> WakeObserver {
        { notify in
            final class DistributedReceiver: NSObject, @unchecked Sendable {
                // Safe: immutable Sendable closure invoked only by DistributedNotificationCenter.
                private let notify: @Sendable () -> Void
                init(_ notify: @escaping @Sendable () -> Void) { self.notify = notify }
                @objc func handle(_ notification: Notification) { notify() }
            }
            let receiver = DistributedReceiver { notify(.distributed) }
            // `.deliverImmediately` ensures revocations arrive even while the menu-bar app is inactive (AppKit
            // suspends default distributed-notification delivery once an app resigns active).
            DistributedNotificationCenter.default().addObserver(
                receiver,
                selector: #selector(DistributedReceiver.handle(_:)),
                name: notificationName,
                object: nil,
                suspensionBehavior: .deliverImmediately)
            let active = NotificationCenter.default.addObserver(
                forName: NSApplication.didBecomeActiveNotification, object: nil, queue: nil) { _ in
                notify(.active)
            }
            final class Tokens: @unchecked Sendable {
                // Safe: guarded by `removed` mutex; tokens are only read once when removing observers.
                let distributed: DistributedReceiver
                let active: any NSObjectProtocol
                let removed = Mutex(false)
                init(_ distributed: DistributedReceiver, _ active: any NSObjectProtocol) {
                    self.distributed = distributed
                    self.active = active
                }
                func remove() {
                    guard removed.withLock({ flag in
                        if flag { return false }
                        flag = true
                        return true
                    }) else { return }
                    DistributedNotificationCenter.default().removeObserver(distributed)
                    NotificationCenter.default.removeObserver(active)
                }
            }
            let tokens = Tokens(receiver, active)
            return { tokens.remove() }
        }
    }
}

/// Coalescing notification wake channel supporting both indefinite waits (when trusted) and timed poll waits (when
/// untrusted), with clean cancellation and zero lost wakeups.
private final class WakeChannel: Sendable {
    enum Outcome: Sendable {
        case woke(AccessibilityPermission.WakeReason?)
        case finished
    }

    private struct State {
        var pending: AccessibilityPermission.WakeReason?
        var finished = false
        var waiter: (id: UInt64, continuation: CheckedContinuation<Outcome, Never>)?
        var timedOutID: UInt64 = 0
        var nextID: UInt64 = 0
    }

    private let state = Mutex(State())

    func signal(_ reason: AccessibilityPermission.WakeReason) {
        let waiter = state.withLock { state -> CheckedContinuation<Outcome, Never>? in
            guard !state.finished else { return nil }
            if let current = state.waiter {
                state.waiter = nil
                return current.continuation
            }
            // Prefer keeping `.distributed` over `.active` if coalescing so the settle check still runs.
            if state.pending != .distributed { state.pending = reason }
            return nil
        }
        waiter?.resume(returning: .woke(reason))
    }

    func finish() {
        let waiter = state.withLock { state -> CheckedContinuation<Outcome, Never>? in
            state.finished = true
            state.pending = nil
            defer { state.waiter = nil }
            return state.waiter?.continuation
        }
        waiter?.resume(returning: .finished)
    }

    func next(timeout: TimeInterval?, clock: any SessionClock) async -> Outcome {
        let waitID = state.withLock { state -> UInt64 in
            state.nextID &+= 1
            return state.nextID
        }
        let timer: Task<Void, Never>? = timeout.map { interval in
            Task { [weak self, clock] in
                do { try await clock.sleep(for: interval) } catch { return }
                self?.wakeIfWaiting(id: waitID, outcome: .woke(nil))
            }
        }
        defer { timer?.cancel() }

        return await withTaskCancellationHandler {
            await withCheckedContinuation { (continuation: CheckedContinuation<Outcome, Never>) in
                let immediate: Outcome? = self.state.withLock { state in
                    if state.finished || Task.isCancelled { return .finished }
                    if let pending = state.pending {
                        state.pending = nil
                        return .woke(pending)
                    }
                    if state.timedOutID == waitID { return .woke(nil) }
                    state.waiter = (waitID, continuation)
                    return nil
                }
                if let immediate { continuation.resume(returning: immediate) }
            }
        } onCancel: {
            timer?.cancel()
            self.wakeIfWaiting(id: waitID, outcome: .finished)
        }
    }

    private func wakeIfWaiting(id: UInt64, outcome: Outcome) {
        let waiter = state.withLock { state -> CheckedContinuation<Outcome, Never>? in
            if let current = state.waiter, current.id == id {
                state.waiter = nil
                return current.continuation
            }
            if case .woke(nil) = outcome, state.nextID == id {
                state.timedOutID = id
            }
            return nil
        }
        waiter?.resume(returning: outcome)
    }
}

/// Per-instance hub forwarding `AccessibilityPermission.recheck()` calls to any live `changes()` streams.
private final class ManualWakeHub: Sendable {
    private struct State {
        var nextID: UInt64 = 0
        var listeners: [UInt64: @Sendable () -> Void] = [:]
    }

    private let state = Mutex(State())

    func register(_ handler: @escaping @Sendable () -> Void) -> UInt64 {
        state.withLock { state in
            state.nextID &+= 1
            state.listeners[state.nextID] = handler
            return state.nextID
        }
    }

    func unregister(_ id: UInt64) {
        _ = state.withLock { $0.listeners.removeValue(forKey: id) }
    }

    func signal() {
        let handlers = state.withLock { Array($0.listeners.values) }
        for handler in handlers { handler() }
    }
}
