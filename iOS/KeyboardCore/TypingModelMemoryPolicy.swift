import Foundation

/// Decides how the keyboard responds to `didReceiveMemoryWarning()` for its shared typing models (`SwipeEngine`,
/// `TapModel`/`TapPrior`, `Autocorrector`) across `KeyboardViewController` instances
/// (ARCHITECTURE.md, "Swipe typing", Bundle). Pure, tested.
///
/// - When no keyboard controller is visible, evicting all typing models frees memory with zero user impact because
///   `viewWillAppear` reloads them before the keyboard is shown again.
/// - When a controller is visible and an in-keyboard dictation is running, evicting typing models frees headroom
///   against Jetsam while the user is speaking rather than typing.
/// - When a controller is visible and no dictation is running (active typing, including in the shipping keyboard
///   without dictation), only transient context caches are cleared so swipe, soft key edges, and autocorrect never
///   silently turn off mid-sentence on a system-wide memory warning.
struct TypingModelMemoryPolicy: Equatable, Sendable {
    enum Action: Equatable, Sendable {
        /// Clear transient in-memory caches (`Autocorrector.forgetContext()`, `TapPrior.clear()`) while keeping
        /// loaded typing models active.
        case clearCachesOnly
        /// Clear caches and evict all shared typing models across every controller (`BundleModelLoader.evict()`).
        case evictModels
    }

    /// Controllers currently visible (`viewWillAppear` through `viewDidDisappear` or `deinit`).
    private(set) var visibleControllers: Set<UUID> = []

    init() {}

    mutating func didAppear(_ owner: UUID) {
        visibleControllers.insert(owner)
    }

    mutating func didHide(_ owner: UUID) {
        visibleControllers.remove(owner)
    }

    /// What to do with shared typing models when `didReceiveMemoryWarning()` arrives.
    func actionOnMemoryWarning(dictationRunning: Bool) -> Action {
        if visibleControllers.isEmpty || dictationRunning { return .evictModels }
        return .clearCachesOnly
    }
}
