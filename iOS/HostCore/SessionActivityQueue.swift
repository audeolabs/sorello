import Foundation

/// ActivityKit's calls for the session's activity, and nothing else: `LiveActivitySystem` (App) in the app, a fake in
/// the tests. `QueuedActivityBackend` decides when each is made.
@MainActor
protocol SessionActivitySystem: AnyObject {
    associatedtype Handle: AnyObject
    /// The user's Live Activities switch for the app.
    var areActivitiesEnabled: Bool { get }
    /// Hears that the switch changed.
    var onEnablementChanged: (@MainActor () -> Void)? { get set }
    /// Re-reads the switch once.
    func refreshEnablement()
    /// Every activity of the app's that exists now.
    func activities() -> [Handle]
    /// Requests an activity; throws when the system refuses.
    func request(_ content: SessionActivityContent) throws -> Handle
    func update(_ activity: Handle, _ content: SessionActivityContent, alert: SessionActivityAlert?) async
    /// Ends `activity` and removes it at once.
    func end(_ activity: Handle) async
    /// Returns true once `activity` has ended or been dismissed, by anyone; false if it stops reporting first.
    func removal(of activity: Handle) async -> Bool
}

/// `SessionActivityBackend` over ActivityKit's calls (ARCHITECTURE.md, "Live Activity"). They are asynchronous; they
/// run one after another, in the order the driver made them, and each acts on the activity as it is when its turn
/// comes.
@MainActor
final class QueuedActivityBackend<System: SessionActivitySystem>: SessionActivityBackend {
    private let system: System
    private var activity: System.Handle?
    private var queue: Task<Void, Never>?
    /// Calls queued and not yet finished.
    private var pending = 0
    var onRemoved: (@MainActor () -> Void)?
    var onStartRefused: (@MainActor () -> Void)?
    /// Counts the driver's starts and ends, as they are asked for, not as their queued calls run. An activity reports
    /// its removal only while the count is still the one its start was asked under: once the driver has asked to end
    /// it, or started another, it is on its way out and never reports.
    private var epoch = 0

    init(system: System) {
        self.system = system
    }

    var areActivitiesEnabled: Bool { system.areActivitiesEnabled }

    var onEnablementChanged: (@MainActor () -> Void)? {
        get { system.onEnablementChanged }
        set { system.onEnablementChanged = newValue }
    }

    func refreshEnablement() {
        system.refreshEnablement()
    }

    func endLeftovers() {
        // Taken now, so an activity this run starts later is never among them.
        let leftovers = system.activities()
        guard !leftovers.isEmpty else { return }
        enqueue { [system] in
            for leftover in leftovers { await system.end(leftover) }
        }
    }

    /// With nothing queued, the request is made now and its refusal returned. Behind an end still in flight (a leftover
    /// at launch, the previous session's) it waits its turn, so the ended activity no longer counts against the
    /// system's limit. It is made then only if the driver has asked for no end or start since, and its refusal is
    /// reported (`onStartRefused`).
    func start(_ content: SessionActivityContent) -> Bool {
        epoch += 1
        let epoch = epoch
        guard pending > 0 else { return request(content, epoch) }
        enqueue { [weak self] in
            guard let self, self.epoch == epoch else { return }
            if !self.request(content, epoch) { self.onStartRefused?() }
        }
        return true
    }

    func update(_ content: SessionActivityContent, alert: SessionActivityAlert?) {
        enqueue { [weak self] in
            guard let self, let activity = self.activity else { return }
            await self.system.update(activity, content, alert: alert)
        }
    }

    func end() {
        epoch += 1
        enqueue { [weak self] in
            guard let self, let activity = self.activity else { return }
            self.activity = nil
            await self.system.end(activity)
        }
    }

    func settle() async -> Bool {
        while let queue {
            await queue.value
            if pending == 0 { break }
        }
        return activity != nil
    }

    private func request(_ content: SessionActivityContent, _ epoch: Int) -> Bool {
        do {
            let activity = try system.request(content)
            self.activity = activity
            watch(activity, epoch)
            return true
        } catch {
            return false
        }
    }

    /// Reports an activity that ends or is dismissed while the driver still counts it as shown: the user removed it
    /// from the Lock Screen, or the system ended it. One the driver has since asked to end, or replaced, is not
    /// reported, whether its queued end has run yet or not (`epoch`).
    private func watch(_ activity: System.Handle, _ epoch: Int) {
        Task { @MainActor [weak self, system] in
            guard await system.removal(of: activity) else { return }
            guard let self, self.epoch == epoch else { return }
            self.epoch += 1
            if self.activity === activity { self.activity = nil }
            self.onRemoved?()
        }
    }

    private func enqueue(_ work: @escaping @MainActor () async -> Void) {
        let previous = queue
        pending += 1
        queue = Task { @MainActor in
            await previous?.value
            await work()
            self.pending -= 1
        }
    }
}
