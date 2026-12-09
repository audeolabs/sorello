import Foundation

/// Loads one of the keyboard's models (swipe typing, soft key edges, autocorrect) from a swipe bundle off the
/// main thread and hands it to its subscribers on the main thread. `ModelLoadSlot` decides when a load starts and
/// whether its result is installed (ARCHITECTURE.md, "Soft key edges"); the loader caches one process-wide source
/// (the keyboard extension's bundle) so later `KeyboardViewController` instances reuse it synchronously without
/// reloading or duplicating model memory. Each model has its own loader, so the models still load in parallel.
@MainActor
final class BundleModelLoader<Model: Sendable> {
    private struct Subscriber {
        var wanted: URL
        var install: @MainActor (Model?) -> Void
        var installedGeneration: Int?
    }

    private let defaultOwner = UUID()

    private var slot = ModelLoadSlot<URL>()
    private var cached: (source: URL, model: Model, generation: Int)?
    private var nextGeneration = 0
    private var subscribers: [UUID: Subscriber] = [:]

    nonisolated init() {}

    /// Single-owner convenience forwarding to `request(for:_:load:install:)`.
    func request(_ directory: URL?, load: @escaping @Sendable (SwipeBundle) -> Model?,
                 install: @escaping @MainActor (Model?) -> Void) {
        request(for: defaultOwner, directory, load: load, install: install)
    }

    /// `owner` wants the model from the bundle in `directory`, or none (nil). One process-wide source is cached at a
    /// time (all keyboard instances read the extension's bundle and shared settings):
    /// - When `directory` is already cached, `install(model)` runs synchronously for `owner` without starting another
    ///   load (and does nothing if `owner` already holds that generation).
    /// - When a load for `directory` is already in flight, `owner` subscribes to its result without starting a second
    ///   load.
    /// - When `directory` is nil or differs from the cached source, the cached model is dropped across every
    ///   subscriber that held it (`install(nil)`).
    /// - A bundle without a readable `bundle.json`, or a nil from `load`, installs nothing, and the next request loads
    ///   again.
    func request(for owner: UUID, _ directory: URL?, load: @escaping @Sendable (SwipeBundle) -> Model?,
                 install: @escaping @MainActor (Model?) -> Void) {
        let step = slot.request(directory)
        guard let directory else {
            dropAll(clearingCache: step.dropModel, callerOwner: owner, callerInstall: install)
            return
        }
        let previousGeneration: Int?
        if step.dropModel {
            dropAll(clearingCache: true, callerOwner: owner, callerInstall: install)
            // A drop callback may have re-entered `request(...)` with a newer source or nil.
            guard slot.wanted == directory else { return }
            previousGeneration = nil
        } else {
            previousGeneration = subscribers[owner]?.installedGeneration
        }
        subscribers[owner] = Subscriber(wanted: directory, install: install, installedGeneration: previousGeneration)
        if let cached, cached.source == directory {
            if previousGeneration != cached.generation {
                subscribers[owner]?.installedGeneration = cached.generation
                install(cached.model)
            }
            return
        }
        guard let ticket = step.load, slot.loading == ticket else { return }
        Task { [weak self] in
            let loaded = await Task.detached(priority: .userInitiated) {
                SwipeBundle.decoded(at: ticket.source).flatMap(load)
            }.value
            guard let self, self.slot.finish(ticket, loaded: loaded != nil), let loaded else { return }
            self.nextGeneration += 1
            let generation = self.nextGeneration
            self.cached = (source: ticket.source, model: loaded, generation: generation)
            for subOwner in Array(self.subscribers.keys) {
                guard self.cached?.generation == generation,
                      var subscriber = self.subscribers[subOwner],
                      subscriber.wanted == ticket.source,
                      subscriber.installedGeneration != generation else { continue }
                subscriber.installedGeneration = generation
                self.subscribers[subOwner] = subscriber
                subscriber.install(loaded)
            }
        }
    }

    /// Whether a background load is currently in flight.
    var isLoading: Bool { slot.loading != nil }

    /// Drops any cached model across every subscriber to free memory under pressure. An in-flight load is not
    /// installed when it completes unless the same source is requested again before then (in which case that single
    /// load is kept rather than starting a second concurrent load). Subsequent `request(for:_:load:install:)` calls
    /// reload normally once no load is in flight.
    func evict() {
        let step = slot.request(nil)
        dropAll(clearingCache: step.dropModel, callerOwner: nil, callerInstall: nil)
    }

    /// Stops notifying `owner` (called on controller deallocation) while keeping any cached model warm for the next
    /// controller in this process.
    func unregister(_ owner: UUID) {
        subscribers.removeValue(forKey: owner)
    }

    private func dropAll(clearingCache: Bool, callerOwner: UUID?,
                         callerInstall: (@MainActor (Model?) -> Void)?) {
        let prior = subscribers
        subscribers = [:]
        if clearingCache { cached = nil }
        for (subOwner, subscriber) in prior where subscriber.installedGeneration != nil {
            if let callerOwner, subOwner == callerOwner, let callerInstall {
                callerInstall(nil)
            } else {
                subscriber.install(nil)
            }
        }
    }
}
