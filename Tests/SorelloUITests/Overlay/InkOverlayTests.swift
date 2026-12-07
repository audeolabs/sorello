import AppKit
@testable import SorelloUI
import Testing

/// ARCHITECTURE.md, section 14, "Marks": how the ink overlay's window behaves on a display without touch and on one
/// with it. Nothing here puts a window on the screen.
@MainActor
@Suite struct InkOverlayTests {
    static let frame = CGRect(x: 0, y: 0, width: 400, height: 300)

    /// The overlay that draws the ink takes nothing, on any display, and is over everything, an open menu included: ink
    /// under the pointer never takes its clicks.
    @Test func theInkTakesNothingAndIsOverEverything() {
        let panel = InkOverlayController.inkPanel(over: Self.frame)
        #expect(panel.ignoresMouseEvents)
        #expect(panel.level == .screenSaver)
        #expect(panel.level.rawValue > NSWindow.Level.popUpMenu.rawValue)
        #expect(!panel.canBecomeKey && !panel.canBecomeMain)
        #expect(panel.sharingType == .none)
    }

    /// On a touch screen the catcher is left to take what lands on its fill, and it sits under the pill's controls, so a
    /// finger can press them, and under menus.
    @Test func theCatcherSitsJustUnderThePillsControlsAndUnderMenus() {
        let panel = InkOverlayController.catcherPanel(over: Self.frame)
        let controls = OverlayPanel(interactive: true)
        #expect(!panel.ignoresMouseEvents)
        #expect(panel.level.rawValue == controls.level.rawValue - 1)
        #expect(panel.level.rawValue < NSWindow.Level.popUpMenu.rawValue)
        #expect(!panel.canBecomeKey && !panel.canBecomeMain)
        #expect(panel.sharingType == .none)
    }

    @Test func nonTouchOverlayPausesTimerWhenIdleAndInvalidatesOnlyDirtyRects() throws {
        _ = NSApplication.shared
        var now: TimeInterval = 0
        let controller = InkOverlayController(clock: { now })
        let display = CGRect(x: 0, y: 0, width: 1440, height: 900)
        controller.show(on: display, touch: nil)
        defer { controller.hide() }
        #expect(!controller.isTimerRunning, "no 60 Hz timer while idle with no marks")

        // Drawing an active stroke invalidates only a tight bounding rect and starts no animation timer.
        let activeLine = InkScene.Line(points: [CGPoint(x: 100, y: 100), CGPoint(x: 200, y: 140)], endedAt: nil)
        controller.update(InkScene(lines: [activeLine], pins: []))
        #expect(!controller.isTimerRunning, "active stroke needs no fade timer")
        let dirty = try #require(controller.lastInvalidatedRect)
        #expect(dirty.width < 200 && dirty.height < 100, "dirty rect is bounded to the stroke, not full-screen")

        // Dropping a pin runs the timer during pulse and stops it once the pulse ends, clearing the dirty rect.
        let pin = InkScene.Pin(number: 1, point: CGPoint(x: 500, y: 400), droppedAt: 0)
        controller.update(InkScene(lines: [], pins: [pin]))
        #expect(controller.isTimerRunning)
        now = InkOverlayController.pulse + 0.1
        controller.tick()
        #expect(!controller.isTimerRunning, "timer stops once pin pulse completes")

        // Ending a stroke schedules a wake for fade, and clears even if time jumps past linger + fade.
        let endedLine = InkScene.Line(points: [CGPoint(x: 300, y: 300), CGPoint(x: 360, y: 320)], endedAt: now)
        controller.update(InkScene(lines: [endedLine], pins: []))
        #expect(controller.isTimerRunning, "wake timer scheduled for fade start")
        now += InkOverlayController.linger + InkOverlayController.fade + 0.2
        controller.tick()
        #expect(!controller.isTimerRunning, "timer stops after stroke fades out")
    }

    @Test func touchOverlaySkipsRedundantRedrawsForStationaryActiveStrokeAndClearsFadedStrokeOnce() throws {
        _ = NSApplication.shared
        var now: TimeInterval = 0
        let controller = InkOverlayController(clock: { now })
        let display = CGRect(x: 0, y: 0, width: 1440, height: 900)
        controller.show(on: display, touch: { _ in })
        defer { controller.hide() }

        // Draw an active stroke, then advance ticks without adding points: must not re-invalidate the stroke.
        let activeLine = InkScene.Line(points: [CGPoint(x: 100, y: 100), CGPoint(x: 160, y: 120)], endedAt: nil)
        controller.update(InkScene(lines: [activeLine], pins: []))
        let strokeRect = try #require(controller.lastInvalidatedRect)
        // Swap to a different rect only if tick() mistakenly invalidates again; verify by testing a faded stroke next.
        let endedAt: TimeInterval = 0
        let endedLine = InkScene.Line(points: [CGPoint(x: 400, y: 400), CGPoint(x: 460, y: 420)], endedAt: endedAt)
        controller.update(InkScene(lines: [activeLine, endedLine], pins: []))
        let combinedRect = try #require(controller.lastInvalidatedRect)
        #expect(combinedRect.contains(strokeRect))

        // Jump past linger + fade: one final clear updates lastDrawnBounds to only activeLine (invalidating combinedRect).
        now = InkOverlayController.linger + InkOverlayController.fade + 0.2
        controller.tick()
        #expect(controller.lastInvalidatedRect == combinedRect)
        #expect(controller.isTimerRunning, "touch display keeps catcher timer active")

        // A subsequent tick while activeLine is stationary must not re-invalidate (which would overwrite lastInvalidatedRect
        // with strokeRect).
        now += 0.1
        controller.tick()
        #expect(controller.lastInvalidatedRect == combinedRect, "stationary active stroke must not redraw at 60 Hz")
    }
}
