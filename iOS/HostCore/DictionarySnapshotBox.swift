import DictionaryKit
import Foundation
import Synchronization

/// The dictionary snapshot transcriptions decode with (contract: "Custom dictionary", Decoding): set on the main actor
/// after every change and read, from any thread, when a transcription starts. Until the first `set`, a read waits for
/// the library's load (`useLoaded`) and keeps what it made; it never holds the box while it waits, so a `set` meanwhile
/// is never delayed and never overwritten.
final class DictionarySnapshotBox: Sendable {
    private enum State {
        case empty
        case loading(@Sendable () -> DictionarySnapshot)
        case ready(DictionarySnapshot)
    }

    private let state = Mutex(State.empty)

    init() {}

    var current: DictionarySnapshot {
        let read = state.withLock { $0 }
        switch read {
        case .empty: return .empty
        case .ready(let snapshot): return snapshot
        case .loading(let load):
            let loaded = load()
            return state.withLock { state in
                if case .ready(let snapshot) = state { return snapshot }
                state = .ready(loaded)
                return loaded
            }
        }
    }

    func set(_ snapshot: DictionarySnapshot) {
        state.withLock { $0 = .ready(snapshot) }
    }

    /// What a read before the first `set` waits for. Ignored once a snapshot is set.
    func useLoaded(_ load: @escaping @Sendable () -> DictionarySnapshot) {
        state.withLock { state in
            if case .ready = state { return }
            state = .loading(load)
        }
    }
}
