import AppKit
import DesignCore

/// Draws the pill (ARCHITECTURE.md, section 8, "The pill"): the body that drops down from the band and morphs between
/// forms on the spring, the cancel bud joined to it, and what each form holds, which fades out before the next fades
/// in. Everything is a Core Animation layer, and every motion and fade is computed for the frame's moment; a display
/// link runs only while something moves or fades and the view is on screen, at most 60 frames a second, and each
/// frame writes only what changed. It draws and takes no clicks: the overlay's controls panel does.
///
/// The view covers part of one screen; `origin` is the screen point (top left, y down) at its top-left corner, so the
/// geometry, which is in screen points, can be drawn wherever the panel is.
final class PillView: NSView {
    /// A fixed voice and moment, for snapshots: the wave draws this trace instead of the feed's.
    struct FixedWave {
        var trace: DotWave.Trace
        var now: Double
        var level: Double
    }

    /// The screen point at the view's top-left corner.
    var origin: CGPoint = .zero {
        didSet { if origin != oldValue { render(at: motionNow) } }
    }
    /// Called once each time the pill has gone back to rest after being hidden, so the overlay can take its panels
    /// off the screen.
    var onRest: (() -> Void)?
    /// The control held down, drawn dimmer.
    var pressed: PillControl.Kind? {
        didSet { if pressed != oldValue { render(at: motionNow) } }
    }
    private(set) var scene: PillScene?

    private let levels: LevelFeed?
    private let clock: () -> TimeInterval
    private let fixedWave: FixedWave?
    /// A fixed moment on the motion clock, for snapshots and tests; nil follows the display. Setting it draws that
    /// moment.
    var fixedMotionTime: CFTimeInterval? {
        didSet { if let fixedMotionTime, fixedMotionTime != oldValue { render(at: fixedMotionTime) } }
    }

    private struct GeometryKey: Equatable {
        var shape: PillBody
        var budCentre: Double?
        var budRadius: Double?
        var budNeck: CancelBud.Neck?
        var budY: Double
        var ceiling: Double
        var origin: CGPoint
        var bounds: CGRect
    }

    private var screen: ScreenTopology?
    private var look = PillAppearance()
    private var body: MovingBody?
    private var bud = CancelBud.Model()
    /// A bud that sets out once the body has dropped into place: when, and the circle it rests in.
    private var budDue: (time: CFTimeInterval, resting: (centre: Double, radius: Double))?
    private var recorder = DotWave.Recorder()
    private var restReported = true
    /// The body's opacity: in as it drops down, out as it goes back up. Its target says whether it was last asked to
    /// show.
    private var bodyOpacity = Fade(0)
    /// The geometry last written into the pill's outline and cancel-glyph shape layers. Once the drop-in spring
    /// settles, frames with unchanged geometry skip `PillPath.outline` (and `CGPath.union` in toggle mode) and the
    /// shape layer path reassignments, updating only the animated dots or shimmer.
    private var cachedGeometry: GeometryKey?

    private let edge = CAShapeLayer()
    private let edgeMask = CAShapeLayer()
    private let fill = CAShapeLayer()
    private let contentHolder = CALayer()
    private let contentMask = CAShapeLayer()
    /// Holds what the pill shows, in the screen's points (`PillContent.plane`): its bounds are the part of the screen
    /// the view covers, so whatever the panel does, each layer in it stays where it is on the screen, and what is
    /// leaving, which is never placed again, fades where it was drawn.
    private let contentPlane = CALayer()
    private let glyph = CAShapeLayer()
    private var current: PillContent?
    private var leaving: [PillContent] = []
    private var link: CADisplayLink?
    private var timeTimer: Timer?

    /// `levels` feeds the wave, read at `clock()`, the session's monotonic time, which the displays' start times are
    /// on. Snapshots pass a `fixedWave` and a `fixedMotionTime` so the picture never depends on the clock.
    init(levels: LevelFeed?, clock: @escaping () -> TimeInterval, fixedWave: FixedWave? = nil,
         fixedMotionTime: CFTimeInterval? = nil) {
        self.levels = levels
        self.clock = clock
        self.fixedWave = fixedWave
        self.fixedMotionTime = fixedMotionTime
        super.init(frame: .zero)
        wantsLayer = true
        layerContentsRedrawPolicy = .never
        guard let root = layer else { return }
        root.actions = ["sublayers": NSNull()]
        edge.fillColor = nil
        edge.lineJoin = .round
        edge.mask = edgeMask
        glyph.fillColor = nil
        glyph.strokeColor = NSColor(Palette.ink).cgColor
        glyph.lineWidth = 1.6
        glyph.lineCap = .round
        contentHolder.mask = contentMask
        contentPlane.actions = ["sublayers": NSNull()]
        contentHolder.addSublayer(contentPlane)
        for part in [fill, edge, contentHolder, glyph] as [CALayer] { root.addSublayer(part) }
        setAccessibilityElement(false)
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("init(coder:) is not supported") }

