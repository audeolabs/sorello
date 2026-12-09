import CoreGraphics
import Foundation
import ScreenNotes
import Testing

/// ARCHITECTURE.md, section 14, "Marks": ink while ⇧ is held, pins from a ⇧-click, plain clicks, a finger on a touch
/// screen, and undo.
@Suite struct InkTrackerTests {
    static let display = CGSize(width: 1000, height: 500)

    /// Moves the pointer along `points` with ⇧ held, one sample every 10 ms from `from`.
    static func draw(_ tracker: inout InkTracker, _ points: [CGPoint], from: Double) {
        for (index, point) in points.enumerated() {
            tracker.pointer(at: point, time: from + Double(index) * 0.01, shift: true)
        }
    }

    @Test func movingWithShiftDrawsAStrokeThatEndsWhenShiftIsReleased() {
        var tracker = InkTracker(display: Self.display)
        tracker.pointer(at: CGPoint(x: 100, y: 100), time: 0.9, shift: false)
        Self.draw(&tracker, [CGPoint(x: 100, y: 100), CGPoint(x: 150, y: 100), CGPoint(x: 200, y: 100)], from: 1)
        #expect(tracker.current?.count == 3)
        #expect(tracker.strokes.isEmpty)
        tracker.pointer(at: CGPoint(x: 200, y: 100), time: 1.5, shift: false)
        #expect(tracker.current == nil)
        let stroke = try! #require(tracker.strokes.first)
        #expect(stroke.number == 1)
        #expect(stroke.points.first == TimedPoint(t: 1, x: 0.1, y: 0.2))
        #expect(stroke.points.last == TimedPoint(t: 1.5, x: 0.2, y: 0.2), "it ends where the pointer was, at the release")
        #expect(stroke.start == 1 && stroke.end == 1.5)
    }

    @Test func aPathUnderTwelvePointsIsNotInk() {
        var tracker = InkTracker(display: Self.display)
        Self.draw(&tracker, [CGPoint(x: 100, y: 100), CGPoint(x: 105, y: 100), CGPoint(x: 111, y: 100)], from: 1)
        #expect(tracker.current == nil)
        tracker.pointer(at: CGPoint(x: 111, y: 100), time: 2, shift: false)
        #expect(tracker.strokes.isEmpty)
    }

    @Test func movingWithoutShiftDrawsNothing() {
        var tracker = InkTracker(display: Self.display)
        for x in stride(from: 0.0, through: 300, by: 30) {
            tracker.pointer(at: CGPoint(x: x, y: 10), time: x / 100, shift: false)
        }
        let marks = tracker.finish()
        #expect(marks == NoteMarks())
    }

    @Test func aShiftClickBeforeAnyInkDropsAPinWhereTheButtonWentDown() {
        var tracker = InkTracker(display: Self.display)
        tracker.pointer(at: CGPoint(x: 500, y: 250), time: 1, shift: true)
        tracker.buttonDown(at: CGPoint(x: 500, y: 250), time: 1.1, shift: true)
        tracker.pointer(at: CGPoint(x: 505, y: 252), time: 1.2, shift: true)
        tracker.buttonUp(at: CGPoint(x: 505, y: 252), time: 1.3)
        #expect(tracker.pins == [Pin(number: 1, time: 1.1, x: 0.5, y: 0.5)])
        #expect(tracker.clicks.isEmpty)
        tracker.pointer(at: CGPoint(x: 505, y: 252), time: 1.4, shift: false)
        #expect(tracker.strokes.isEmpty)
    }

    @Test func aShiftClickWhereThePointerWentBetweenSamplesIsStillAPin() {
        var tracker = InkTracker(display: Self.display)
        tracker.pointer(at: CGPoint(x: 100, y: 100), time: 1, shift: false)
        // The pointer moved to (400, 300) and ⇧ went down before the next sample; the press comes first.
        tracker.buttonDown(at: CGPoint(x: 400, y: 300), time: 1.01, shift: true)
        tracker.pointer(at: CGPoint(x: 400, y: 300), time: 1.02, shift: true)
        tracker.buttonUp(at: CGPoint(x: 400, y: 300), time: 1.1)
        tracker.pointer(at: CGPoint(x: 400, y: 300), time: 1.2, shift: false)
        #expect(tracker.pins == [Pin(number: 1, time: 1.01, x: 0.4, y: 0.6)])
        #expect(tracker.strokes.isEmpty)
    }

