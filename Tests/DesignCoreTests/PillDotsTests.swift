import CoreGraphics
import DesignCore
import Foundation
import Testing

/// ARCHITECTURE.md, section 8: the dots the pill draws, in the screen's points.
@Suite struct PillDotsTests {
    static let screens = [PillGeometryTests.island, PillGeometryTests.notch, PillGeometryTests.external,
                          PillGeometryTests.islandAt1x, PillGeometryTests.narrowIsland]

    static func inside(_ dot: DotWave.Dot, _ box: CGRect) -> Bool {
        dot.x - dot.radius >= Double(box.minX) - 1e-9 && dot.x + dot.radius <= Double(box.maxX) + 1e-9
            && dot.y - dot.radius >= Double(box.minY) - 1e-9 && dot.y + dot.radius <= Double(box.maxY) + 1e-9
    }

    /// The ribbon lies in its box and ends in the aurora dot, at the end of its box, before
    /// the time.
    @Test func theWaveEndsInTheAuroraDotBeforeTheTime() throws {
        var trace = DotWave.Trace()
        for frame in 0 ... 60 { trace.record(Double(frame % 7) / 7, at: Double(frame) / 60) }
        for screen in Self.screens {
            let layout = PillGeometry.layout(.listening(trailing: 30, cancel: false), on: screen)
            let leading = try #require(layout.leading), time = try #require(layout.trailing)
            let box = PillDots.waveBox(in: leading)
            #expect(box.maxX == leading.maxX && box.midY == leading.midY)
            #expect(box.minX == leading.minX - 4 && box.height == 30)
            for still in [false, true] {
                let wave = PillDots.wave(in: box, trace: trace, now: 1, level: 0.7, still: still)
                let mark = try #require(wave.mark)
                #expect(wave.dots.count >= 10)
                for dot in wave.dots + [mark] {
                    #expect(Self.inside(dot, box))
                    let body = layout.body.frame, radius = body.height / 2
                    let x = min(max(dot.x, body.minX + radius), body.maxX - radius)
                    #expect(hypot(dot.x - x, dot.y - body.midY) + dot.radius < radius)
                }
                #expect(abs(mark.y - Double(layout.body.frame.midY)) < 1e-9)
                #expect(wave.dots.contains { abs($0.y - mark.y) > 1 })
                #expect(mark.x > (wave.dots.map(\.x).max() ?? 0))
                #expect(Double(box.maxX) - (mark.x + mark.radius) <= 1)
                #expect(Double(time.minX) - (mark.x + mark.radius) >= PillGeometry.split)
            }
        }
        #expect(PillDots.wave(in: CGRect(x: 0, y: 0, width: 5, height: 30), trace: trace, now: 1, level: 1,
                              still: false).mark == nil)
    }

    @Test func onlySilenceIsFlatAndNeitherTipIsPinned() throws {
        let box = CGRect(x: 6, y: 15, width: 86, height: 24)
        let rest = PillDots.wave(in: box, trace: .init(), now: 0, level: 0, still: false).dots
        #expect(rest.count == 16)
        #expect(rest.allSatisfy { $0.radius == 1.4 })
        let span = try #require(rest.last).x - (try #require(rest.first)).x
        #expect(span >= 69)
        #expect(rest.allSatisfy { $0.y == box.midY })
        #expect(zip(rest, rest.dropFirst()).allSatisfy { ($1.x - $0.x) - $0.radius - $1.radius >= 1.7 - 1e-8 })
        let trace = DotWaveTests.trace(until: 2) { _ in 1 }
        let frames = (0 ... 12).map {
            PillDots.wave(in: box, trace: trace, now: 1.8 + Double($0) / 60, level: 1, still: false).dots
        }
        for (side, tip) in [try #require(rest.first), try #require(rest.last)].enumerated() {
            #expect(frames.allSatisfy { !$0.contains(tip) })
            let heights = try frames.map { dots in
                let edge = try #require(side == 0 ? dots.map(\.x).min() : dots.map(\.x).max())
                let end = dots.filter { abs($0.x - edge) < 1 }
                try #require(!end.isEmpty)
                return end.map(\.y).reduce(0, +) / Double(end.count)
            }
            #expect((heights.max() ?? 0) - (heights.min() ?? 0) > 0.5)
        }
        let held = PillDots.wave(in: box, trace: trace, now: 2, level: 0.8, still: true).dots
        #expect(held.allSatisfy { Self.inside($0, box) })
        #expect(frames.allSatisfy { $0.allSatisfy { Self.inside($0, box) } })
        #expect(held == PillDots.wave(in: box, trace: .init(), now: 50, level: 0.8, still: true).dots)
        #expect(held != rest)
    }

    /// Measure the visible height over several twists. A fold can still turn edge-on for a moment.
    @Test func ordinarySpeechOpensBothTipsAndUsesThePillsHeight() throws {
        let box = CGRect(x: 0, y: 0, width: 90, height: 28)
        let rest = PillDots.wave(in: box, trace: .init(), now: 0, level: 0, still: false).dots
        let left = try #require(rest.first).x, right = try #require(rest.last).x
        func height(_ dots: [DotWave.Dot]) -> Double {
            guard let bottom = dots.map({ $0.y + $0.radius }).max(),
                  let top = dots.map({ $0.y - $0.radius }).min() else { return 0 }
            return bottom - top
        }
        var trace = DotWave.Trace()
        var leftHeight = 0.0, rightHeight = 0.0, fullHeight = 0.0
        for frame in 0 ... 180 {
            let time = Double(frame) / 60
            trace.record(0.58, at: time)
            guard frame > 60 else { continue }
            let wave = PillDots.wave(in: box, trace: trace, now: time, level: 0.58, still: false)
            let visible = wave.dots.filter { $0.brightness > 0.05 }
            leftHeight += height(visible.filter { $0.x < left + 2 })
            rightHeight += height(visible.filter { $0.x > right - 2 })
            fullHeight += height(visible)
        }
        #expect(leftHeight / 120 > 5)
        #expect(rightHeight / 120 > 5)
        #expect(fullHeight / 120 > 23)
    }

    /// Both ends bow left at the centre line. Track their silhouettes through many twists.
    @Test func theRibbonFollowsTheCapsuleAndClearsTheRecordingDot() throws {
        let box = CGRect(x: 8, y: 4, width: 90, height: 28)
        var trace = DotWave.Trace()
        var middle = [Double](), wings = [Double]()
        for frame in 0 ... 180 {
            let t = Double(frame) / 60
            trace.record(1, at: t)
            guard frame > 60 else { continue }
            let wave = PillDots.wave(in: box, trace: trace, now: t, level: 1, still: false)
            let mark = try #require(wave.mark)
            #expect(wave.dots.allSatisfy { Self.inside($0, box) })
            #expect(wave.dots.allSatisfy { hypot($0.x - mark.x, $0.y - mark.y) >= mark.radius + $0.radius + 1 })
            for dot in wave.dots where dot.brightness > 0.05 {
                let height = abs(dot.y - box.midY)
                if height <= 0.5 { middle.append(dot.x) }
                if (7 ... 9).contains(height) { wings.append(dot.x) }
            }
        }
        let left = try #require(middle.min()), right = try #require(middle.max())
        let upperLeft = try #require(wings.min()), upperRight = try #require(wings.max())
        #expect(upperLeft - left > 2)
        #expect(upperRight - right > 2)
    }

    @Test func aSyllableTravelsLeftThenSettles() throws {
        let box = PillDots.waveBox(in: CGRect(x: 0, y: 0, width: PillGeometry.waveWidth, height: 36))
        func frame(_ t: Double) -> [DotWave.Dot] {
            let trace = DotWaveTests.trace(until: t) { (0.3 ... 0.4).contains($0) ? 1 : 0 }
            return PillDots.wave(in: box, trace: trace, now: t, level: 0, still: false).dots
        }
        func centre(_ t: Double) throws -> Double {
            let xs = frame(t).filter { abs($0.y - box.midY) > 0.25 }.map(\.x)
            return (try #require(xs.min()) + (try #require(xs.max()))) / 2
        }
        let travel = try centre(0.65) - centre(0.95)
        #expect((22 ... 36).contains(travel))
        #expect(frame(1.8) == frame(0))
    }

    /// The wait is one row in its box at an even pitch, centred, on the body's middle line; the spot sweeps it from
    /// left to right.
    @Test func theShimmerSweepsOneRow() throws {
        for screen in Self.screens {
            let layout = PillGeometry.layout(.waiting(trailing: nil), on: screen)
            let box = try #require(layout.leading)
            var brightestX: [Double] = []
            for sweep in stride(from: -0.3, through: 1.3, by: 0.05) {
                let dots = PillDots.shimmer(in: box, sweep: sweep, still: false)
                #expect(dots.count >= 6)
                for dot in dots {
                    #expect(Self.inside(dot, box))
                    #expect(abs(dot.y - Double(layout.body.frame.midY)) < 1e-9)
                }
                if let lit = dots.max(by: { $0.brightness < $1.brightness }), lit.brightness > 0.9 {
                    brightestX.append(lit.x)
                }
                let xs = dots.map(\.x)
                for (a, b) in zip(xs, xs.dropFirst()) {
                    #expect(abs(b - a - DotWave.pitch) < 1e-9, "the row's pitch breaks")
                }
                let first = try #require(xs.first), last = try #require(xs.last)
                #expect(abs((first - Double(box.minX)) - (Double(box.maxX) - last)) < 1e-9, "the row is off centre")
            }
            #expect(brightestX == brightestX.sorted(), "the spot does not sweep left to right")
            #expect(Set(brightestX).count >= 4)
        }
        #expect(PillDots.shimmer(in: CGRect(x: 0, y: 0, width: 8, height: 30), sweep: 0.5, still: false).isEmpty)
    }

    /// With Reduce Motion the wait is a still row with its middle dot lit, whatever the sweep.
    @Test func theStillWaitLightsItsMiddle() throws {
        for screen in Self.screens {
            let box = try #require(PillGeometry.layout(.waiting(trailing: nil), on: screen).leading)
            let dots = PillDots.shimmer(in: box, sweep: 0.2, still: true)
            let lit = dots.filter { $0.brightness > 0.9 }
            #expect(dots.filter { $0.brightness <= 0.45 + 1e-9 }.count == dots.count - lit.count)
            #expect(PillDots.shimmer(in: box, sweep: 0.9, still: true) == dots)
            #expect(lit.count == 1)
            let middle = Double(box.midX)
            let nearest = dots.min { abs($0.x - middle) < abs($1.x - middle) }
            #expect(lit.first?.x == nearest?.x)
        }
    }
}