    override func accessibilityChildren() -> [Any]? { [] }

    override func hitTest(_ point: NSPoint) -> NSView? { nil }

    isolated deinit {
        link?.invalidate()
        timeTimer?.invalidate()
    }

    private var motionNow: CFTimeInterval { fixedMotionTime ?? CACurrentMediaTime() }

    /// Forgets what was shown, so the next display appears from rest: the pill moving to another screen for a new
    /// dictation drops down on that screen.
    func reset() {
        stopLink()
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        current?.layer.removeFromSuperlayer()
        for content in leaving { content.layer.removeFromSuperlayer() }
        CATransaction.commit()
        current = nil
        leaving = []
        scene = nil
        screen = nil
        body = nil
        bud = CancelBud.Model()
        budDue = nil
        restReported = true
        bodyOpacity = Fade(0)
        cachedGeometry = nil
    }

    // MARK: - What to show

    /// Shows `next`. `animated` false puts everything in place at once (a pill appearing on a new screen, snapshots);
    /// otherwise the body springs and the content hands over, or with Reduce Motion cross-fades.
    func update(_ next: PillScene, appearance: PillAppearance, animated: Bool) {
        let now = motionNow
        let display = next.display, screen = next.screen
        let wasHidden = scene.map { $0.display == .hidden } ?? true
        // A pill that is up and changes screens takes its new place at once; one that is appearing drops down on the
        // new screen.
        let moved = !wasHidden && screen != self.screen
        let travels = animated && !appearance.reduceMotion && !moved
        let fades = animated && !moved
        self.screen = screen
        self.look = appearance
        layer?.contentsScale = screen.scale

        CATransaction.begin()
        CATransaction.setDisableActions(true)
        if fades, appearance.reduceMotion {
            // Nothing travels: the old form cross-fades into the new.
            for part in [edge, fill, glyph] as [CALayer] {
                let fade = CATransition()
                fade.type = .fade
                fade.duration = Motion.crossFade
                part.add(fade, forKey: "fade")
            }
        }
        moveBody(to: next, from: wasHidden, travels: travels, at: now)
        handOver(to: next, animated: fades, dropping: travels && wasHidden, at: now)
        applyLook(showing: display != .hidden, animated: fades, at: now)
        scene = next
        // What leaves fades out, and the body after it; the panels must stay up until both have gone.
        if display == .hidden, !wasHidden { restReported = false }
        CATransaction.commit()

        render(at: now)
        scheduleTime()
        runIfNeeded(at: now)
    }

    private func moveBody(to next: PillScene, from wasHidden: Bool, travels: Bool, at now: CFTimeInterval) {
        guard let screen else { return }
        let target = next.layout.body
        let rest = PillGeometry.layout(.rest, on: screen).body
        // The rest touches the foot of the band: nothing of the body ever rises above it.
        let ceiling = Double(rest.frame.minY)
        if body == nil { body = MovingBody(wasHidden ? rest : target, ceiling: ceiling) }
        body?.ceiling = ceiling
        if travels {
            // Appearing from rest it drops down from the band; called back while still going back up, it turns
            // round from where it is.
            if wasHidden, restReported { body?.snap(to: rest) }
            // Leaving, it holds still while what it holds fades, so nothing is clipped as it goes.
            body?.move(to: target, at: now, delay: next.display == .hidden ? Motion.handover : 0)
        } else if next.display == .hidden, !wasHidden {
            // Nothing travels: it fades where it is.
            if let shape = body?.body(at: now) { body?.snap(to: shape) }
        } else {
            body?.snap(to: target)
        }
        let resting = next.layout.cancel.map { (centre: Double($0.midX), radius: Double($0.width) / 2) }
        if travels, wasHidden, !bud.isShowing, let resting {
            // Dropping down, the bud waits until the body is on its line.
            budDue = (now + Motion.drop, resting)
            return
        }
        budDue = nil
        let current = body?.body(at: now).frame ?? target.frame
        bud.update(resting: resting, from: Double(current.maxX), to: Double(target.frame.maxX),
                   endRadius: Double(target.frame.height) / 2, animated: travels, now: now)
    }