    @Test func aShiftClickWhoseShiftIsLetGoBeforeTheButtonIsAPinAndHoldsNothing() {
        var tracker = InkTracker(display: Self.display)
        tracker.pointer(at: CGPoint(x: 500, y: 250), time: 1, shift: true)
        tracker.buttonDown(at: CGPoint(x: 500, y: 250), time: 1.1, shift: true)
        tracker.pointer(at: CGPoint(x: 502, y: 251), time: 1.15, shift: false)
        tracker.buttonUp(at: CGPoint(x: 502, y: 251), time: 1.2)
        #expect(tracker.pins == [Pin(number: 1, time: 1.1, x: 0.5, y: 0.5)], "⇧ was held when the button went down")
        #expect(tracker.clicks.isEmpty)
        // ⇧ is up, so nothing is held: a stroke started later begins where that hold begins, not at the pin.
        Self.draw(&tracker, [CGPoint(x: 100, y: 100), CGPoint(x: 200, y: 100)], from: 2)
        tracker.pointer(at: CGPoint(x: 200, y: 100), time: 2.1, shift: false)
        #expect(tracker.strokes.map { $0.points.first } == [TimedPoint(t: 2, x: 0.1, y: 0.2)])
    }

    @Test func aShiftClickHeardAfterTheSampleThatSawShiftLetGoIsAPinAndHoldsNothing() {
        var tracker = InkTracker(display: Self.display)
        tracker.pointer(at: CGPoint(x: 500, y: 250), time: 1, shift: true)
        tracker.pointer(at: CGPoint(x: 500, y: 250), time: 1.15, shift: false)
        // The button's events arrive after that sample, the press with ⇧ down as it was then.
        tracker.buttonDown(at: CGPoint(x: 500, y: 250), time: 1.1, shift: true)
        tracker.buttonUp(at: CGPoint(x: 500, y: 250), time: 1.2)
        #expect(tracker.pins == [Pin(number: 1, time: 1.1, x: 0.5, y: 0.5)])
        Self.draw(&tracker, [CGPoint(x: 100, y: 100), CGPoint(x: 200, y: 100)], from: 2)
        tracker.pointer(at: CGPoint(x: 200, y: 100), time: 2.1, shift: false)
        #expect(tracker.strokes.map { $0.points.first } == [TimedPoint(t: 2, x: 0.1, y: 0.2)])
    }

    @Test func aShiftPressThatDrawsInkIsPartOfTheDrawingWhenShiftIsLetGoFirst() {
        var far = InkTracker(display: Self.display)
        far.buttonDown(at: CGPoint(x: 100, y: 100), time: 1, shift: true)
        Self.draw(&far, [CGPoint(x: 100, y: 100), CGPoint(x: 200, y: 100)], from: 1.01)
        far.pointer(at: CGPoint(x: 200, y: 100), time: 1.1, shift: false)
        far.buttonUp(at: CGPoint(x: 200, y: 100), time: 1.2)
        #expect(far.strokes.count == 1)
        #expect(far.clicks.isEmpty, "its hold drew ink, so it is not a click")
        #expect(far.pins.isEmpty)

        // 20 pt there and back is ink, though the press never went 12 pt from where it began.
        var near = InkTracker(display: Self.display)
        near.buttonDown(at: CGPoint(x: 100, y: 100), time: 1, shift: true)
        Self.draw(&near, [CGPoint(x: 100, y: 100), CGPoint(x: 110, y: 100), CGPoint(x: 100, y: 100)], from: 1.01)
        near.pointer(at: CGPoint(x: 100, y: 100), time: 1.1, shift: false)
        near.buttonUp(at: CGPoint(x: 100, y: 100), time: 1.2)
        #expect(near.strokes.count == 1)
        #expect(near.pins.isEmpty, "its hold drew ink, so it is not a pin")
        #expect(near.clicks.isEmpty)
    }

