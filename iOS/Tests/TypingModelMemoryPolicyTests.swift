import Foundation

/// `TypingModelMemoryPolicy`: tiered memory-warning shedding for shared typing models across
/// `KeyboardViewController` instances (ARCHITECTURE.md, "Swipe typing", Bundle).
enum TypingModelMemoryPolicyTests {
    static var tests: [TestCase] {
        [
            ("hiddenKeyboardEvictsModelsOnWarning", testHiddenKeyboardEvictsModelsOnWarning),
            ("visibleTypingKeyboardClearsCachesOnly", testVisibleTypingKeyboardClearsCachesOnly),
            ("visibleDictatingKeyboardEvictsModels", testVisibleDictatingKeyboardEvictsModels),
            ("overlappingControllersStayProtectedWhileAnyIsVisible", testOverlappingControllersStayProtectedWhileAnyIsVisible),
            ("repeatedAppearAndHideAreIdempotent", testRepeatedAppearAndHideAreIdempotent),
            ("dictationStartClearsCachesOnly", testDictationStartClearsCachesOnly),
            ("dictationEndReloadsModelsEvictedWhileVisible", testDictationEndReloadsModelsEvictedWhileVisible),
            ("dictationEndWithoutEvictionDoesNothing", testDictationEndWithoutEvictionDoesNothing),
            ("dictationEndingAsTheKeyboardHidesLeavesTheReloadToItsAppearance",
             testDictationEndingAsTheKeyboardHidesLeavesTheReloadToItsAppearance),
        ]
    }

    private static func testHiddenKeyboardEvictsModelsOnWarning() {
        var policy = TypingModelMemoryPolicy()
        TestSupport.expectEqual(policy.actionOnMemoryWarning(dictationRunning: false), .evictModels)
        TestSupport.expectEqual(policy.actionOnMemoryWarning(dictationRunning: true), .evictModels)
        let a = UUID()
        policy.didAppear(a)
        policy.didHide(a)
        TestSupport.expect(policy.visibleControllers.isEmpty, "controller stayed visible after hide")
        TestSupport.expectEqual(policy.actionOnMemoryWarning(dictationRunning: false), .evictModels)
    }

    private static func testVisibleTypingKeyboardClearsCachesOnly() {
        var policy = TypingModelMemoryPolicy()
        let a = UUID()
        policy.didAppear(a)
        TestSupport.expectEqual(policy.actionOnMemoryWarning(dictationRunning: false), .clearCachesOnly)
    }

    private static func testVisibleDictatingKeyboardEvictsModels() {
        var policy = TypingModelMemoryPolicy()
        let a = UUID()
        policy.didAppear(a)
        TestSupport.expectEqual(policy.actionOnMemoryWarning(dictationRunning: true), .evictModels)
        // Once dictation ends while the keyboard stays visible, typing is protected again.
        TestSupport.expectEqual(policy.actionOnMemoryWarning(dictationRunning: false), .clearCachesOnly)
    }

    private static func testOverlappingControllersStayProtectedWhileAnyIsVisible() {
        var policy = TypingModelMemoryPolicy()
        let a = UUID(), b = UUID()
        policy.didAppear(a)
        policy.didAppear(b)
        // Outgoing controller A hides while B is visible and typing: must not evict B's typing models.
        policy.didHide(a)
        TestSupport.expectEqual(policy.visibleControllers, [b])
        TestSupport.expectEqual(policy.actionOnMemoryWarning(dictationRunning: false), .clearCachesOnly)
        // Still evicts if B is actively dictating.
        TestSupport.expectEqual(policy.actionOnMemoryWarning(dictationRunning: true), .evictModels)
        // Once B hides, all controllers are hidden and warnings evict cleanly.
        policy.didHide(b)
        TestSupport.expect(policy.visibleControllers.isEmpty, "visible set not empty after B hid")
        TestSupport.expectEqual(policy.actionOnMemoryWarning(dictationRunning: false), .evictModels)
    }

    private static func testRepeatedAppearAndHideAreIdempotent() {
        var policy = TypingModelMemoryPolicy()
        let a = UUID()
        policy.didHide(a)
        TestSupport.expectEqual(policy.actionOnMemoryWarning(dictationRunning: false), .evictModels)
        policy.didAppear(a)
        policy.didAppear(a)
        TestSupport.expectEqual(policy.visibleControllers, [a])
        policy.didHide(a)
        policy.didHide(a)
        TestSupport.expect(policy.visibleControllers.isEmpty, "repeated hide left controller visible")
    }

    private static func testDictationStartClearsCachesOnly() {
        var policy = TypingModelMemoryPolicy()
        TestSupport.expectEqual(policy.actionOnDictationStart(), .clearCachesOnly)
        policy.didAppear(UUID())
        TestSupport.expectEqual(policy.actionOnDictationStart(), .clearCachesOnly)
    }

    private static func testDictationEndReloadsModelsEvictedWhileVisible() {
        var policy = TypingModelMemoryPolicy()
        policy.didAppear(UUID())
        TestSupport.expectEqual(policy.actionOnMemoryWarning(dictationRunning: true), .evictModels)
        TestSupport.expectEqual(policy.actionOnMemoryWarning(dictationRunning: true), .evictModels)
        // Once, however many warnings evicted them.
        TestSupport.expectEqual(policy.actionOnDictationEnd(keyboardShown: true), .reloadModels)
        TestSupport.expectEqual(policy.actionOnDictationEnd(keyboardShown: true), DictationEnd.none)
    }

    private static func testDictationEndWithoutEvictionDoesNothing() {
        var policy = TypingModelMemoryPolicy()
        let a = UUID()
        policy.didAppear(a)
        TestSupport.expectEqual(policy.actionOnDictationEnd(keyboardShown: true), DictationEnd.none)
        // A warning while typing keeps the models: nothing to reload after a later dictation.
        TestSupport.expectEqual(policy.actionOnMemoryWarning(dictationRunning: false), .clearCachesOnly)
        TestSupport.expectEqual(policy.actionOnDictationEnd(keyboardShown: true), DictationEnd.none)
    }

    private static func testDictationEndingAsTheKeyboardHidesLeavesTheReloadToItsAppearance() {
        var policy = TypingModelMemoryPolicy()
        let a = UUID()
        policy.didAppear(a)
        TestSupport.expectEqual(policy.actionOnMemoryWarning(dictationRunning: true), .evictModels)
        TestSupport.expectEqual(policy.actionOnDictationEnd(keyboardShown: false), DictationEnd.none)
        // Hidden after an eviction: the next appearance requests the models, and a dictation then reloads nothing.
        policy.didAppear(a)
        TestSupport.expectEqual(policy.actionOnMemoryWarning(dictationRunning: true), .evictModels)
        policy.didHide(a)
        policy.didAppear(a)
        TestSupport.expectEqual(policy.actionOnDictationEnd(keyboardShown: true), DictationEnd.none)
    }

    private typealias DictationEnd = TypingModelMemoryPolicy.DictationEndAction
}
