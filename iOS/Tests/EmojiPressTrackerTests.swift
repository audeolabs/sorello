import Foundation

/// What the key area observes of an emoji press: what a selection types, and what rollover types.
enum EmojiPressTrackerTests {
    static var tests: [TestCase] {
        [
            ("tapTypesInTheFieldItTouchedDownIn", testTapTypesInTheFieldItTouchedDownIn),
            ("selectionWithNoPressIsVoiceOvers", testSelectionWithNoPressIsVoiceOvers),
            ("staleEndKeepsANewerPress", testStaleEndKeepsANewerPress),
            ("staleEndAfterASelectionKeepsTheNextPress", testStaleEndAfterASelectionKeepsTheNextPress),
            ("staleEndKeepsANewerPressHeldForRollover", testStaleEndKeepsANewerPressHeldForRollover),
            ("staleEndKeepsANewerPressTypedByRollover", testStaleEndKeepsANewerPressTypedByRollover),
            ("staleEndKeepsANewerPressDroppedByAnotherField", testStaleEndKeepsANewerPressDroppedByAnotherField),
            ("staleEndKeepsANewerPressDroppedByHiding", testStaleEndKeepsANewerPressDroppedByHiding),
            ("rolloverTypesOnce", testRolloverTypesOnce),
            ("pressAdoptsTheFirstIdentifiedField", testPressAdoptsTheFirstIdentifiedField),
            ("anotherFieldDropsThePress", testAnotherFieldDropsThePress),
            ("hidingDropsThePress", testHidingDropsThePress),
            ("endedPressLeavesSelectionToVoiceOver", testEndedPressLeavesSelectionToVoiceOver),
            ("droppedOrTypedPressEndsToo", testDroppedOrTypedPressEndsToo),
            ("selectionOfAnotherEmojiTypesNothing", testSelectionOfAnotherEmojiTypesNothing),
        ]
    }

    private static let first = UUID(uuidString: "00000000-0000-0000-0000-00000000000A")!
    private static let second = UUID(uuidString: "00000000-0000-0000-0000-00000000000B")!

    private static func typing(_ emoji: String, _ field: UUID?) -> EmojiPressTracker.Typing {
        .init(emoji: emoji, field: field)
    }

    /// Touch down, then the selection and the deferred end in the panel's order: the emoji types in the press's field,
    /// and the press is over.
    private static func testTapTypesInTheFieldItTouchedDownIn() {
        var tracker = EmojiPressTracker()
        let press = tracker.began("😀", field: first)
        TestSupport.expectEqual(tracker.selected("😀", currentField: second), typing("😀", first))
        tracker.ended(press)
        TestSupport.expectEqual(tracker.rollover(), nil)
        TestSupport.expectEqual(tracker.selected("🎉", currentField: second), typing("🎉", second))
    }

    private static func testSelectionWithNoPressIsVoiceOvers() {
        var tracker = EmojiPressTracker()
        TestSupport.expectEqual(tracker.selected("😀", currentField: second), typing("😀", second))
        TestSupport.expectEqual(tracker.selected("😀", currentField: first), typing("😀", first))
    }

    /// The first emoji's finger leaves (its end deferred), a second touches down, the first's end runs, then the second
    /// is selected: it types in its own press's field, not as VoiceOver's in the field served now.
    private static func testStaleEndKeepsANewerPress() {
        var tracker = EmojiPressTracker()
        let a = tracker.began("😀", field: first)
        _ = tracker.began("🎉", field: first)
        tracker.ended(a)
        TestSupport.expectEqual(tracker.selected("🎉", currentField: second), typing("🎉", first))
    }

    /// A fast double tap: the first is selected, the second touches down before the first's deferred end runs.
    private static func testStaleEndAfterASelectionKeepsTheNextPress() {
        var tracker = EmojiPressTracker()
        let a = tracker.began("😀", field: first)
        TestSupport.expectEqual(tracker.selected("😀", currentField: first), typing("😀", first))
        let b = tracker.began("🎉", field: first)
        tracker.ended(a)
        TestSupport.expectEqual(tracker.selected("🎉", currentField: second), typing("🎉", first))
        tracker.ended(b)
        TestSupport.expectEqual(tracker.rollover(), nil)
    }

    /// After the first press's late end, the second is still held: a key touched down types it.
    private static func testStaleEndKeepsANewerPressHeldForRollover() {
        var tracker = EmojiPressTracker()
        let a = tracker.began("😀", field: first)
        _ = tracker.began("🎉", field: first)
        tracker.ended(a)
        TestSupport.expectEqual(tracker.rollover(), typing("🎉", first))
    }

