import Foundation

/// `KeyboardVisibility` and `OfferedChip` (ARCHITECTURE.md, "Keyboard extension", `KeyboardDictationClient`, Appearance
/// and The chip).
enum KeyboardClientStateTests {
    static var tests: [TestCase] {
        [
            ("anAppearanceIsNeverHiding", testAnAppearanceIsNeverHiding),
            ("onlyAHiddenKeyboardStartsObserving", testOnlyAHiddenKeyboardStartsObserving),
            ("anAppearanceCancelsAHide", testAnAppearanceCancelsAHide),
            ("onlyAnAppearingKeyboardAppears", testOnlyAnAppearingKeyboardAppears),
            ("aHiddenKeyboardStaysHidden", testAHiddenKeyboardStaysHidden),
            ("theChipOffersTheNewestOfEitherKind", testTheChipOffersTheNewestOfEitherKind),
            ("theChipOffersWhateverIsOffered", testTheChipOffersWhateverIsOffered),
            ("theChipNamesOneResult", testTheChipNamesOneResult),
        ]
    }

    // MARK: KeyboardVisibility

    /// A keyboard that hid and appears again (with or without Full Access, which the type never sees) is appearing:
    /// nothing the hide set stays.
    private static func testAnAppearanceIsNeverHiding() {
        var visibility = KeyboardVisibility.hidden
        visibility.appear()
        _ = visibility.didAppear()
        visibility.willHide()
        TestSupport.expectEqual(visibility, .hiding)
        visibility.hide()
        TestSupport.expectEqual(visibility, .hidden)
        TestSupport.expect(!visibility.isVisible, "a hidden keyboard is visible")
        visibility.appear()
        TestSupport.expectEqual(visibility, .appearing)
        TestSupport.expect(visibility.isVisible, "an appearing keyboard is not visible")
        TestSupport.expect(!visibility.isHiding, "an appearing keyboard is still hiding")
        TestSupport.expect(!visibility.hasAppeared, "an appearing keyboard has appeared")
        TestSupport.expect(visibility.didAppear(), "the appearance does not complete")
        TestSupport.expect(visibility.hasAppeared, "a visible keyboard has not appeared")
    }

    private static func testOnlyAHiddenKeyboardStartsObserving() {
        var visibility = KeyboardVisibility.hidden
        TestSupport.expect(visibility.appear(), "a hidden keyboard's appearance starts nothing")
        TestSupport.expect(!visibility.appear(), "a second viewWillAppear starts the observation again")
        TestSupport.expectEqual(visibility, .appearing)
        _ = visibility.didAppear()
        TestSupport.expect(!visibility.appear(), "a visible keyboard's viewWillAppear starts the observation again")
        TestSupport.expectEqual(visibility, .visible)
    }

    /// `viewWillDisappear`, then `viewWillAppear` with no `viewDidDisappear` between: the keyboard appears again, and
    /// what runs keeps running.
    private static func testAnAppearanceCancelsAHide() {
        var visibility = KeyboardVisibility.hidden
        visibility.appear()
        _ = visibility.didAppear()
        visibility.willHide()
        TestSupport.expect(visibility.isHiding, "viewWillDisappear does not hide")
        TestSupport.expect(visibility.isVisible, "a hiding keyboard stops before viewDidDisappear")
        TestSupport.expect(!visibility.appear(), "a cancelled hide starts the observation again")
        TestSupport.expectEqual(visibility, .appearing)
        TestSupport.expect(visibility.didAppear(), "a cancelled hide never appears")
        TestSupport.expectEqual(visibility, .visible)
    }

    private static func testOnlyAnAppearingKeyboardAppears() {
        for start in [KeyboardVisibility.hidden, .visible, .hiding] {
            var visibility = start
            TestSupport.expect(!visibility.didAppear(), "viewDidAppear changes \(start)")
            TestSupport.expectEqual(visibility, start)
        }
    }

    private static func testAHiddenKeyboardStaysHidden() {
        var visibility = KeyboardVisibility.hidden
        visibility.willHide()
        TestSupport.expectEqual(visibility, .hidden)
        for start in [KeyboardVisibility.appearing, .visible, .hiding] {
            visibility = start
            visibility.willHide()
            TestSupport.expectEqual(visibility, .hiding)
            visibility.hide()
            TestSupport.expectEqual(visibility, .hidden)
        }
    }

    // MARK: OfferedChip

    private static let hostID = UUID(uuidString: "00000000-0000-4000-8000-0000000000C1")!
    private static let localID = UUID(uuidString: "00000000-0000-4000-8000-0000000000C2")!

    private static func testTheChipOffersTheNewestOfEitherKind() {
        let older = Fixture.now - 5
        TestSupport.expectEqual(OfferedChip.newest(host: Fixture.result(hostID, createdAt: older),
                                                   local: Fixture.result(localID, createdAt: Fixture.now)),
                                .local(localID))
        TestSupport.expectEqual(OfferedChip.newest(host: Fixture.result(hostID, createdAt: Fixture.now),
                                                   local: Fixture.result(localID, createdAt: older)),
                                .host(hostID))
        // Made at the same moment: the in-keyboard text.
        TestSupport.expectEqual(OfferedChip.newest(host: Fixture.result(hostID), local: Fixture.result(localID)),
                                .local(localID))
    }

    private static func testTheChipOffersWhateverIsOffered() {
        TestSupport.expectEqual(OfferedChip.newest(host: Fixture.result(hostID), local: nil), .host(hostID))
        TestSupport.expectEqual(OfferedChip.newest(host: nil, local: Fixture.result(localID)), .local(localID))
        TestSupport.expectEqual(OfferedChip.newest(host: nil, local: nil), .none)
    }

    /// The bar's `chipResultID` is the one result offered; a tap claims a host request only when the chip offers one.
    private static func testTheChipNamesOneResult() {
        TestSupport.expectEqual(OfferedChip.host(hostID).resultID, hostID)
        TestSupport.expectEqual(OfferedChip.host(hostID).hostRequestID, hostID)
        TestSupport.expectEqual(OfferedChip.local(localID).resultID, localID)
        TestSupport.expectEqual(OfferedChip.local(localID).hostRequestID, nil)
        TestSupport.expectEqual(OfferedChip.none.resultID, nil)
        TestSupport.expectEqual(OfferedChip.none.hostRequestID, nil)
        var chip = OfferedChip.local(localID)
        chip.withdrawLocal()
        TestSupport.expectEqual(chip, .none)
        chip = .host(hostID)
        chip.withdrawLocal()
        TestSupport.expectEqual(chip, .host(hostID))
    }
}
