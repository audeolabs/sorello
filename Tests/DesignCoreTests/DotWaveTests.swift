import CoreGraphics
import DesignCore
import Foundation
import Testing

/// ARCHITECTURE.md, section 8, "Listening" and "Waiting": the wave the pill holds while it listens, and the wait's
/// shimmer. Ported with the iPhone app's tests and numbers.
@Suite struct DotWaveTests {
    static let width = 90.0, height = 24.0

    /// A voice held at `level` for the whole row.
    static func held(_ level: Double, width: Double = width, height: Double = height) -> [DotWave.Dot] {
        PillDots.wave(in: CGRect(x: 0, y: 0, width: width, height: height), trace: .init(), now: 0,
                      level: level, still: true).dots
    }

    /// A trace of the voice as the pill records it, one level a frame at 60 frames a second: `level(t)` for t seconds
    /// from 0 to `until`, read through the follower.
    static func trace(until: Double, _ level: (Double) -> Double) -> DotWave.Trace {
        var trace = DotWave.Trace(), follower = DotWave.LevelFollower()
        for frame in 0 ... Int((until * 60).rounded()) {
            let t = Double(frame) / 60
            follower.follow(level(t), over: 1.0 / 60)
            trace.record(follower.value, at: t)
        }
        return trace
    }

    /// Dimensions shared with the keyboard for the resting dots, shimmer and recording indicator.
    @Test func keepsTheIslandsNumbers() {
        #expect(DotWave.pitch == 6.2)
        #expect(DotWave.restRadius == 1.4)
        #expect(DotWave.fullRadius == 2.85)
        #expect(DotWave.markRadius == 2.55)
        #expect(DotWave.markGrowth == 0.35)
        #expect(DotWave.span == 0.75)
        #expect(DotWave.shimmerPeriod == 1.1)
        #expect(DotWave.frameInterval == 1.0 / 60)
        #expect(DotWave.pitch > 2 * DotWave.fullRadius + 0.3)
        #expect(DotWave.fullRadius >= DotWave.restRadius * 2)
    }

    @Test func silenceReturnsToTheRestingStrand() {
        let rest = Self.held(0)
        #expect(!rest.isEmpty)
        #expect(Self.held(-2) == rest)
        #expect(Self.held(.nan) == rest)
        let after = Self.trace(until: 3) { $0 < 1 ? 1 : 0 }
        let box = CGRect(x: 0, y: 0, width: Self.width, height: Self.height)
        for trace in [after, DotWave.Trace()] {
            #expect(PillDots.wave(in: box, trace: trace, now: 3, level: 0, still: false).dots == rest)
        }
    }

    @Test func theRibbonRespondsToLoudness() {
        let levels = [0, 0.25, 0.5, 0.75, 1.0].map(DotWave.voice)
        #expect(levels == levels.sorted())
        #expect(levels[4] >= 2 * levels[2] && levels[2] > 0)
        #expect(Self.held(3) == Self.held(1))
        func height(_ level: Double) -> Double {
            Self.held(level).map { abs($0.y - Self.height / 2) }.max() ?? 0
        }
        #expect(height(1) > height(0.5))
        #expect(height(0.5) > height(0))
    }

    /// Syllables read as distinct pulses: the level rises most of a jump within 50 ms and falls under a fifth within
    /// 0.2 s, never overshooting; two syllables 0.25 s apart show as two pulses with a dip between.
    @Test func syllablesAreDistinctPulses() {
        var follower = DotWave.LevelFollower()
        #expect(follower.value == 0)
        for _ in 0 ..< 3 { follower.follow(1, over: 1.0 / 60) }
        #expect(follower.value >= 0.8 && follower.value <= 1)
        for _ in 0 ..< 60 { follower.follow(1, over: 1.0 / 60) }
        for _ in 0 ..< 12 { follower.follow(0, over: 1.0 / 60) }
        #expect(follower.value <= 0.2 && follower.value >= 0)
        follower.follow(5, over: 10)
        #expect(follower.value <= 1)
        let held = follower.value
        follower.follow(0, over: 0)
        follower.follow(0, over: -1)
        #expect(follower.value == held)
        follower.follow(.nan, over: 10)
        #expect(follower.value >= 0 && follower.value < 0.01)
        follower.follow(0.5, over: .nan)
        #expect(follower.value.isFinite)
        let twoSyllables = Self.trace(until: 1) { t in
            let sample = (t * 10).rounded(.down) / 10
            return (sample >= 0.2 && sample < 0.3) || (sample >= 0.5 && sample < 0.6) ? 1 : 0.05
        }
        let lifts = (0 ... 40).map { DotWave.voice(twoSyllables.level(age: Double($0) / 60, now: 0.75)) }
        let dips = lifts.indices.filter { i in
            i > 0 && i < lifts.count - 1 && lifts[i] < lifts[i - 1] && lifts[i] <= lifts[i + 1]
        }
        #expect(lifts.contains { $0 > 0.35 })
        #expect(dips.contains { lifts[$0] < 0.6 * (lifts.max() ?? 0) })
    }

