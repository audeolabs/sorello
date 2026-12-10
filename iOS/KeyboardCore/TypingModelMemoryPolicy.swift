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
/// - When an in-keyboard dictation starts, only transient context caches are cleared (and the corrector's buffers
///   released): the models stay loaded for the words typed after it.
/// - When the dictation during which a warning evicted the models ends with the keyboard still shown, the models are
///   requested again, so swipe, soft key edges and autocorrect come back without hiding and showing the keyboard.
struct TypingModelMemoryPolicy: Equatable, Sendable {
    enum Action: Equatable, Sendable {
        /// Clear transient in-memory caches (`Autocorrector.forgetContext()`, `TapPrior.clear()`) while keeping
        /// loaded typing models active.
        case clearCachesOnly
        /// Clear caches and evict all shared typing models across every controller (`BundleModelLoader.evict()`).
        case evictModels
    }

    /// What to do when an in-keyboard dictation ends.
    enum DictationEndAction: Equatable, Sendable {
        case none
        /// Request the evicted typing models again, as `viewWillAppear` does.
        case reloadModels
    }

    /// Controllers currently visible (`viewWillAppear` through `viewDidDisappear` or `deinit`).
    private(set) var visibleControllers: Set<UUID> = []
    /// A memory warning evicted the models while a controller was visible and a dictation ran, and nothing has requested
    /// them since: the dictation's end, or the last controller's hiding (the next appearance requests them), clears it.
    private(set) var evictedDuringDictation = false

    init() {}

    mutating func didAppear(_ owner: UUID) {
        visibleControllers.insert(owner)
    }

    mutating func didHide(_ owner: UUID) {
        visibleControllers.remove(owner)
        if visibleControllers.isEmpty { evictedDuringDictation = false }
    }

    /// What to do with shared typing models when `didReceiveMemoryWarning()` arrives.
    mutating func actionOnMemoryWarning(dictationRunning: Bool) -> Action {
        if visibleControllers.isEmpty { return .evictModels }
        if dictationRunning {
            evictedDuringDictation = true
            return .evictModels
        }
        return .clearCachesOnly
    }

    /// What to do when an in-keyboard dictation starts: clear the caches, keep the models.
    func actionOnDictationStart() -> Action { .clearCachesOnly }

    /// What to do when an in-keyboard dictation ends, `keyboardShown` false when it ended because the keyboard is hiding:
    /// reload the models a warning evicted during it, once, if the keyboard is still shown.
    mutating func actionOnDictationEnd(keyboardShown: Bool) -> DictationEndAction {
        defer { evictedDuringDictation = false }
        return evictedDuringDictation && keyboardShown && !visibleControllers.isEmpty ? .reloadModels : .none
    }
}