    /// What becomes of the body's fade at an update. A change of visibility replaces whatever fade was
    /// running or still waiting to begin, so an old fade-out never dims a pill shown again; an update that leaves the
    /// visibility as it was lets a fade in progress finish, unless it puts everything in place at once.
    static func bodyFade(wasShowing: Bool, showing: Bool, animated: Bool) -> (cancel: Bool, start: Bool) {
        let changed = wasShowing != showing
        return (cancel: changed || !animated, start: changed && animated)
    }

    /// The body's colours, and whether it shows: it fades in as it drops down and out as it goes back up.
    private func applyLook(showing: Bool, animated: Bool, at now: CFTimeInterval) {
        fill.fillColor = NSColor(Palette.pill).cgColor
        edge.strokeColor = NSColor(Palette.edge).cgColor
        // Twice the edge, clipped to the outline: its inner half shows over the fill's own antialiased rim, so the
        // edge is exactly its width, crisp, and nothing is drawn outside the outline.
        edge.lineWidth = CGFloat(2 * DictationPill.edgeWidth(highContrast: look.increaseContrast))
        let opacity = showing ? 1.0 : 0
        let step = Self.bodyFade(wasShowing: bodyOpacity.target > 0, showing: showing, animated: animated)
        if step.start {
            let schedule = Motion.bodyFade(showing: showing, reduceMotion: look.reduceMotion)
            bodyOpacity.move(to: opacity, at: now, delay: schedule.delay, duration: schedule.duration)
        } else if step.cancel {
            bodyOpacity.snap(to: opacity)
        }
    }

    /// What the pill holds leaves and the next arrives. `dropping`: the pill is appearing from its rest, and what it
    /// holds waits until the body has nearly dropped into place.
    private func handOver(to next: PillScene, animated: Bool, dropping: Bool, at now: CFTimeInterval) {
        let key = PillContent.Key(next.display)
        if let current, current.key == key {
            current.configure(next, view: self)
            return
        }
        let reduce = look.reduceMotion
        let replacing = current != nil
        if let current {
            current.leave(at: now, animated: animated, duration: reduce ? Motion.crossFade : Motion.handover)
            leaving.append(current)
            self.current = nil
        }
        guard let key else { return }
        let content = PillContent(key: key, arrived: now)
        content.configure(next, view: self)
        contentPlane.addSublayer(content.layer)
        if animated {
            // What leaves goes first; with Reduce Motion the two cross-fade.
            content.arrive(at: now, delay: dropping ? Motion.drop : replacing && !reduce ? Motion.handover : 0,
                           duration: reduce ? Motion.crossFade : Motion.arrival)
        }
        if case .listening = key { recorder = DotWave.Recorder() }
        current = content
    }

    // MARK: - Drawing

