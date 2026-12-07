import Foundation

/// ARCHITECTURE.md, "Reach and touch regions", The bar outside its controls: the bar's control frames, a moved
/// or gone control keeping its previous frame while it may still be animating there.
enum BarControlRegionsTests {
    static var tests: [TestCase] {
        [
            ("currentFramesAreTheControls", testCurrentFramesAreTheControls),
            ("aMovedControlKeepsItsOldFrameForALinger", testAMovedControlKeepsItsOldFrameForALinger),
            ("aGoneControlKeepsItsFrameForALinger", testAGoneControlKeepsItsFrameForALinger),
            ("aControlsCurrentFrameNeverLingers", testAControlsCurrentFrameNeverLingers),
            ("anOutgoingOwnerNeverClearsAnIncomingControl", testAnOutgoingOwnerNeverClearsAnIncomingControl),
            ("overlappingOwnersAtDifferentFramesKeepBothUntilGone", testOverlappingOwnersAtDifferentFramesKeepBothUntilGone),
            ("anOlderOwnersGeometryUpdateDoesNotOverrideTheNewer", testAnOlderOwnersGeometryUpdateDoesNotOverrideTheNewer),
            ("reappearingAtTheSameFrameRestoresWithoutDuplicate", testReappearingAtTheSameFrameRestoresWithoutDuplicate),
            ("captureEndedGuardsAllActiveStartOwners", testCaptureEndedGuardsAllActiveStartOwners),
            ("oneOwnersLingerNeverOverwritesAnothers", testOneOwnersLingerNeverOverwritesAnothers),
        ]
    }

    private static let undo = KeyRect(x: 54, y: 12, width: 70, height: 30)
    private static let insert = KeyRect(x: 130, y: 12, width: 100, height: 30)
    private static let slid = KeyRect(x: 54, y: 12, width: 100, height: 30)

    private static func testCurrentFramesAreTheControls() {
        TestSupport.expectEqual(BarControlRegions.linger, 0.6)
        var regions = BarControlRegions()
        TestSupport.expectEqual(regions.rects(now: 0), [])
        regions.set("undo", undo, now: 0)
        regions.set("insert", insert, now: 0)
        TestSupport.expectEqual(Set(regions.rects(now: 1).map(\.x)), [54, 130])
        // Reporting the same frame again changes nothing.
        regions.set("undo", undo, now: 5)
        TestSupport.expectEqual(regions.rects(now: 5).count, 2)
    }

    private static func testAMovedControlKeepsItsOldFrameForALinger() {
        // "Insert last" slides left when Undo goes: both its frames are the bar's until the slide is over.
        var regions = BarControlRegions()
        regions.set("insert", insert, now: 0)
        regions.set("insert", slid, now: 10)
        TestSupport.expectEqual(Set(regions.rects(now: 10.3).map(\.x)), [54, 130])
        TestSupport.expectEqual(regions.rects(now: 10 + BarControlRegions.linger), [slid])
        // Moved again during the linger: the frame it just left lingers instead.
        regions.set("insert", insert, now: 20)
        regions.set("insert", slid, now: 20.1)
        TestSupport.expectEqual(Set(regions.rects(now: 20.2).map(\.x)), [54, 130])
    }

    private static func testAGoneControlKeepsItsFrameForALinger() {
        var regions = BarControlRegions()
        regions.set("undo", undo, now: 0)
        regions.set("undo", nil, now: 3)
        TestSupport.expectEqual(regions.rects(now: 3.5), [undo])
        TestSupport.expectEqual(regions.rects(now: 3 + BarControlRegions.linger), [])
        // Forgetting a control that was never reported changes nothing.
        regions.set("cancel", nil, now: 4)
        TestSupport.expectEqual(regions.rects(now: 4), [])
    }

    private static func testAControlsCurrentFrameNeverLingers() {
        // Stop's reach into the keys follows only where Start is now: a frame it left is not a key point's.
        var regions = BarControlRegions()
        TestSupport.expectEqual(regions.frame(of: "start"), nil)
        regions.set("start", insert, now: 0)
        regions.set("start", slid, now: 1)
        TestSupport.expectEqual(regions.frame(of: "start"), slid)
        regions.set("start", nil, now: 2)
        TestSupport.expectEqual(regions.frame(of: "start"), nil)
        TestSupport.expectEqual(regions.rects(now: 2.1), [slid])
    }

    private static func testAnOutgoingOwnerNeverClearsAnIncomingControl() {
        // When a transition mounts a new candidate strip before the outgoing one disappears, the outgoing
        // view's late disappear must not wipe the incoming strip's frame.
        var regions = BarControlRegions()
        let outgoing = BarControlRegions.Owner()
        let incoming = BarControlRegions.Owner()
        let strip = KeyRect(x: 54, y: 0, width: 240, height: 64)
        regions.set("strip", strip, owner: outgoing, now: 0)
        regions.set("strip", strip, owner: incoming, now: 1)
        regions.set("strip", nil, owner: outgoing, now: 1.06)
        TestSupport.expectEqual(regions.frame(of: "strip"), strip)
        // Even after linger expires, the incoming strip stays registered for both the bar and the gap.
        TestSupport.expectEqual(regions.rects(now: 1.06 + BarControlRegions.linger + 1), [strip])
        // Clearing the incoming owner itself removes the control and starts its linger.
        regions.set("strip", nil, owner: incoming, now: 5)
        TestSupport.expectEqual(regions.frame(of: "strip"), nil)
        TestSupport.expectEqual(regions.rects(now: 5.2), [strip])
        TestSupport.expectEqual(regions.rects(now: 5 + BarControlRegions.linger), [])
    }

