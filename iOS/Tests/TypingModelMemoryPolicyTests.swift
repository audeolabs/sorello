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
}