/// ARCHITECTURE.md, section 8, "The mark": a short row of dots rising into the larger aurora dot.
@Suite struct SorelloMarkTests {
    @Test func theRowRisesIntoTheAuroraDot() throws {
        let row = SorelloMark.row
        #expect(row.count >= 3)
        for (a, b) in zip(row, row.dropFirst()) {
            #expect(b.radius > a.radius && b.brightness >= a.brightness)
            #expect(abs(b.x - a.x - a.radius - b.radius - SorelloMark.gap) < 1e-9, "uneven gaps")
        }
        let last = try #require(row.last)
        #expect(SorelloMark.accent.radius > last.radius)
        #expect(SorelloMark.accent.x - SorelloMark.accent.radius - last.x - last.radius > SorelloMark.gap)
        #expect((row + [SorelloMark.accent]).allSatisfy { $0.y == 0 })
    }

    /// Fitted into any box, the mark fills it along one side, centred, undistorted, and every dot stays inside.
    @Test func theMarkFitsItsBoxCentred() throws {
        for (w, h) in [(1024.0, 1024.0), (22.0, 16.0), (300.0, 20.0), (19.0, 19.0)] {
            for weight in [1.0, 1.4] {
                let mark = SorelloMark.fitted(x: 10, y: 20, width: w, height: h, weight: weight)
                let dots = mark.row + [mark.accent]
                let minX = try #require(dots.map { $0.x - $0.radius }.min())
                let maxX = try #require(dots.map { $0.x + $0.radius }.max())
                let minY = try #require(dots.map { $0.y - $0.radius }.min())
                let maxY = try #require(dots.map { $0.y + $0.radius }.max())
                #expect(minX >= 10 - 1e-9 && maxX <= 10 + w + 1e-9 && minY >= 20 - 1e-9 && maxY <= 20 + h + 1e-9)
                #expect(abs((minX + maxX) / 2 - (10 + w / 2)) < 1e-9 && abs((minY + maxY) / 2 - (20 + h / 2)) < 1e-9)
                #expect(abs(maxX - minX - w) < 1e-9 || abs(maxY - minY - h) < 1e-9)
                let first = try #require(mark.row.first), second = mark.row[1]
                #expect(abs(second.x - first.x - (SorelloMark.row[1].x - SorelloMark.row[0].x) * mark.scale) < 1e-9)
                #expect(abs(first.radius - SorelloMark.row[0].radius * weight * mark.scale) < 1e-9)
            }
        }
        let empty = SorelloMark.fitted(x: 0, y: 0, width: -5, height: .nan)
        #expect(empty.scale == 0)
    }
}