    @Test func shiftDownAgainDuringAShiftPressDrawsOrLeavesItAPin() {
        var still = InkTracker(display: Self.display)
        still.buttonDown(at: CGPoint(x: 500, y: 250), time: 1, shift: true)
        still.pointer(at: CGPoint(x: 500, y: 250), time: 1.05, shift: false)
        still.pointer(at: CGPoint(x: 500, y: 250), time: 1.1, shift: true)
        still.pointer(at: CGPoint(x: 500, y: 250), time: 1.15, shift: false)
        still.buttonUp(at: CGPoint(x: 500, y: 250), time: 1.2)
        #expect(still.pins == [Pin(number: 1, time: 1, x: 0.5, y: 0.5)])

        var drawn = InkTracker(display: Self.display)
        drawn.buttonDown(at: CGPoint(x: 500, y: 250), time: 1, shift: true)
        drawn.pointer(at: CGPoint(x: 500, y: 250), time: 1.05, shift: false)
        Self.draw(&drawn, [CGPoint(x: 500, y: 250), CGPoint(x: 600, y: 250)], from: 1.1)
        drawn.pointer(at: CGPoint(x: 600, y: 250), time: 1.2, shift: false)
        drawn.buttonUp(at: CGPoint(x: 600, y: 250), time: 1.3)
        #expect(drawn.strokes.count == 1)
        #expect(drawn.pins.isEmpty && drawn.clicks.isEmpty, "its hold drew ink")
    }

    @Test func aShiftPressDraggedAfterShiftIsLetGoIsAClick() {
        var tracker = InkTracker(display: Self.display)
        tracker.buttonDown(at: CGPoint(x: 100, y: 100), time: 1, shift: true)
        tracker.pointer(at: CGPoint(x: 100, y: 100), time: 1.05, shift: false)
        tracker.pointer(at: CGPoint(x: 200, y: 100), time: 1.1, shift: false)
        tracker.buttonUp(at: CGPoint(x: 100, y: 100), time: 1.15)
        #expect(tracker.clicks == [Click(time: 1, x: 0.1, y: 0.2)], "it went 100 pt and back, too far for a pin")
        #expect(tracker.pins.isEmpty && tracker.strokes.isEmpty)

        // Its hold drew no ink, so ink drawn with ⇧ pressed again before the button comes up does not undo the click.
        var drawnAfter = InkTracker(display: Self.display)
        drawnAfter.buttonDown(at: CGPoint(x: 100, y: 100), time: 1, shift: true)
        drawnAfter.pointer(at: CGPoint(x: 100, y: 100), time: 1.05, shift: false)
        drawnAfter.pointer(at: CGPoint(x: 300, y: 100), time: 1.1, shift: false)
        Self.draw(&drawnAfter, [CGPoint(x: 300, y: 100), CGPoint(x: 400, y: 100)], from: 1.2)
        drawnAfter.pointer(at: CGPoint(x: 400, y: 100), time: 1.3, shift: false)
        drawnAfter.buttonUp(at: CGPoint(x: 400, y: 100), time: 1.4)
        #expect(drawnAfter.clicks == [Click(time: 1, x: 0.1, y: 0.2)])
        #expect(drawnAfter.strokes.count == 1 && drawnAfter.pins.isEmpty)
    }

    @Test func aShiftClickBetweenSamplesLeavesTheFingerFree() {
        // ⇧ went down and up between two samples, around the whole click; no sample saw it.
        var tracker = InkTracker(display: Self.display)
        tracker.pointer(at: CGPoint(x: 500, y: 250), time: 1, shift: false)
        tracker.buttonDown(at: CGPoint(x: 500, y: 250), time: 1.002, shift: true)
        tracker.buttonUp(at: CGPoint(x: 500, y: 250), time: 1.008)
        #expect(tracker.pins.count == 1)
        Self.touch(&tracker, [CGPoint(x: 100, y: 100), CGPoint(x: 200, y: 100)], from: 2)
        #expect(tracker.strokes.map { $0.points.first } == [TimedPoint(t: 2, x: 0.1, y: 0.2)])
    }