    /// The second press is typed by rollover before the first's deferred end: its selection types nothing more.
    private static func testStaleEndKeepsANewerPressTypedByRollover() {
        var tracker = EmojiPressTracker()
        let a = tracker.began("😀", field: first)
        _ = tracker.began("🎉", field: first)
        TestSupport.expectEqual(tracker.rollover(), typing("🎉", first))
        tracker.ended(a)
        TestSupport.expectEqual(tracker.selected("🎉", currentField: first), nil)
    }

    /// Another field drops the second press before the first's deferred end: its selection types nothing.
    private static func testStaleEndKeepsANewerPressDroppedByAnotherField() {
        var tracker = EmojiPressTracker()
        let a = tracker.began("😀", field: first)
        _ = tracker.began("🎉", field: first)
        tracker.fieldChanged(to: second)
        tracker.ended(a)
        TestSupport.expectEqual(tracker.selected("🎉", currentField: second), nil)
    }

    private static func testStaleEndKeepsANewerPressDroppedByHiding() {
        var tracker = EmojiPressTracker()
        let a = tracker.began("😀", field: first)
        _ = tracker.began("🎉", field: first)
        tracker.cancel()
        tracker.ended(a)
        TestSupport.expectEqual(tracker.selected("🎉", currentField: first), nil)
    }

    /// Rollover types the held emoji once; neither dropping it afterwards nor its selection types it again.
    private static func testRolloverTypesOnce() {
        var tracker = EmojiPressTracker()
        _ = tracker.began("😀", field: first)
        TestSupport.expectEqual(tracker.rollover(), typing("😀", first))
        TestSupport.expectEqual(tracker.rollover(), nil)
        tracker.cancel()
        tracker.fieldChanged(to: second)
        TestSupport.expectEqual(tracker.selected("😀", currentField: first), nil)
        TestSupport.expectEqual(tracker.rollover(), nil)
        // The selection ended the press: the next selection with no press is VoiceOver's.
        TestSupport.expectEqual(tracker.selected("😀", currentField: second), typing("😀", second))
    }

    /// Touched down before any identity: the press binds to the first field identified after, and keeps it.
    private static func testPressAdoptsTheFirstIdentifiedField() {
        var tracker = EmojiPressTracker()
        _ = tracker.began("😀", field: nil)
        tracker.fieldChanged(to: nil)
        tracker.fieldChanged(to: first)
        tracker.fieldChanged(to: first)
        TestSupport.expectEqual(tracker.rollover(), typing("😀", first))

        var unbound = EmojiPressTracker()
        _ = unbound.began("😀", field: nil)
        TestSupport.expectEqual(unbound.selected("😀", currentField: second), typing("😀", nil))
    }

    private static func testAnotherFieldDropsThePress() {
        var tracker = EmojiPressTracker()
        _ = tracker.began("😀", field: first)
        tracker.fieldChanged(to: second)
        TestSupport.expectEqual(tracker.rollover(), nil)
        tracker.fieldChanged(to: first)
        TestSupport.expectEqual(tracker.selected("😀", currentField: first), nil)
    }

    private static func testHidingDropsThePress() {
        var tracker = EmojiPressTracker()
        _ = tracker.began("😀", field: first)
        tracker.cancel()
        TestSupport.expectEqual(tracker.rollover(), nil)
        TestSupport.expectEqual(tracker.selected("😀", currentField: first), nil)
    }

    /// A press that ended (the grid scrolled, or the finger left without a selection) holds nothing: a key touched
    /// down types no emoji, and a later selection is VoiceOver's. Ending it again changes nothing.
    private static func testEndedPressLeavesSelectionToVoiceOver() {
        var tracker = EmojiPressTracker()
        let press = tracker.began("😀", field: first)
        tracker.ended(press)
        TestSupport.expectEqual(tracker.rollover(), nil)
        tracker.ended(press)
        TestSupport.expectEqual(tracker.selected("🎉", currentField: second), typing("🎉", second))
    }

    /// A press dropped or typed by rollover whose finger then leaves without a selection is over too: a later
    /// selection is VoiceOver's.
    private static func testDroppedOrTypedPressEndsToo() {
        var dropped = EmojiPressTracker()
        let a = dropped.began("😀", field: first)
        dropped.cancel()
        dropped.ended(a)
        TestSupport.expectEqual(dropped.selected("🎉", currentField: second), typing("🎉", second))

        var typed = EmojiPressTracker()
        let b = typed.began("😀", field: first)
        TestSupport.expectEqual(typed.rollover(), typing("😀", first))
        typed.ended(b)
        TestSupport.expectEqual(typed.selected("🎉", currentField: second), typing("🎉", second))
    }

    /// A selection of another emoji than the one held types nothing, and ends the press.
    private static func testSelectionOfAnotherEmojiTypesNothing() {
        var tracker = EmojiPressTracker()
        _ = tracker.began("😀", field: first)
        TestSupport.expectEqual(tracker.selected("🎉", currentField: first), nil)
        TestSupport.expectEqual(tracker.selected("🎉", currentField: first), typing("🎉", first))
    }
}