/// ARCHITECTURE.md, section 8: text meets 4.5:1 on its background and accents 3:1. The pill's colours are held to it.
@Suite struct PillPaletteTests {
    @Test func thePillHasAHeavierOutlineThanAnOrdinaryButton() {
        #expect(DictationPill.edgeWidth(highContrast: false) == 1)
        #expect(DictationPill.edgeWidth(highContrast: true) == 1.5)
        #expect(Palette.edgeWidth(highContrast: false) == 0.5)
        #expect(Palette.edgeWidth(highContrast: true) == 1)
    }

    @Test func thePillsInkAndAccentsAreLegible() {
        let fill = Palette.pill
        #expect(RGB.contrast(Palette.ink, fill) >= 4.5)
        #expect(RGB.contrast(Palette.ink.blended(alpha: Palette.secondaryInkAlpha, over: fill), fill) >= 4.5)
        for accent in [Palette.aurora, Palette.glacier, Palette.ember, Palette.shimmer] {
            #expect(RGB.contrast(accent, fill) >= 3)
        }
        let box = PillDots.waveBox(in: CGRect(x: 0, y: 0, width: PillGeometry.waveWidth, height: 36))
        let rest = PillDots.wave(in: box, trace: .init(), now: 0, level: 0, still: false).dots
        #expect(!rest.isEmpty)
        for dot in rest {
            let color = dot.ribbonColor
            let ink = RGB(color.red, color.green, color.blue)
            #expect(RGB.contrast(ink.blended(alpha: dot.brightness, over: fill), fill) >= 3)
        }
        // The outline sets the pill off from a dark screen.
        #expect(RGB.contrast(Palette.edge, Palette.screen) >= 3)
    }
}
