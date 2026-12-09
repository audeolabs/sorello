import CoreGraphics
import Foundation

/// Turns the pointer, ⇧ and the left button into a note's marks (ARCHITECTURE.md, section 14, "Marks"). A pure state
/// machine: the adapter feeds it what it reads, in time order, with places in points of the recorded display from its
/// top left, and it keeps strokes, pins and clicks as fractions of that display.
///
/// - While ⇧ is held, moving the pointer draws. Releasing ⇧ ends the stroke; one under `minimumInk` long is not ink.
/// - A click whose button goes down while ⇧ is held, before that hold has drawn ink, drops a pin where the button went
///   down, if the press moved less than `pinSlop` and lasted less than `pinDuration`; ⇧ may be let go first. A click
///   later in the same hold, or one during which it draws ink, is drawing.
/// - Any other left click is a click.
/// - On a touch screen a finger draws without ⇧: a drag is a stroke, a short small tap a pin. One finger at a time.
/// - One thing draws at a time: a finger is ignored while ⇧ is held or a ⇧-press is down, and while a finger is down
///   ⇧ draws nothing and a ⇧-click is a click.
/// - `undo` removes the last stroke or pin.
public struct InkTracker: Sendable {
    /// Shorter than this, in points, a ⇧ hold's path is not ink.
    public static let minimumInk: Double = 12
    /// A ⇧-click that moves this far, in points, is not a pin.
    public static let pinSlop: Double = 12
    /// A ⇧-click held this long, in seconds, is not a pin.
    public static let pinDuration: Double = 1

    /// The display's size in points.
    public let display: CGSize

    public private(set) var strokes: [Stroke] = []
    public private(set) var pins: [Pin] = []
    public private(set) var clicks: [Click] = []

    /// The ⇧ hold in progress.
    private struct Hold {
        /// The path since the hold began, or since the pin it dropped.
        var path: [TimedPoint]
        /// Its length in points.
        var length: Double = 0
        /// The press made in this hold before it drew ink, which may yet be a pin.
        var press: Press?
        /// Whether it has drawn ink: once it has, a click is part of the drawing.
        var isInk: Bool { length >= InkTracker.minimumInk }
    }

    /// A ⇧-press that may be a pin: the button went down during a ⇧ hold that had drawn no ink, and none has been
    /// drawn since.
    private struct Press {
        var time: Double
        var at: CGPoint
        var farthest: Double = 0
    }

    /// A finger on the screen.
    private struct Touch {
        var path: [TimedPoint]
        var length: Double = 0
        /// Where and when it touched.
        var at: CGPoint
        var time: Double
        var last: CGPoint
        var farthest: Double = 0
        var isInk: Bool { length >= InkTracker.minimumInk }
    }

    /// What is drawing now. One thing draws at a time: a finger, or the pointer with ⇧ or a ⇧-press; whichever began
    /// first keeps it until it ends.
    private enum Gesture {
        case idle
        case touch(Touch)
        /// ⇧ is held.
        case hold(Hold)
        /// A press that may be a pin, with ⇧ not held: let go while the button was down, before the hold drew ink, or
        /// not yet seen held by a sample.
        case press(Press)
    }

    private enum Mark { case stroke, pin }

    private var gesture: Gesture = .idle
    private var last: CGPoint?
    /// The marks in the order they were made, for undo.
    private var made: [Mark] = []

    public init(display: CGSize) {
        self.display = display
    }

    /// The stroke being drawn now, once it is long enough to be ink.
    public var current: [TimedPoint]? {
        switch gesture {
        case .touch(let touch) where touch.isInk: touch.path
        case .hold(let hold) where hold.isInk: hold.path
        default: nil
        }
    }

    /// A finger touched the screen at `point`. Ignored while anything else is drawing.
    public mutating func touchBegan(at point: CGPoint, time: Double) {
        settlePress(at: time)
        guard case .idle = gesture else { return }
        gesture = .touch(Touch(path: [fraction(point, time)], at: point, time: time, last: point))
    }

    /// The finger drawing moved to `point`.
    public mutating func touchMoved(at point: CGPoint, time: Double) {
        guard case .touch(var touch) = gesture else { return }
        touch.farthest = max(touch.farthest, distance(touch.at, point))
        if point != touch.last {
            touch.length += distance(touch.last, point)
            touch.path.append(fraction(point, time))
            touch.last = point
        }
        gesture = .touch(touch)
    }

    /// The finger drawing lifted at `point`: a stroke if it drew ink, a pin if it was a tap, otherwise nothing.
    public mutating func touchEnded(at point: CGPoint, time: Double) {
        touchMoved(at: point, time: time)
        guard case .touch(let ended) = gesture else { return }
        gesture = .idle
        if ended.isInk {
            endTouch(ended, at: time)
        } else if ended.farthest < Self.pinSlop, time - ended.time < Self.pinDuration {
            let place = fraction(ended.at, ended.time)
            pins.append(Pin(number: pins.count + 1, time: ended.time, x: place.x, y: place.y))
            made.append(.pin)
        }
    }

    /// The pointer is at `point` at `time`, with ⇧ down or not.
    public mutating func pointer(at point: CGPoint, time: Double, shift: Bool) {
        defer { last = point }
        let here = fraction(point, time)
        if case .press(var press) = gesture {
            press.farthest = max(press.farthest, distance(press.at, point))
            gesture = .press(press)
            settlePress(at: time)
        }
        switch gesture {
        case .touch:
            return
        case .idle:
            if shift { gesture = .hold(Hold(path: [here])) }
        case .press(let press):
            // ⇧ down again while the button is still down: a new hold, in which the press may still be a pin.
            if shift { gesture = .hold(Hold(path: [here], press: press)) }
        case .hold(var hold):
            if var press = hold.press {
                press.farthest = max(press.farthest, distance(press.at, point))
                hold.press = press
            }
            guard shift else {
                endHold(hold, at: time)
                return
            }
            if let previous = last, previous != point {
                hold.length += distance(previous, point)
                hold.path.append(here)
            }
            // A press during which the hold draws ink is part of the drawing.
            if hold.isInk { hold.press = nil }
            gesture = .hold(hold)
        }
    }