    @Test func aShiftPressThatMovesOrLastsTooLongIsNoPin() {
        var moved = InkTracker(display: Self.display)
        moved.buttonDown(at: CGPoint(x: 100, y: 100), time: 1, shift: true)
        moved.pointer(at: CGPoint(x: 100, y: 113), time: 1.1, shift: true)
        moved.buttonUp(at: CGPoint(x: 100, y: 100), time: 1.2)
        #expect(moved.pins.isEmpty)

        var long = InkTracker(display: Self.display)
        long.buttonDown(at: CGPoint(x: 100, y: 100), time: 1, shift: true)
        long.buttonUp(at: CGPoint(x: 100, y: 100), time: 2)
        #expect(long.pins.isEmpty)
        #expect(long.clicks == [Click(time: 1, x: 0.1, y: 0.2)], "a press that is not a pin, and drew nothing, is a click")
    }

    @Test func aClickAfterInkInTheSameHoldIsPartOfTheDrawing() {
        var tracker = InkTracker(display: Self.display)
        Self.draw(&tracker, [CGPoint(x: 100, y: 100), CGPoint(x: 200, y: 100)], from: 1)
        tracker.buttonDown(at: CGPoint(x: 200, y: 100), time: 1.1, shift: true)
        tracker.buttonUp(at: CGPoint(x: 200, y: 100), time: 1.2)
        tracker.pointer(at: CGPoint(x: 200, y: 100), time: 1.3, shift: false)
        #expect(tracker.pins.isEmpty)
        #expect(tracker.clicks.isEmpty)
        #expect(tracker.strokes.count == 1)
    }

    @Test func aPlainClickIsRecordedWithItsPlaceAndTime() {
        var tracker = InkTracker(display: Self.display)
        tracker.buttonDown(at: CGPoint(x: 250, y: 125), time: 3, shift: false)
        tracker.buttonUp(at: CGPoint(x: 250, y: 125), time: 3.1)
        #expect(tracker.clicks == [Click(time: 3, x: 0.25, y: 0.25)])
        #expect(tracker.pins.isEmpty)
    }

    @Test func undoRemovesTheLastStrokeOrPinAndNumbersCarryOn() {
        var tracker = InkTracker(display: Self.display)
        Self.draw(&tracker, [CGPoint(x: 0, y: 0), CGPoint(x: 100, y: 0)], from: 1)
        tracker.pointer(at: CGPoint(x: 100, y: 0), time: 1.5, shift: false)
        tracker.buttonDown(at: CGPoint(x: 300, y: 300), time: 2, shift: true)
        tracker.buttonUp(at: CGPoint(x: 300, y: 300), time: 2.1)
        tracker.pointer(at: CGPoint(x: 300, y: 300), time: 2.2, shift: false)
        let first = tracker.undo()
        #expect(first)
        #expect(tracker.pins.isEmpty)
        #expect(tracker.strokes.count == 1)
        let second = tracker.undo()
        #expect(second)
        #expect(tracker.strokes.isEmpty)
        let third = tracker.undo()
        #expect(!third)
        Self.draw(&tracker, [CGPoint(x: 0, y: 0), CGPoint(x: 100, y: 0)], from: 3)
        let marks = tracker.finish()
        #expect(marks.strokes.map(\.number) == [1])
    }

    @Test func undoTakesBackAStrokeStillHeld() {
        var tracker = InkTracker(display: Self.display)
        Self.draw(&tracker, [CGPoint(x: 0, y: 0), CGPoint(x: 100, y: 0)], from: 1)
        // ⌘Z before the sample that sees ⇧ released.
        let undone = tracker.undo()
        #expect(undone)
        tracker.pointer(at: CGPoint(x: 100, y: 0), time: 2, shift: false)
        #expect(tracker.strokes.isEmpty)
    }

    @Test func finishingEndsAStrokeInProgress() {
        var tracker = InkTracker(display: Self.display)
        Self.draw(&tracker, [CGPoint(x: 0, y: 0), CGPoint(x: 50, y: 0)], from: 1)
        let marks = tracker.finish()
        #expect(marks.strokes.count == 1)
    }

    /// Touches a finger down at the first point, moves it along the rest, one sample every 10 ms from `from`, and
    /// lifts it 10 ms after the last.
    static func touch(_ tracker: inout InkTracker, _ points: [CGPoint], from: Double) {
        tracker.touchBegan(at: points[0], time: from)
        for (index, point) in points.enumerated().dropFirst() {
            tracker.touchMoved(at: point, time: from + Double(index) * 0.01)
        }
        tracker.touchEnded(at: points[points.count - 1], time: from + Double(points.count) * 0.01)
    }