    /// The smoothed level changes continuously even with only ten microphone samples per second.
    @Test func tenLevelsASecondLookContinuous() {
        let trace = Self.trace(until: 2) { t in
            (t * 10).rounded(.down).truncatingRemainder(dividingBy: 3) == 0 ? 1 : 0.2
        }
        let levels = (0 ... 45).map { trace.level(age: Double($0) / 60 + DotWave.readDelay, now: 2) }
        for (a, b) in zip(levels, levels.dropFirst()) { #expect(abs(a - b) <= 0.1) }
    }

    /// The row comes to rest in the aurora dot at the right: on the middle line past the row, inside the box,
    /// swelling a little with the voice.
    @Test func theRowSettlesIntoTheAuroraDot() throws {
        for level in [0, 0.6, 1.0] {
            let mark = DotWave.markDot(level: level, width: Self.width, height: Self.height)
            #expect(abs(mark.y - Self.height / 2) < 1e-9)
            #expect(mark.x + mark.radius <= Self.width + 1e-9 && mark.x - mark.radius >= 0)
            let last = try #require(Self.held(level).max { $0.x < $1.x })
            #expect(mark.x - mark.radius > last.x + last.radius + 1)
        }
        #expect(DotWave.markDot(level: 1, width: Self.width, height: Self.height).radius
            > DotWave.markDot(level: 0, width: Self.width, height: Self.height).radius)
    }

    /// Every dot and the aurora dot lie wholly inside the box, for any level; a box with no room draws nothing, and
    /// odd clocks and levels never break the trace.
    @Test func theWaveStaysInsideItsBox() {
        let loud = Self.trace(until: 1) { _ in 1 }
        for (w, h) in [(180.0, 24.0), (90, 20), (56, 24), (40, 12)] {
            for level in [0, 0.4, 1, 7, -1, .nan, .infinity] {
                let moving = PillDots.wave(in: CGRect(x: 0, y: 0, width: w, height: h), trace: loud,
                                           now: 1, level: level, still: false)
                let dots = Self.held(level, width: w, height: h) + moving.dots
                    + [DotWave.markDot(level: level, width: w, height: h)]
                for dot in dots {
                    #expect(dot.x - dot.radius >= -1e-9 && dot.x + dot.radius <= w + 1e-9
                        && dot.y - dot.radius >= -1e-9 && dot.y + dot.radius <= h + 1e-9)
                    #expect(dot.radius > 0 && dot.brightness >= 0 && dot.brightness <= 1)
                }
            }
        }
        #expect(Self.held(1, width: 4, height: 24).isEmpty)
        #expect(Self.held(1, width: 100, height: 2).isEmpty)
        var odd = DotWave.Trace()
        for (level, time) in [(0.5, 0.0), (.nan, 0.1), (2, 0.05), (0.5, .nan), (1, 0.2)] { odd.record(level, at: time) }
        for now in [0.2, -1, .nan, 1e9] {
            let lift = odd.level(age: 0.1, now: now)
            #expect(lift.isFinite && lift >= 0 && lift <= 1)
        }
    }

    /// The wait's shimmer is the wave's row with a brighter, larger spot that moves left to right as the sweep runs,
    /// entering before the row and leaving after it once every 1.1 s; before it enters the row rests evenly.
    @Test func shimmerSweepsAlongTheRow() throws {
        let w = 120.0, h = 24.0
        var previous = -Double.infinity
        for sweep in [0.3, 0.5, 0.7] {
            let dots = DotWave.shimmer(sweep: sweep, width: w, height: h)
            #expect(dots.count >= 10)
            #expect(dots.allSatisfy { abs($0.y - h / 2) < 1e-9 })
            let brightest = try #require(dots.max { $0.brightness < $1.brightness })
            #expect(brightest.x > previous)
            #expect(brightest.radius == dots.map(\.radius).max())
            previous = brightest.x
            #expect(dots.allSatisfy { $0.x - $0.radius >= -1e-9 && $0.x + $0.radius <= w + 1e-9 })
        }
        #expect(Set(DotWave.shimmer(sweep: -1, width: w, height: h).map(\.brightness)).count == 1)
        #expect(DotWave.shimmer(sweep: 0.5, width: 2, height: h).isEmpty)
        #expect(DotWave.sweep(at: 0) < 0)
        #expect(DotWave.sweep(at: DotWave.shimmerPeriod * 0.999) > 1)
        #expect(abs(DotWave.sweep(at: 3.3 + 0.4) - DotWave.sweep(at: 0.4)) < 1e-9)
        #expect(DotWave.sweep(at: .nan) == -1)
    }

    /// The recorder is the pill's frame loop: the same moment drawn twice changes nothing, a long stall is caught up
    /// as a tenth of a second, and a new capture starts the row from rest.
    @Test func theRecorderStartsEachCaptureFromRest() {
        var recorder = DotWave.Recorder()
        for frame in 0 ... 60 { recorder.record(1, capture: 1, at: Double(frame) / 60) }
        #expect(recorder.level > 0.99)
        let before = recorder
        recorder.record(0, capture: 1, at: 1)
        #expect(recorder == before)
        recorder.record(0, capture: 1, at: 50)
        #expect(recorder.level > 0.2, "a stall dropped the level at once")
        recorder.record(0, capture: 2, at: 51)
        #expect(recorder.level == 0)
        #expect(recorder.trace.level(age: 0.5, now: 51) == 0)
        recorder.record(1, capture: 2, at: .nan)
        #expect(recorder.level == 0)
    }
}