    /// The left button went down at `point`.
    public mutating func buttonDown(at point: CGPoint, time: Double, shift: Bool) {
        // The pointer may have moved since the last sample; the press is where it is now, and no ink leads to it.
        defer { last = point }
        let press = Press(time: time, at: point)
        switch gesture {
        case .idle where shift, .press where shift:
            // ⇧ was down at the press, but the samples have not shown it held, or have shown it let go since (a
            // button's event can arrive after them): nothing is held until a sample shows ⇧ down.
            gesture = .press(press)
            return
        case .hold(var hold) where shift:
            if !hold.isInk { hold.press = press }
            gesture = .hold(hold)
            return
        // A press whose button up was missed is no pin.
        case .hold(var hold):
            hold.press = nil
            gesture = .hold(hold)
        case .press:
            gesture = .idle
        case .idle, .touch:
            break
        }
        // A press without ⇧, or while a finger draws, is a click.
        let place = fraction(point, time)
        clicks.append(Click(time: time, x: place.x, y: place.y))
    }

    /// The left button came up at `point`.
    public mutating func buttonUp(at point: CGPoint, time: Double) {
        defer { last = point }
        var press: Press
        switch gesture {
        case .press(let pending):
            press = pending
            gesture = .idle
        case .hold(var hold):
            guard let pending = hold.press else { return }
            press = pending
            hold.press = nil
            gesture = .hold(hold)
        case .idle, .touch:
            return
        }
        press.farthest = max(press.farthest, distance(press.at, point))
        let place = fraction(press.at, press.time)
        guard press.farthest < Self.pinSlop, time - press.time < Self.pinDuration else {
            // Too long or too far for a pin, and no ink: an ordinary click, where and when the button went down.
            clicks.append(Click(time: press.time, x: place.x, y: place.y))
            return
        }
        pins.append(Pin(number: pins.count + 1, time: press.time, x: place.x, y: place.y))
        made.append(.pin)
        // The movement before the pin is not the start of a stroke.
        if case .hold = gesture { gesture = .hold(Hold(path: [fraction(point, time)])) }
    }

    /// A press with ⇧ let go, already too far or too long for a pin, and whose hold drew no ink, is a click now, where
    /// and when the button went down, whatever happens before the button comes up.
    private mutating func settlePress(at time: Double) {
        guard case .press(let press) = gesture,
              press.farthest >= Self.pinSlop || time - press.time >= Self.pinDuration else { return }
        gesture = .idle
        let place = fraction(press.at, press.time)
        clicks.append(Click(time: press.time, x: place.x, y: place.y))
    }

    /// Removes the last stroke or pin. Returns whether there was one.
    @discardableResult
    public mutating func undo() -> Bool {
        // A stroke still being drawn, by a finger or with ⇧ (perhaps released, but not sampled yet), is the newest
        // mark; the rest of it is not drawn.
        if current != nil {
            gesture = .idle
            return true
        }
        guard let mark = made.popLast() else { return false }
        switch mark {
        case .stroke: strokes.removeLast()
        case .pin: pins.removeLast()
        }
        return true
    }

    /// Ends what is in progress, as the note finishes, and returns the marks. A stroke still drawn ends at its last
    /// point.
    public mutating func finish() -> NoteMarks {
        switch gesture {
        case .touch(let touch) where touch.isInk: endTouch(touch, at: nil)
        case .hold(let hold): endHold(hold, at: nil)
        default: break
        }
        gesture = .idle
        return NoteMarks(strokes: strokes, pins: pins, clicks: clicks)
    }

    /// Ends the ⇧ hold. A stroke ends when ⇧ is released, `time`, where the pointer last was. A press it was making
    /// that may still be a pin waits for its button up.
    private mutating func endHold(_ ended: Hold, at time: Double?) {
        gesture = ended.press.map(Gesture.press) ?? .idle
        guard ended.isInk else { return }
        var path = ended.path
        if let time, let lastPoint = path.last, time > lastPoint.t {
            path.append(TimedPoint(t: time, x: lastPoint.x, y: lastPoint.y))
        }
        strokes.append(Stroke(number: strokes.count + 1, points: path))
        made.append(.stroke)
    }

    /// Keeps a finger's stroke, ending at `time` where it last was.
    private mutating func endTouch(_ ended: Touch, at time: Double?) {
        var path = ended.path
        if let time, let lastPoint = path.last, time > lastPoint.t {
            path.append(TimedPoint(t: time, x: lastPoint.x, y: lastPoint.y))
        }
        strokes.append(Stroke(number: strokes.count + 1, points: path))
        made.append(.stroke)
    }

    private func fraction(_ point: CGPoint, _ time: Double) -> TimedPoint {
        let width = max(Double(display.width), 1), height = max(Double(display.height), 1)
        return TimedPoint(t: time, x: min(max(Double(point.x) / width, 0), 1),
                          y: min(max(Double(point.y) / height, 0), 1))
    }

    private func distance(_ a: CGPoint, _ b: CGPoint) -> Double {
        Double(hypot(a.x - b.x, a.y - b.y))
    }
}
