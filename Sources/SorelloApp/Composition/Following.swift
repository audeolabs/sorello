import Observation

/// Runs `apply` now, and again after each change to anything observable it read, until `stop` is called. This is how
/// the composition keeps every window model, the pill and the shortcut monitor current with the stores and the
/// session: each loop reads its sources and writes its target, and never reads the target, so it cannot feed itself.
///
/// A loop can be paused while its window is closed so off-screen windows do no work; `resume()` synchronizes
/// immediately and re-arms observation. A change is applied on the next turn of the main actor, so several changes
/// made together are applied once.
@MainActor
final class Following {
    private var stopped = false
    private var paused = false
    private var generation: UInt64 = 0
    private let apply: @MainActor () -> Void

    init(_ apply: @escaping @MainActor () -> Void, paused: Bool = false) {
        self.apply = apply
        self.paused = paused
        if paused {
            apply()
        } else {
            run()
        }
    }

    /// Runs `apply` once immediately without changing whether observation is paused.
    func refresh() {
        guard !stopped else { return }
        apply()
    }

    /// Stops re-running on changes until `resume()`.
    func pause() {
        guard !stopped, !paused else { return }
        paused = true
        generation &+= 1
    }

    /// Synchronizes immediately and resumes tracking changes.
    func resume() {
        guard !stopped, paused else { return }
        paused = false
        generation &+= 1
        run()
    }

    /// No more updates after this.
    func stop() {
        stopped = true
        generation &+= 1
    }

    private func run() {
        guard !stopped, !paused else { return }
        let token = generation
        withObservationTracking(apply) { [weak self] in
            Task { @MainActor [weak self] in
                guard let self, self.generation == token else { return }
                self.run()
            }
        }
    }
}