    @Test func aFingerDragDrawsAStrokeFromWhereItTouchedToWhereItLifted() {
        var tracker = InkTracker(display: Self.display)
        tracker.touchBegan(at: CGPoint(x: 100, y: 100), time: 1)
        tracker.touchMoved(at: CGPoint(x: 150, y: 100), time: 1.1)
        tracker.touchMoved(at: CGPoint(x: 200, y: 100), time: 1.2)
        #expect(tracker.current?.count == 3, "it shows while the finger is down")
        #expect(tracker.strokes.isEmpty)
        tracker.touchEnded(at: CGPoint(x: 200, y: 100), time: 1.3)
        #expect(tracker.current == nil)
        let stroke = try! #require(tracker.strokes.first)
        #expect(stroke.number == 1)
        #expect(stroke.points.first == TimedPoint(t: 1, x: 0.1, y: 0.2))
        #expect(stroke.points.last == TimedPoint(t: 1.3, x: 0.2, y: 0.2))
        #expect(tracker.clicks.isEmpty && tracker.pins.isEmpty, "a finger's touch is not a click")
    }

    @Test func aFingerPathUnderTwelvePointsIsNotInk() {
        var tracker = InkTracker(display: Self.display)
        Self.touch(&tracker, [CGPoint(x: 100, y: 100), CGPoint(x: 120, y: 100), CGPoint(x: 100, y: 100)], from: 1)
        #expect(tracker.strokes.count == 1, "40 pt there and back is ink")
        Self.touch(&tracker, [CGPoint(x: 300, y: 100), CGPoint(x: 305, y: 100), CGPoint(x: 311, y: 100)], from: 2)
        #expect(tracker.strokes.count == 1, "11 pt is not ink")
        #expect(tracker.pins.count == 1, "but a short, small touch is a tap")
    }

    @Test func aFingerTapDropsAPinWhereItTouched() {
        var tracker = InkTracker(display: Self.display)
        tracker.touchBegan(at: CGPoint(x: 500, y: 250), time: 1)
        tracker.touchMoved(at: CGPoint(x: 504, y: 252), time: 1.1)
        tracker.touchEnded(at: CGPoint(x: 504, y: 252), time: 1.2)
        #expect(tracker.pins == [Pin(number: 1, time: 1, x: 0.5, y: 0.5)])
        #expect(tracker.strokes.isEmpty && tracker.clicks.isEmpty)
    }

    @Test func aFingerHeldTooLongIsNothing() {
        var tracker = InkTracker(display: Self.display)
        tracker.touchBegan(at: CGPoint(x: 500, y: 250), time: 1)
        tracker.touchEnded(at: CGPoint(x: 502, y: 250), time: 2.2)
        let marks = tracker.finish()
        #expect(marks == NoteMarks())
    }

    @Test func aSecondFingerWhileOneIsDownIsIgnored() {
        var tracker = InkTracker(display: Self.display)
        tracker.touchBegan(at: CGPoint(x: 100, y: 100), time: 1)
        tracker.touchMoved(at: CGPoint(x: 200, y: 100), time: 1.1)
        tracker.touchBegan(at: CGPoint(x: 800, y: 400), time: 1.15)
        tracker.touchMoved(at: CGPoint(x: 300, y: 100), time: 1.2)
        tracker.touchEnded(at: CGPoint(x: 300, y: 100), time: 1.3)
        #expect(tracker.strokes.count == 1)
        #expect(tracker.strokes.first?.points.first == TimedPoint(t: 1, x: 0.1, y: 0.2))
        #expect(tracker.pins.isEmpty)
    }