    private static func testOverlappingOwnersAtDifferentFramesKeepBothUntilGone() {
        var regions = BarControlRegions()
        let outgoing = BarControlRegions.Owner()
        let incoming = BarControlRegions.Owner()
        regions.set("strip", insert, owner: outgoing, now: 0)
        regions.set("strip", slid, owner: incoming, now: 1)
        // The newest active owner defines the current frame; both live frames stay protected from the keys.
        TestSupport.expectEqual(regions.frame(of: "strip"), slid)
        TestSupport.expectEqual(Set(regions.rects(now: 1.02).map(\.x)), [54, 130])
        // Outgoing disappears: incoming stays current, outgoing's different frame lingers briefly then expires.
        regions.set("strip", nil, owner: outgoing, now: 1.06)
        TestSupport.expectEqual(regions.frame(of: "strip"), slid)
        TestSupport.expectEqual(Set(regions.rects(now: 1.2).map(\.x)), [54, 130])
        TestSupport.expectEqual(regions.rects(now: 1.06 + BarControlRegions.linger), [slid])
    }

    private static func testAnOlderOwnersGeometryUpdateDoesNotOverrideTheNewer() {
        var regions = BarControlRegions()
        let outgoing = BarControlRegions.Owner()
        let incoming = BarControlRegions.Owner()
        let shifted = KeyRect(x: 80, y: 12, width: 100, height: 30)
        regions.set("strip", insert, owner: outgoing, now: 0)
        regions.set("strip", slid, owner: incoming, now: 1)
        // A late layout pass on the outgoing view updates its own entry without replacing the newer owner's frame.
        regions.set("strip", shifted, owner: outgoing, now: 1.02)
        TestSupport.expectEqual(regions.frame(of: "strip"), slid)
        TestSupport.expectEqual(Set(regions.rects(now: 1.03).map(\.x)), [54, 80, 130])
        regions.set("strip", nil, owner: outgoing, now: 1.06)
        TestSupport.expectEqual(regions.frame(of: "strip"), slid)
        TestSupport.expectEqual(regions.rects(now: 1.06 + BarControlRegions.linger), [slid])
    }

    private static func testReappearingAtTheSameFrameRestoresWithoutDuplicate() {
        var regions = BarControlRegions()
        let owner = BarControlRegions.Owner()
        let strip = KeyRect(x: 54, y: 0, width: 240, height: 64)
        regions.set("strip", strip, owner: owner, now: 0)
        regions.set("strip", nil, owner: owner, now: 1)
        TestSupport.expectEqual(regions.frame(of: "strip"), nil)
        // Reappears at the same frame within the linger window: restored cleanly without duplicate rects.
        regions.set("strip", strip, owner: owner, now: 1.2)
        TestSupport.expectEqual(regions.frame(of: "strip"), strip)
        TestSupport.expectEqual(regions.rects(now: 1.3), [strip])
        TestSupport.expectEqual(regions.rects(now: 2.0), [strip])
    }

    private static func testCaptureEndedGuardsAllActiveStartOwners() {
        var regions = BarControlRegions()
        let recording = BarControlRegions.Owner()
        let waiting = BarControlRegions.Owner()
        let wide = KeyRect(x: 220, y: 0, width: 170, height: 112)
        let narrow = KeyRect(x: 310, y: 0, width: 80, height: 41)
        regions.set("start", wide, owner: recording, now: 0)
        regions.set("start", narrow, owner: waiting, now: 1)
        regions.captureEnded(now: 1.02)
        let guardRect = regions.stopGuard(now: 1.05)
        TestSupport.expect(guardRect != nil, "stop guard missing")
        let inset = KeyboardMetrics.startHitInset
        TestSupport.expectEqual(guardRect?.x, wide.x - inset)
        TestSupport.expectEqual(guardRect?.maxX, max(wide.maxX, narrow.maxX) + inset)
        TestSupport.expectEqual(guardRect?.maxY, wide.maxY)
    }

    private static func testOneOwnersLingerNeverOverwritesAnothers() {
        var regions = BarControlRegions()
        let first = BarControlRegions.Owner()
        let second = BarControlRegions.Owner()
        let moved = KeyRect(x: 80, y: 12, width: 100, height: 30)
        // First owner moves off `insert` at t=1 (lingers until 1.6); second owner moves off `slid` at t=1.1 (lingers until 1.7).
        regions.set("strip", insert, owner: first, now: 0)
        regions.set("strip", slid, owner: second, now: 0.5)
        regions.set("strip", moved, owner: first, now: 1.0)
        regions.set("strip", moved, owner: second, now: 1.1)
        // Both lingered frames stay protected until their own expiry times.
        TestSupport.expectEqual(Set(regions.rects(now: 1.5).map(\.x)), [54, 80, 130])
        TestSupport.expectEqual(Set(regions.rects(now: 1.65).map(\.x)), [54, 80])
        TestSupport.expectEqual(Set(regions.rects(now: 1.75).map(\.x)), [80])
    }
}