    override func layout() {
        super.layout()
        render(at: motionNow)
    }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        if window == nil {
            stopLink()
        } else {
            runIfNeeded(at: motionNow)
        }
    }

    /// The screen point `point` (top left, y down) in the layer's coordinates.
    func local(_ point: CGPoint) -> CGPoint {
        CGPoint(x: point.x - origin.x, y: bounds.height - (point.y - origin.y))
    }

    /// The part of the screen the view covers, in the coordinates the pill's content is placed in.
    var contentArea: CGRect { PillContent.plane(CGRect(origin: origin, size: bounds.size)) }

    /// The body as it is drawn now: the outline's bounds in screen points (top left, y down), the bud included, and its
    /// opacity. Nil before anything has been shown.
    var drawnBody: (frame: CGRect, opacity: Double)? {
        guard body != nil, let path = fill.path else { return nil }
        let box = path.boundingBoxOfPath
        return (CGRect(x: box.minX + origin.x, y: bounds.height + origin.y - box.maxY, width: box.width,
                       height: box.height), Double(fill.opacity))
    }

    /// Where the lines and symbols of what the pill shows are drawn now, in screen points (top left, y down).
    var drawnContent: [CGRect] { (current?.lines ?? []).map(drawn) }

    /// What one form of the pill's content draws now, read from its layers.
    struct DrawnForm {
        var key: PillContent.Key
        /// Whether it is fading out.
        var leaving: Bool
        /// The opacity its fade gives it now.
        var opacity: Double
        /// Where each thing it draws is, in screen points (top left, y down): its lines and symbols, the actions'
        /// capsules, the dots and the aurora dot.
        var marks: [CGRect]
    }

    /// Every form the pill's content draws now: what it holds, then what is still leaving, oldest first.
    var drawnForms: [DrawnForm] {
        let held = current.map { [($0, false)] } ?? []
        return (held + leaving.map { ($0, true) }).map { content, leaving in
            DrawnForm(key: content.key, leaving: leaving, opacity: Double(content.layer.opacity),
                      marks: content.marks.map(drawn))
        }
    }

    /// Where the layer `part` is drawn now, through every layer above it, in screen points (top left, y down).
    private func drawn(_ part: CALayer) -> CGRect {
        guard let root = layer else { return .null }
        let box = part.convert(part.bounds, to: root)
        return CGRect(x: box.minX + origin.x, y: bounds.height + origin.y - box.maxY, width: box.width,
                      height: box.height)
    }

    var scale: CGFloat { CGFloat(screen?.scale ?? 2) }
    var reduceMotion: Bool { look.reduceMotion }
    var increaseContrast: Bool { look.increaseContrast }

    /// Draws the moment `now`: the body, the bud, and the moving content.
    private func render(at now: CFTimeInterval) {
        guard let body, let scene else { return }
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        if let due = budDue, now >= due.time {
            // The body has dropped: the bud sets out from its end as it was then.
            let end = Double(body.body(at: due.time).frame.maxX)
            bud.update(resting: due.resting, from: end, to: Double(body.target.frame.maxX),
                       endRadius: Double(body.target.frame.height) / 2, animated: true, now: due.time)
            budDue = nil
        }
        bud.advance(to: now)
        let shape = body.isSettled(at: now) ? body.body(at: .infinity) : body.body(at: now)
        let endRadius = Double(shape.frame.height) / 2
        let budY = Double(scene.layout.cancel?.midY ?? shape.frame.midY)
        let budFrame = bud.frame(at: bud.needsFrames(at: now) ? now : .infinity,
                                 end: Double(shape.frame.maxX), endRadius: endRadius, y: budY)
        let geometryKey = GeometryKey(shape: shape, budCentre: budFrame?.centre, budRadius: budFrame?.radius,
                                      budNeck: budFrame?.neck, budY: budY, ceiling: body.ceiling,
                                      origin: origin, bounds: bounds)
        if cachedGeometry != geometryKey {
            let boundsChanged = cachedGeometry?.bounds != bounds
            cachedGeometry = geometryKey
            var flip = CGAffineTransform(a: 1, b: 0, c: 0, d: -1, tx: -origin.x, ty: bounds.height + origin.y)
            let outline = PillPath.outline(shape, bud: budFrame, budY: budY, ceiling: body.ceiling).copy(using: &flip)
            edge.path = outline
            edgeMask.path = outline
            fill.path = outline
            contentMask.path = outline
            if boundsChanged {
                for part in [edge, edgeMask, fill, contentHolder, contentMask, glyph] as [CALayer] { part.frame = bounds }
            }
            if let budFrame {
                let centre = local(CGPoint(x: budFrame.centre, y: budY))
                let arm = 3.6
                let cross = CGMutablePath()
                cross.move(to: CGPoint(x: centre.x - arm, y: centre.y - arm))
                cross.addLine(to: CGPoint(x: centre.x + arm, y: centre.y + arm))
                cross.move(to: CGPoint(x: centre.x - arm, y: centre.y + arm))
                cross.addLine(to: CGPoint(x: centre.x + arm, y: centre.y - arm))
                glyph.path = cross
            }
        }
        let area = contentArea
        let areaChanged = contentPlane.bounds != area || contentPlane.position != CGPoint(x: bounds.midX, y: bounds.midY)
        if areaChanged {
            contentPlane.bounds = area
            contentPlane.position = CGPoint(x: bounds.midX, y: bounds.midY)
        }
        let opacity = Float(bodyOpacity.value(at: now))
        if fill.opacity != opacity {
            fill.opacity = opacity
            edge.opacity = opacity
        }

        if let budFrame {
            var cancelHeld = false
            if case .cancel = pressed { cancelHeld = true }
            let glyphOpacity = Float(budFrame.glyphAlpha * (cancelHeld ? 0.5 : 1)) * opacity
            if glyph.opacity != glyphOpacity { glyph.opacity = glyphOpacity }
            if glyph.isHidden { glyph.isHidden = false }
        } else if !glyph.isHidden {
            glyph.isHidden = true
        }

        let sessionNow = fixedWave?.now ?? clock()
        if let current {
            if areaChanged { current.place(scene, view: self) }
            if case .listening = current.key {
                var trace = recorder.trace, level = recorder.level
                if let fixedWave {
                    trace = fixedWave.trace
                    level = fixedWave.level
                } else if let levels {
                    let reading = levels.level(at: sessionNow)
                    recorder.record(reading.level, capture: reading.capture, at: sessionNow)
                    trace = recorder.trace
                    level = reduceMotion ? reading.level : recorder.level
                }
                current.drawWave(scene, trace: trace, level: level, now: sessionNow, view: self)
            } else if case .waiting = current.key {
                current.drawShimmer(scene, sweep: DotWave.sweep(at: now - current.arrived), view: self)
            }
            var stopHeld = false
            if case .stop = pressed { stopHeld = true }
            current.dim(stopHeld ? 0.6 : 1, action: pressedAction)
            current.showFade(at: now)
        }
        leaving.removeAll { content in
            content.showFade(at: now)
            guard let end = content.leftAt, now >= end else { return false }
            content.layer.removeFromSuperlayer()
            return true
        }
        CATransaction.commit()

        if scene.display == .hidden, !restReported, body.isSettled(at: now), !bud.isShowing,
           bodyOpacity.isSettled(at: now), leaving.isEmpty {
            restReported = true
            onRest?()
        }
    }

    private var pressedAction: String? {
        if case .action(_, let id) = pressed { return id }
        return nil
    }

    // MARK: - The clock

    /// Whether anything moves at `now`: the body or the bud on their springs, a fade, the live wave (which with
    /// Reduce Motion still changes at each level, without travelling), or the shimmer.
    private func needsFrames(at now: CFTimeInterval) -> Bool {
        guard let body, let scene else { return false }
        if !body.isSettled(at: now) || bud.needsFrames(at: now) || budDue != nil { return true }
        if !bodyOpacity.isSettled(at: now) { return true }
        if !leaving.isEmpty || current?.isFading(at: now) == true { return true }
        if scene.display == .hidden { return !restReported }
        switch scene.display {
        case .listening: return true
        case .waiting: return !reduceMotion
        case .hidden, .notice: return false
        }
    }

    private func runIfNeeded(at now: CFTimeInterval) {
        guard fixedMotionTime == nil, window != nil, needsFrames(at: now) else { return }
        let wanted: Float = reduceMotion && body?.isSettled(at: now) == true ? 15 : 60
        if let link, link.preferredFrameRateRange.maximum == wanted { return }
        stopLink()
        let link = displayLink(target: PillTick(self), selector: #selector(PillTick.tick(_:)))
        link.preferredFrameRateRange = CAFrameRateRange(minimum: min(wanted, 30), maximum: wanted, preferred: wanted)
        link.add(to: .main, forMode: .common)
        self.link = link
    }

    private func stopLink() {
        link?.invalidate()
        link = nil
    }

    fileprivate func tick(_ link: CADisplayLink) {
        let now = link.targetTimestamp
        render(at: now)
        if !needsFrames(at: now) {
            stopLink()
        } else if reduceMotion, link.preferredFrameRateRange.maximum > 15, body?.isSettled(at: now) == true {
            runIfNeeded(at: now)
        }
    }

    /// While listening, redraws the elapsed time at each whole second of it.
    private func scheduleTime() {
        timeTimer?.invalidate()
        timeTimer = nil
        guard fixedMotionTime == nil, case .listening(let listening) = scene?.display else { return }
        let elapsed = clock() - listening.started
        let untilNext = max(1 - elapsed.truncatingRemainder(dividingBy: 1), 0.01)
        let timer = Timer(timeInterval: untilNext, repeats: false) { [weak self] _ in
            MainActor.assumeIsolated {
                guard let self, let scene = self.scene else { return }
                CATransaction.begin()
                CATransaction.setDisableActions(true)
                self.current?.configure(scene, view: self)
                CATransaction.commit()
                self.scheduleTime()
            }
        }
        RunLoop.main.add(timer, forMode: .common)
        timeTimer = timer
    }

    /// The elapsed time for a listening display, at the clock's now.
    func elapsed(since started: TimeInterval) -> TimeInterval {
        clock() - started
    }
}

/// The display link's target, which holds the view weakly: a display link retains its target.
private final class PillTick: NSObject {
    private weak var view: PillView?

    init(_ view: PillView) {
        self.view = view
    }

    @objc func tick(_ link: CADisplayLink) {
        MainActor.assumeIsolated {
            guard let view else { return link.invalidate() }
            view.tick(link)
        }
    }
}