    @Test func aFingerDrawsNothingWhileShiftIsDrawing() {
        var tracker = InkTracker(display: Self.display)
        Self.draw(&tracker, [CGPoint(x: 100, y: 100), CGPoint(x: 200, y: 100)], from: 1)
        Self.touch(&tracker, [CGPoint(x: 600, y: 400), CGPoint(x: 800, y: 400)], from: 1.05)
        Self.touch(&tracker, [CGPoint(x: 900, y: 50)], from: 1.1)
        #expect(tracker.current?.first == TimedPoint(t: 1, x: 0.1, y: 0.2), "the stroke shown is the pointer's")
        tracker.pointer(at: CGPoint(x: 200, y: 100), time: 1.2, shift: false)
        #expect(tracker.strokes.map { $0.points.first } == [TimedPoint(t: 1, x: 0.1, y: 0.2)])
        #expect(tracker.pins.isEmpty)
    }

    @Test func aFingerDrawsNothingWhileAShiftPressIsDown() {
        var tracker = InkTracker(display: Self.display)
        tracker.buttonDown(at: CGPoint(x: 500, y: 250), time: 1, shift: true)
        tracker.pointer(at: CGPoint(x: 500, y: 250), time: 1.05, shift: false)
        Self.touch(&tracker, [CGPoint(x: 100, y: 100), CGPoint(x: 200, y: 100)], from: 1.1)
        tracker.buttonUp(at: CGPoint(x: 500, y: 250), time: 1.2)
        #expect(tracker.strokes.isEmpty)
        #expect(tracker.pins == [Pin(number: 1, time: 1, x: 0.5, y: 0.5)])
    }

    @Test func shiftDrawsNothingWhileAFingerIsDownAndAShiftClickIsAClick() {
        var tracker = InkTracker(display: Self.display)
        tracker.touchBegan(at: CGPoint(x: 100, y: 100), time: 1)
        tracker.touchMoved(at: CGPoint(x: 200, y: 100), time: 1.1)
        Self.draw(&tracker, [CGPoint(x: 500, y: 250), CGPoint(x: 700, y: 250)], from: 1.12)
        tracker.buttonDown(at: CGPoint(x: 700, y: 250), time: 1.15, shift: true)
        tracker.buttonUp(at: CGPoint(x: 700, y: 250), time: 1.18)
        #expect(tracker.current?.first == TimedPoint(t: 1, x: 0.1, y: 0.2), "the stroke shown is the finger's")
        tracker.pointer(at: CGPoint(x: 700, y: 250), time: 1.2, shift: false)
        tracker.touchEnded(at: CGPoint(x: 200, y: 100), time: 1.3)
        #expect(tracker.strokes.map { $0.points.first } == [TimedPoint(t: 1, x: 0.1, y: 0.2)])
        #expect(tracker.pins.isEmpty)
        #expect(tracker.clicks == [Click(time: 1.15, x: 0.7, y: 0.5)])
    }

    @Test func undoTakesBackAFingerStrokeOrPinAndFinishEndsOneInProgress() {
        var tracker = InkTracker(display: Self.display)
        Self.touch(&tracker, [CGPoint(x: 0, y: 0), CGPoint(x: 100, y: 0)], from: 1)
        Self.touch(&tracker, [CGPoint(x: 300, y: 300)], from: 2)
        #expect(tracker.pins.count == 1)
        let pinUndone = tracker.undo(), strokeUndone = tracker.undo()
        #expect(pinUndone && strokeUndone)
        #expect(tracker.pins.isEmpty && tracker.strokes.isEmpty)
        tracker.touchBegan(at: CGPoint(x: 0, y: 0), time: 3)
        tracker.touchMoved(at: CGPoint(x: 100, y: 0), time: 3.1)
        let drawingUndone = tracker.undo()
        #expect(drawingUndone, "a stroke still being drawn is the newest mark")
        tracker.touchEnded(at: CGPoint(x: 100, y: 0), time: 3.2)
        #expect(tracker.strokes.isEmpty)
        tracker.touchBegan(at: CGPoint(x: 0, y: 0), time: 4)
        tracker.touchMoved(at: CGPoint(x: 100, y: 0), time: 4.1)
        let marks = tracker.finish()
        #expect(marks.strokes.count == 1)
    }

    @Test func placesOffTheDisplayAreKeptOnIt() {
        var tracker = InkTracker(display: Self.display)
        tracker.buttonDown(at: CGPoint(x: -20, y: 900), time: 1, shift: false)
        #expect(tracker.clicks == [Click(time: 1, x: 0, y: 1)])
    }
}
