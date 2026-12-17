import CoreGraphics
import Foundation

/// ARCHITECTURE.md, "Top row" and "Keyboard look": the dictation island's layout in the bar (Start, the recording, the
/// wait for the transcript, Cancel) and the dot wave it holds while recording.
enum DictationIslandTests {
    static var tests: [TestCase] {
        [
            ("waveIsOneRowOfDots", testWaveIsOneRowOfDots),
            ("waveIsATinyBitBigger", testWaveIsATinyBitBigger),
            ("silenceIsAFlatRowOfDots", testSilenceIsAFlatRowOfDots),
            ("roomNoiseStaysFlatAndSpeechOpensTheRibbon", testRoomNoiseStaysFlatAndSpeechOpensTheRibbon),
            ("pausesClearThePreviousWord", testPausesClearThePreviousWord),
            ("louderSwellsTheRow", testLouderSwellsTheRow),
            ("theRowIsTheVoiceMovingLeft", testTheRowIsTheVoiceMovingLeft),
            ("syllablesAreDistinctPulses", testSyllablesAreDistinctPulses),
            ("tenLevelsASecondLookContinuous", testTenLevelsASecondLookContinuous),
            ("strandsSettleIntoTheMarksDot", testStrandsSettleIntoTheMarksDot),
            ("waveStaysInsideThePill", testWaveStaysInsideThePill),
            ("shimmerSweepsAlongTheRow", testShimmerSweepsAlongTheRow),
            ("islandIsAnchoredAtTheRight", testIslandIsAnchoredAtTheRight),
            ("recordingIslandIsUnderHalfTheBar", testRecordingIslandIsUnderHalfTheBar),
            ("cancelKeepsItsGapToTheIslandInEveryForm", testCancelKeepsItsGapToTheIslandInEveryForm),
            ("cancelHasA44PointTargetApartFromStop", testCancelHasA44PointTargetApartFromStop),
            ("aTapJustAfterStopNeitherCancelsNorTypes", testATapJustAfterStopNeitherCancelsNorTypes),
            ("theWaitsPillIsStartsWidth", testTheWaitsPillIsStartsWidth),
            ("recordingKeepsTheMiddleForItsWords", testRecordingKeepsTheMiddleForItsWords),
            ("barPartsNeverOverlap", testBarPartsNeverOverlap),
            ("leftHandedMirrorsTheDictationControls", testLeftHandedMirrorsTheDictationControls),
            ("leftHandedKeepsEveryContractMirrored", testLeftHandedKeepsEveryContractMirrored),
            ("leftHandedStopReachesTheKeysUnderItsIsland", testLeftHandedStopReachesTheKeysUnderItsIsland),
            ("theMiddleStartsBesideTheMenuInEitherHand", testTheMiddleStartsBesideTheMenuInEitherHand),
        ]
    }

    // MARK: Dot wave

    private static let width = 90.0, height = 24.0

    /// A voice held at `level` for the whole row.
    private static func held(_ level: Double, width: Double = width, height: Double = height) -> [DotWave.Dot] {
        SpeakingRibbon.dots(.phone, in: CGRect(x: 0, y: 0, width: width, height: height), trace: .init(),
                            now: 0, heldLevel: level)
    }

    /// A trace of the voice as the view records it, one level a frame at 60 frames a second: `level(t)` for t seconds
    /// from 0 to `until`, read through the view's follower. The view reads it at its newest moment, `until`; it keeps no
    /// more of the past than the row shows.
    private static func trace(until: Double, _ level: (Double) -> Double) -> DotWave.Trace {
        var trace = DotWave.Trace(), follower = DotWave.LevelFollower()
        for frame in 0 ... Int((until * 60).rounded()) {
            let t = Double(frame) / 60
            follower.follow(level(t), over: 1.0 / 60)
            trace.record(follower.value, at: t)
        }
        return trace
    }

    private static func testWaveIsOneRowOfDots() {
        let dots = held(0)
        TestSupport.expect(dots.count >= 10, "too few dots")
        TestSupport.expect(dots.allSatisfy { $0.y == height / 2 && $0.brightness >= 0.6 }, "faint or uneven row")
        let spacing = dots[1].x - dots[0].x
        for (a, b) in zip(dots, dots.dropFirst()) {
            TestSupport.expect(abs(b.x - a.x - spacing) < 1e-9, "uneven spacing")
            TestSupport.expect(b.x - a.x > a.radius + b.radius + 1, "dots touch")
        }
    }

    /// The dots, the swell's height and the mark's dot are each about 15 to 20 percent larger than 1.2, 2.45 and 2.2
    /// points (a resting dot's, a full dot's and the mark's radius), the dots still a dot's gap apart.
    private static func testWaveIsATinyBitBigger() {
        for (now, before) in [(DotWave.restRadius, 1.2), (DotWave.fullRadius, 2.45), (DotWave.markRadius, 2.2)] {
            TestSupport.expect(now >= before * 1.12 && now <= before * 1.25, "\(now) is not a tiny bit bigger than \(before)")
        }
        TestSupport.expect(DotWave.pitch > 2 * DotWave.fullRadius + 0.3, "full dots touch at pitch \(DotWave.pitch)")
        TestSupport.expect(DotWave.pitch <= 5.4 * 1.2, "the row spreads out: pitch \(DotWave.pitch)")
        // The swell's height: a full dot is more than twice a resting one.
        TestSupport.expect(DotWave.fullRadius >= DotWave.restRadius * 2, "the swell is slight")
    }

    private static func testSilenceIsAFlatRowOfDots() {
        let rest = held(0)
        TestSupport.expect(!rest.isEmpty && rest.allSatisfy { $0.radius == DotWave.restRadius }, "missing resting dots")
        TestSupport.expectEqual(held(-2), rest)
        TestSupport.expectEqual(held(.nan), rest)
        let after = trace(until: 3) { $0 < 1 ? 1 : 0 }
        let box = CGRect(x: 0, y: 0, width: width, height: height)
        for history in [after, DotWave.Trace()] {
            TestSupport.expectEqual(SpeakingRibbon.dots(.phone, in: box, trace: history, now: 3), rest)
        }
    }

    private static func testRoomNoiseStaysFlatAndSpeechOpensTheRibbon() {
        var meter = LevelMeter.keyboardCapture(sampleRate: 48_000)
        for _ in 0 ..< 36 { meter.update(rms: pow(10, -54.0 / 20), count: 4096) }
        let room = Double(meter.level)
        TestSupport.expect(abs(room - 0.4) < 0.01, "background fixture must exercise the keyboard meter")
        let box = CGRect(x: 0, y: 0, width: 90, height: 28)
        func ribbon(_ level: Double) -> [DotWave.Dot] {
            SpeakingRibbon.dots(.phone, in: box, trace: trace(until: 2) { _ in level }, now: 2)
        }
        func height(_ dots: [DotWave.Dot]) -> Double {
            dots.map { $0.y + $0.radius }.max()! - dots.map { $0.y - $0.radius }.min()!
        }
        let rest = SpeakingRibbon.rest(in: box)
        TestSupport.expectEqual(ribbon(room), rest)
        TestSupport.expectEqual(held(0.42), held(0))
        TestSupport.expectEqual(ribbon(0.42), rest)
        let middle = height(ribbon(0.50))
        TestSupport.expect(middle > height(rest) && middle < height(ribbon(0.56)), "the rise should be gradual")
        for level in [0.56, 0.65, 0.85, 1] {
            let history = trace(until: 2) { _ in level }
            let full = SpeakingRibbon.dots(.mac, in: box, trace: history, now: 2)
            TestSupport.expectEqual(SpeakingRibbon.dots(.phone, in: box, trace: history, now: 2), full)
        }
    }

    private static func testPausesClearThePreviousWord() {
        let box = CGRect(x: 0, y: 0, width: 90, height: 28)
        let rest = SpeakingRibbon.rest(in: box)
        func frame(_ t: Double) -> [DotWave.Dot] {
            let history = trace(until: t) { $0 < 1 || $0 >= 1.65 ? 1 : 0 }
            return SpeakingRibbon.dots(.phone, in: box, trace: history, now: t)
        }
        TestSupport.expect(frame(1.2) != rest, "a brief gap cut off a word")
        TestSupport.expectEqual(frame(1.64), rest)
        // Both words still fit in the 0.75 s window. Only the new word should be visible.
        let next = frame(1.74)
        TestSupport.expect(next != rest, "the next word was missed")
        TestSupport.expect(next.filter { $0.x < box.midX }.allSatisfy { $0.y == box.midY },
                           "the previous word reappeared after a pause")
    }

    private static func testLouderSwellsTheRow() {
        let levels = [0, 0.25, 0.5, 0.75, 1.0].map(DotWave.voice)
        TestSupport.expectEqual(levels, levels.sorted())
        TestSupport.expect(levels[4] >= 2 * levels[2] && levels[2] > 0, "loud and quiet sound alike")
        TestSupport.expectEqual(held(3), held(1))
        func extent(_ level: Double) -> Double {
            held(level).map { abs($0.y - height / 2) }.max() ?? 0
        }
        TestSupport.expect(extent(1) > extent(0.5) && extent(0.5) > extent(0), "the ribbon ignores loudness")
        // The Live Activity's still strip has the wave's lift: a few pulses, resting at the left end.
        let strip = (0 ... 24).map { DotWave.stillLift(at: Double($0) / 24) }
        TestSupport.expect(strip.first! < 0.05, "the strip's left end swells")
        let peaks = zip(zip(strip, strip.dropFirst()), strip.dropFirst(2)).filter { $0.0.1 > $0.0.0 && $0.0.1 >= $0.1 && $0.0.1 > 0.2 }
        TestSupport.expect(peaks.count >= 2, "the still strip is one smooth hump, not a voice: \(strip)")
    }

    /// Track the centre of the moving part of a single pulse as it crosses the resting row.
    private static func testTheRowIsTheVoiceMovingLeft() {
        TestSupport.expectEqual(DotWave.span, 0.75)
        TestSupport.expectEqual(DotWave.shimmerPeriod, 1.1)
        let box = CGRect(x: 0, y: 0, width: width, height: height)
        func pulse(_ now: Double, mirrored: Bool = false) -> [DotWave.Dot] {
            let input = trace(until: now) { (0.3 ... 0.4).contains($0) ? 1 : 0 }
            return SpeakingRibbon.dots(.phone, in: box, trace: input, now: now, mirrored: mirrored)
        }
        for mirrored in [false, true] {
            func center(_ now: Double) -> Double {
                let xs = pulse(now, mirrored: mirrored).filter { abs($0.y - box.midY) > 0.25 }.map(\.x)
                TestSupport.expect(!xs.isEmpty, "missing pulse")
                return (xs.min()! + xs.max()!) / 2
            }
            let distance = (center(0.65) - center(0.95)) * (mirrored ? -1 : 1)
            let rest = SpeakingRibbon.rest(in: box, mirrored: mirrored)
            let expected = abs(rest.last!.x - rest.first!.x) * 0.3 / DotWave.span
            TestSupport.expect(abs(distance - expected) < expected * 0.35, "wrong direction or speed")
            TestSupport.expectEqual(pulse(1.8, mirrored: mirrored), rest)
        }
        TestSupport.expectEqual(pulse(0.5), pulse(0.5))
    }

    /// Syllables read as distinct pulses. The level follows the input quickly up (most of a jump within 50 ms) and
    /// quickly down (under a fifth within 0.2 s), never overshooting; two syllables 0.25 s apart show as two pulses
    /// with a dip between them.
    private static func testSyllablesAreDistinctPulses() {
        var follower = DotWave.LevelFollower()
        TestSupport.expectEqual(follower.value, 0)
        for _ in 0 ..< 3 { follower.follow(1, over: 1.0 / 60) }
        TestSupport.expect(follower.value >= 0.8 && follower.value <= 1, "rise \(follower.value)")
        for _ in 0 ..< 60 { follower.follow(1, over: 1.0 / 60) }
        for _ in 0 ..< 12 { follower.follow(0, over: 1.0 / 60) }
        TestSupport.expect(follower.value <= 0.2 && follower.value >= 0, "fall \(follower.value)")
        TestSupport.expect(DotWave.LevelFollower.fall <= 0.15, "the fall is slow: \(DotWave.LevelFollower.fall)")
        // Out-of-range and missing levels, and odd clocks.
        follower.follow(5, over: 10)
        TestSupport.expect(follower.value <= 1, "overshoot \(follower.value)")
        let held = follower.value
        follower.follow(0, over: 0)
        follower.follow(0, over: -1)
        TestSupport.expectEqual(follower.value, held)
        follower.follow(.nan, over: 10)
        TestSupport.expect(follower.value >= 0 && follower.value < 0.01, "not a number is not silence: \(follower.value)")
        follower.follow(0.5, over: .nan)
        TestSupport.expect(follower.value.isFinite, "a bad clock broke the level")
        // Two syllables, as the host reports them: a level every 0.1 s.
        let twoSyllables = trace(until: 1) { t in
            let sample = (t * 10).rounded(.down) / 10
            return (sample >= 0.2 && sample < 0.3) || (sample >= 0.5 && sample < 0.6) ? 1 : 0.05
        }
        let lifts = (0 ... 40).map { DotWave.voice(twoSyllables.level(age: Double($0) / 60, now: 0.75)) }
        let first = lifts.firstIndex { $0 > 0.35 }, dips = lifts.indices.filter { index in
            index > 0 && index < lifts.count - 1 && lifts[index] < lifts[index - 1] && lifts[index] <= lifts[index + 1]
        }
        TestSupport.expect(first != nil, "no pulse: \(lifts)")
        TestSupport.expect(dips.contains { lifts[$0] < 0.6 * (lifts.max() ?? 0) }, "two syllables blur into one: \(lifts)")
    }

    private static func testTenLevelsASecondLookContinuous() {
        let input = trace(until: 2) { t in
            (t * 10).rounded(.down).truncatingRemainder(dividingBy: 3) == 0 ? 1 : 0.2
        }
        let levels = (0 ... 45).map { input.level(age: Double($0) / 60 + DotWave.readDelay, now: 2) }
        for (a, b) in zip(levels, levels.dropFirst()) {
            TestSupport.expect(abs(a - b) <= 0.1, "a level jumps between frames")
        }
    }

    /// The row comes to rest in the mark's dot at the right: on the middle line past the row, inside the pill, swelling a
    /// little with the voice.
    private static func testStrandsSettleIntoTheMarksDot() {
        for level in [0, 0.6, 1.0] {
            let mark = DotWave.markDot(level: level, width: width, height: height)
            TestSupport.expect(abs(mark.y - height / 2) < 1e-9, "the mark's dot is off the middle line")
            TestSupport.expect(mark.x + mark.radius <= width + 1e-9 && mark.x - mark.radius >= 0, "the mark's dot is outside")
            let last = held(level).max { $0.x < $1.x }!
            TestSupport.expect(mark.x - mark.radius > last.x + last.radius + 1, "the mark's dot overlaps the row")
        }
        TestSupport.expect(DotWave.markDot(level: 1, width: width, height: height).radius
            > DotWave.markDot(level: 0, width: width, height: height).radius, "the mark's dot ignores the voice")
    }

    /// Every dot and the mark's dot lie wholly inside the box, for any level, in boxes from the landscape bar's to the SE's;
    /// a box with no room draws nothing.
    private static func testWaveStaysInsideThePill() {
        let loud = trace(until: 1) { _ in 1 }
        for (w, h) in [(180.0, 24.0), (90, 20), (56, 24), (40, 12)] {
            for level in [0, 0.4, 1, 7, -1, .nan, .infinity] {
                let dots = held(level, width: w, height: h) + SpeakingRibbon.dots(.phone, in: CGRect(x: 0, y: 0, width: w, height: h), trace: loud, now: 1)
                    + [DotWave.markDot(level: level, width: w, height: h)]
                for dot in dots {
                    TestSupport.expect(dot.x - dot.radius >= -1e-9 && dot.x + dot.radius <= w + 1e-9
                        && dot.y - dot.radius >= -1e-9 && dot.y + dot.radius <= h + 1e-9, "outside \(w)x\(h): \(dot)")
                    TestSupport.expect(dot.radius > 0 && dot.brightness >= 0 && dot.brightness <= 1, "bad dot \(dot)")
                }
            }
        }
        TestSupport.expect(held(1, width: 4, height: 24).isEmpty, "dots in no room")
        TestSupport.expect(held(1, width: 100, height: 2).isEmpty, "dots in no room")
        // Odd clocks and levels never break the trace.
        var odd = DotWave.Trace()
        for (level, time) in [(0.5, 0.0), (.nan, 0.1), (2, 0.05), (0.5, .nan), (1, 0.2)] { odd.record(level, at: time) }
        for now in [0.2, -1, .nan, 1e9] {
            let lift = odd.level(age: 0.1, now: now)
            TestSupport.expect(lift.isFinite && lift >= 0 && lift <= 1, "a bad trace lifts \(lift) at \(now)")
        }
    }

    /// The wait's shimmer matches the wave: one row of dots on the middle line with a brighter, larger spot that moves
    /// left to right as the sweep runs; inside the pill, and nothing in no room. In the wait's pill, Start's width, it
    /// has 10 to 12 dots on a phone and at least 10 in landscape.
    private static func testShimmerSweepsAlongTheRow() {
        let pill = layout(402, KeyboardMetrics.barControlHeight, .processing).island.width
        let w = pill - 2 * DotWave.shimmerInset, h = 24.0
        var previous = -Double.infinity
        for sweep in [0.3, 0.5, 0.7] {
            let dots = DotWave.shimmer(sweep: sweep, width: w, height: h)
            TestSupport.expect((10 ... 12).contains(dots.count), "\(dots.count) shimmer dots")
            TestSupport.expect(dots.allSatisfy { abs($0.y - h / 2) < 1e-9 }, "the shimmer leaves the row")
            let brightest = dots.max { $0.brightness < $1.brightness }!
            TestSupport.expect(brightest.x > previous, "the spot does not move right")
            TestSupport.expectEqual(brightest.radius, dots.map(\.radius).max()!)
            previous = brightest.x
            for dot in dots {
                TestSupport.expect(dot.x - dot.radius >= -1e-9 && dot.x + dot.radius <= w + 1e-9
                    && dot.y - dot.radius >= -1e-9 && dot.y + dot.radius <= h + 1e-9, "outside: \(dot)")
            }
        }
        let landscape = layout(874, KeyboardMetrics.compactBarControlHeight, .processing).island.width - 2 * DotWave.shimmerInset
        TestSupport.expect(DotWave.shimmer(sweep: 0.5, width: landscape, height: 20).count >= 10, "landscape's shimmer is short")
        // Before the spot enters, the row rests evenly.
        let resting = DotWave.shimmer(sweep: -1, width: w, height: h)
        TestSupport.expectEqual(Set(resting.map(\.brightness)).count, 1)
        TestSupport.expect(DotWave.shimmer(sweep: 0.5, width: 2, height: h).isEmpty, "shimmer in no room")
    }

    // MARK: Island layout

    /// Portrait phones (the SE and mini, the 6.1-inch, the Pro, the Plus and Pro Max) and landscape bars.
    private static let barWidths = [375.0, 393, 402, 430, 440, 667, 874, 956]
    private static let controlHeights = [38.0, 32]
    private static let forms: [IslandForm] = [.compact, .expanded, .processing]

    private static func layout(_ bar: Double, _ height: Double, _ form: IslandForm, leftHanded: Bool = false) -> IslandLayout {
        IslandLayout(barWidth: bar, controlHeight: height, startWidth: IslandLayout.startWidth(labelWidth: 36, controlHeight: height),
                     form: form, leftHanded: leftHanded)
    }

    /// The island's right end never moves: Start, Stop and the wait all end at the bar's trailing padding, where the
    /// thumb that tapped Start already is. The menu button keeps the left.
    private static func testIslandIsAnchoredAtTheRight() {
        for bar in barWidths {
            for height in controlHeights {
                for form in forms {
                    let frames = layout(bar, height, form)
                    TestSupport.expectEqual(frames.island.maxX, bar - IslandLayout.padding)
                    TestSupport.expectEqual(frames.menu.x, IslandLayout.padding)
                    TestSupport.expectEqual(frames.menu.width, height)
                }
                TestSupport.expectEqual(layout(bar, height, .compact).island.width,
                                        IslandLayout.startWidth(labelWidth: 36, controlHeight: height))
            }
        }
        // Start is never narrower than 2.4 times its height, and grows with its label.
        TestSupport.expectEqual(IslandLayout.startWidth(labelWidth: 0, controlHeight: 38), 38 * 2.4)
        TestSupport.expect(IslandLayout.startWidth(labelWidth: 80, controlHeight: 38) > 38 * 2.4, "Start does not fit its label")
    }

    /// The recording island stays under half the keyboard's width on every phone and in both orientations, anchored
    /// where Start is, and still has room for the wave, the time and the stop glyph.
    private static func testRecordingIslandIsUnderHalfTheBar() {
        for bar in barWidths {
            for height in controlHeights {
                let recording = layout(bar, height, .expanded)
                TestSupport.expect(recording.island.width < bar / 2, "the island is half the bar or more at \(bar): \(recording.island)")
                TestSupport.expectEqual(recording.island.width, IslandLayout.expandedWidth(barWidth: bar, controlHeight: height))
                TestSupport.expect(recording.island.width >= 140, "no room for the wave, the time and Stop at \(bar): \(recording.island)")
                // It still grows out of Start.
                TestSupport.expect(recording.island.width > layout(bar, height, .compact).island.width * 1.4,
                                   "the island barely grows at \(bar)")
                // Starting and recording are one form: the island never resizes when the recording begins.
                TestSupport.expectEqual(recording.island.width, layout(bar, height, .expanded).island.width)
            }
        }
    }

    /// Cancel within a right thumb's reach, beside the island, a clear gap from it (Cancel discards the dictation, so a
    /// near miss for Stop must not hit it); its centre in the bar's right half. Start has no Cancel. Starting and
    /// recording are one form, so Cancel never moves while a thumb may be aiming at it. At Stop it slides in with the
    /// contracting island to the same 12-point gap beside the wait's pill, and stays there through the wait.
    private static func testCancelKeepsItsGapToTheIslandInEveryForm() {
        for bar in barWidths {
            for height in controlHeights {
                TestSupport.expectEqual(layout(bar, height, .compact).cancel, nil)
                for form in [IslandForm.expanded, .processing] {
                    let frames = layout(bar, height, form)
                    guard let cancel = frames.cancel else {
                        TestSupport.expect(false, "no Cancel in \(form) at \(bar)")
                        continue
                    }
                    TestSupport.expectEqual(cancel.width, IslandLayout.cancelWidth(controlHeight: height))
                    TestSupport.expect(cancel.x + cancel.width / 2 > bar / 2, "Cancel is not in the right half at \(bar): \(cancel)")
                    TestSupport.expectEqual(frames.island.x - cancel.maxX, IslandLayout.cancelGap)
                }
                TestSupport.expect(IslandLayout.cancelGap >= 12, "Cancel crowds Stop")
                // It slides towards the bar's end, never back over the middle.
                TestSupport.expect(layout(bar, height, .processing).cancel!.x > layout(bar, height, .expanded).cancel!.x,
                                   "Cancel does not follow the contracting island at \(bar)")
            }
        }
    }

    /// Cancel's tap area is 44 points wide around its circle (a tap 2 points beside its 32-point circle must not type
    /// "w"), as tall as fits in the bar above the strip below the controls, so it never reaches down into the keys or
    /// the strip that goes to them. Between it and Stop's tap area the keys keep a clear strip, and Stop's reach into the
    /// top row covers only the keys under the island.
    private static func testCancelHasA44PointTargetApartFromStop() {
        TestSupport.expectEqual(KeyboardMetrics.cancelHitSize, 44)
        for bar in barWidths {
            for compact in [false, true] {
                let barHeight = compact ? KeyboardMetrics.compactBarHeight : KeyboardMetrics.barHeight
                let height = compact ? KeyboardMetrics.compactBarControlHeight : KeyboardMetrics.barControlHeight
                let top = (barHeight - height) / 2
                let frames = layout(bar, height, .expanded)
                guard let cancel = frames.cancel else { continue }
                let circle = KeyRect(x: cancel.x, y: top + (height - cancel.width) / 2, width: cancel.width, height: cancel.width)
                let area = KeyboardMetrics.cancelTapArea(circle: circle, barHeight: barHeight, compact: compact)
                TestSupport.expectEqual(area.width, 44)
                TestSupport.expectEqual(area.midX, circle.midX)
                TestSupport.expect(area.x <= circle.x && area.maxX >= circle.maxX && area.y <= circle.y && area.maxY >= circle.maxY,
                                   "Cancel's area does not cover its circle: \(area)")
                // Above the strip below the controls, which the keys take: never into the keys.
                TestSupport.expectEqual(area.maxY, barHeight - KeyboardMetrics.reachAboveKeys(compact: compact))
                TestSupport.expect(area.y >= 0, "Cancel's area leaves the bar: \(area)")
                TestSupport.expectEqual(area.height, compact ? area.maxY : 44)
                let island = KeyRect(x: frames.island.x, y: top, width: frames.island.width, height: height)
                let stop = KeyboardMetrics.startTapArea(capsule: island, barHeight: barHeight, compact: compact, capturing: true)
                TestSupport.expect(stop.x - area.maxX >= 8, "Cancel and Stop are \(stop.x - area.maxX) pt apart at \(bar)")
                TestSupport.expect(stop.width < bar / 2, "Stop reaches across half the top row at \(bar)")
                // The middle holds only words while recording; the menu button keeps its own target.
                TestSupport.expect(area.x >= frames.menu.maxX + IslandLayout.spacing, "Cancel's area reaches the menu at \(bar)")
                // Settled beside the wait's pill, Cancel keeps its 44-point target, clear of the pill.
                let waiting = layout(bar, height, .processing)
                let settled = KeyboardMetrics.cancelTapArea(
                    circle: KeyRect(x: waiting.cancel!.x, y: circle.y, width: circle.width, height: circle.height),
                    barHeight: barHeight, compact: compact)
                TestSupport.expectEqual(settled.width, 44)
                TestSupport.expect(settled.maxX < waiting.island.x, "Cancel's area reaches the wait's pill at \(bar)")
            }
        }
    }

    /// The wait contracts the island to a pill that holds only its shimmer, much shorter than the recording, so it reads
    /// as the recording winding down. It is exactly Start's width, so the landing changes only what it holds, never its
    /// width. Its right end is Start's. The middle, between the menu and Cancel as while recording, keeps room for a
    /// notice.
    private static func testTheWaitsPillIsStartsWidth() {
        for bar in barWidths {
            for height in controlHeights {
                let waiting = layout(bar, height, .processing), recording = layout(bar, height, .expanded)
                let start = layout(bar, height, .compact)
                TestSupport.expectEqual(waiting.island, start.island)
                TestSupport.expect(waiting.island.width < recording.island.width * 0.7, "the wait is not short at \(bar)")
                TestSupport.expectEqual(waiting.middle.x, waiting.menu.maxX + IslandLayout.spacing)
                TestSupport.expectEqual(waiting.middle.maxX + IslandLayout.spacing, waiting.cancel!.x)
                TestSupport.expect(waiting.middle.width >= 100, "no room for a notice at \(bar): \(waiting.middle)")
            }
        }
        // Start's width at the bar's text size, whatever its label needs.
        let wide = IslandLayout(barWidth: 402, controlHeight: 38, startWidth: 120, form: .processing)
        TestSupport.expectEqual(wide.island.width, 120)
    }

    /// Cancel slides into what was Stop a moment before, so a quick second tap on Stop, a double tap or one the user
    /// thinks did not register, must never cancel the dictation or type a letter. For
    /// `BarControlRegions.stopGuard` (about 0.4 s) after the recording ends, no point of the island's former area, in the
    /// bar or in its reach into the top row, goes to the keys or to Cancel, in either hand, upright or in landscape; then
    /// Cancel, settled beside the wait's pill, takes taps again. It holds whether the user tapped Stop (the guard starts
    /// with the tap, before the bar moves) or the host ended the recording (the five-minute cap: the guard starts as the
    /// bar learns of it, when the island may already report the wait's frame).
    private static func testATapJustAfterStopNeitherCancelsNorTypes() {
        TestSupport.expect(BarControlRegions.stopGuard >= 0.4 && BarControlRegions.stopGuard <= 0.5,
                           "the guard after Stop lasts \(BarControlRegions.stopGuard) s")
        TestSupport.expect(BarControlRegions().acceptsCancel(now: 0), "Cancel refuses taps before any Stop")
        for bar in [375.0, 402, 874] {
            for compact in [false, true] {
                for (leftHanded, hostEnded) in [(false, false), (true, false), (false, true), (true, true)] {
                    let barHeight = compact ? KeyboardMetrics.compactBarHeight : KeyboardMetrics.barHeight
                    let height = compact ? KeyboardMetrics.compactBarControlHeight : KeyboardMetrics.barControlHeight
                    let top = (barHeight - height) / 2, reach = KeyboardMetrics.stopReachIntoKeys(compact: compact)
                    let recording = layout(bar, height, .expanded, leftHanded: leftHanded)
                    let waiting = layout(bar, height, .processing, leftHanded: leftHanded)
                    func capsule(_ span: IslandLayout.Span) -> KeyRect { KeyRect(x: span.x, y: top, width: span.width, height: height) }
                    func cancelArea(_ span: IslandLayout.Span) -> KeyRect {
                        KeyboardMetrics.cancelTapArea(circle: KeyRect(x: span.x, y: top + (height - span.width) / 2, width: span.width,
                                                                      height: span.width), barHeight: barHeight, compact: compact)
                    }
                    var regions = BarControlRegions()
                    regions.set("start", KeyboardMetrics.startTapArea(capsule: capsule(recording.island), barHeight: barHeight,
                                                                      compact: compact, capturing: true), now: 0)
                    regions.set("cancel", cancelArea(recording.cancel!), now: 0)
                    TestSupport.expect(regions.acceptsCancel(now: 1), "Cancel refuses taps while recording")
                    if !hostEnded { regions.captureEnded(now: 1) }
                    // The bar reports the wait's frames as the island contracts and Cancel slides in.
                    let settled = cancelArea(waiting.cancel!)
                    regions.set("start", KeyboardMetrics.startTapArea(capsule: capsule(waiting.island), barHeight: barHeight,
                                                                      compact: compact, capturing: false), now: 1.0)
                    regions.set("cancel", settled, now: 1.0)
                    if hostEnded { regions.captureEnded(now: 1) }
                    let former = recording.island
                    TestSupport.expect(settled.maxX > former.x && settled.x < former.maxX, "Cancel no longer slides into Stop's place")
                    let label = "\(bar)\(compact ? " landscape" : "")\(leftHanded ? " left" : "")\(hostEnded ? " host" : "")"
                    for now in [1.0, 1.05, 1.2, 1.39] {
                        TestSupport.expect(!regions.acceptsCancel(now: now), "Cancel takes a tap \(now - 1) s after Stop, \(label)")
                        var x = former.x
                        while x <= former.maxX {
                            var y = 0.0
                            while y <= barHeight + reach {
                                if y <= barHeight {
                                    TestSupport.expect(!KeyboardMetrics.barPointGoesToKeys(x: x, y: y, barHeight: barHeight, compact: compact,
                                                                                         controls: regions.rects(now: now)),
                                                       "(\(x), \(y)) types \(now - 1) s after Stop, \(label)")
                                } else {
                                    TestSupport.expect(KeyboardMetrics.keyPointGoesToStart(x: x, y: y - barHeight, barHeight: barHeight,
                                                                                           start: regions.stopGuard(now: now)),
                                                       "key point (\(x), \(y)) types \(now - 1) s after Stop, \(label)")
                                }
                                y += 3
                            }
                            x += 3
                        }
                    }
                    let after = 1 + BarControlRegions.stopGuard + 0.01
                    TestSupport.expect(regions.acceptsCancel(now: after), "Cancel stays inert after the guard, \(label)")
                    TestSupport.expectEqual(regions.stopGuard(now: after), nil)
                }
            }
        }
        // A Stop before the bar reported Stop's frame guards nothing but Cancel. Ending twice (the tap, then the bar
        // learning of it) keeps the first guard's area.
        var unknown = BarControlRegions()
        unknown.captureEnded(now: 0)
        TestSupport.expectEqual(unknown.stopGuard(now: 0.1), nil)
        TestSupport.expect(!unknown.acceptsCancel(now: 0.1), "Cancel takes a tap just after an unseen Stop")
        var twice = BarControlRegions()
        let stop = KeyRect(x: 233, y: 0, width: 161, height: 120), pill = KeyRect(x: 309, y: 0, width: 79, height: 40)
        twice.set("start", stop, now: 0)
        twice.captureEnded(now: 1)
        twice.set("start", pill, now: 1.02)
        twice.captureEnded(now: 1.02)
        TestSupport.expect(twice.stopGuard(now: 1.2).map { $0.x <= stop.x && $0.maxY >= stop.maxY } ?? false,
                           "the second end shrank the guard: \(String(describing: twice.stopGuard(now: 1.2)))")
    }

    /// While recording, the middle (the cold start's caption, a notice, "Open Sorello to start a session") lies between
    /// the menu and Cancel: plain text, with room for a short line.
    private static func testRecordingKeepsTheMiddleForItsWords() {
        for bar in barWidths {
            for height in controlHeights {
                let recording = layout(bar, height, .expanded)
                TestSupport.expectEqual(recording.middle.x, recording.menu.maxX + IslandLayout.spacing)
                TestSupport.expectEqual(recording.middle.maxX + IslandLayout.spacing, recording.cancel!.x)
                TestSupport.expect(recording.middle.width >= 100, "no room for the caption at \(bar): \(recording.middle)")
            }
        }
    }

    /// Menu, middle, Cancel and island lie left to right inside the bar's padding (in the wait too),
    /// the spacing apart, without overlap; the middle takes what is left, never a negative width, even in a bar too narrow
    /// for everything.
    private static func testBarPartsNeverOverlap() {
        for bar in barWidths + [120] {
            for height in controlHeights {
                for form in forms {
                    let frames = layout(bar, height, form)
                    let middle = frames.middle.width > 0 ? [frames.middle] : []
                    let cancel = frames.cancel.map { [$0] } ?? []
                    let parts = [frames.menu] + middle + cancel + [frames.island]
                    for part in parts {
                        TestSupport.expect(part.width >= 0, "negative width in \(bar), \(form): \(frames)")
                        TestSupport.expect(part.x >= IslandLayout.padding - 1e-9 && part.maxX <= bar - IslandLayout.padding + 1e-9,
                                           "outside the bar \(bar), \(form): \(frames)")
                    }
                    for (a, b) in zip(parts, parts.dropFirst()) {
                        TestSupport.expect(b.x >= a.maxX + IslandLayout.spacing - 1e-9, "overlap in \(bar), \(form): \(frames)")
                    }
                    if form == .compact {
                        TestSupport.expectEqual(frames.middle.x, frames.menu.maxX + IslandLayout.spacing)
                    }
                }
            }
        }
    }

    // MARK: Left-handed

    /// The span reflected across the bar's middle.
    private static func mirrored(_ span: IslandLayout.Span, in bar: Double) -> IslandLayout.Span {
        IslandLayout.Span(x: bar - span.maxX, width: span.width)
    }

    /// Left-handed, the bar's parts are the right-handed ones reflected across its middle: Start and the island at the
    /// left end, growing rightwards, Cancel on the island's right, the menu button at the right end, the middle between.
    /// Off, the layout is exactly the right-handed one.
    private static func testLeftHandedMirrorsTheDictationControls() {
        for bar in barWidths + [120] {
            for height in controlHeights {
                for form in forms {
                    let right = layout(bar, height, form), left = layout(bar, height, form, leftHanded: true)
                    TestSupport.expectEqual(IslandLayout(barWidth: bar, controlHeight: height,
                                                         startWidth: IslandLayout.startWidth(labelWidth: 36, controlHeight: height),
                                                         form: form), right)
                    TestSupport.expectEqual(left.menu, mirrored(right.menu, in: bar))
                    TestSupport.expectEqual(left.island, mirrored(right.island, in: bar))
                    TestSupport.expectEqual(left.middle, mirrored(right.middle, in: bar))
                    TestSupport.expectEqual(left.cancel, right.cancel.map { mirrored($0, in: bar) })
                    TestSupport.expectEqual(left.island.x, IslandLayout.padding)
                    TestSupport.expectEqual(left.menu.maxX, bar - IslandLayout.padding)
                }
            }
        }
    }

    /// Every layout contract holds mirrored: the recording island under half the bar, Cancel beside it in the bar's
    /// left half (a left thumb's), a clear gap from Stop and from the wait's pill, with its 44-point target apart from
    /// Stop's and the menu's.
    private static func testLeftHandedKeepsEveryContractMirrored() {
        for bar in barWidths {
            for compact in [false, true] {
                let barHeight = compact ? KeyboardMetrics.compactBarHeight : KeyboardMetrics.barHeight
                let height = compact ? KeyboardMetrics.compactBarControlHeight : KeyboardMetrics.barControlHeight
                let top = (barHeight - height) / 2
                let recording = layout(bar, height, .expanded, leftHanded: true)
                let waiting = layout(bar, height, .processing, leftHanded: true)
                TestSupport.expectEqual(layout(bar, height, .compact, leftHanded: true).cancel, nil)
                guard let cancel = recording.cancel else {
                    TestSupport.expect(false, "no Cancel while recording at \(bar)")
                    continue
                }
                TestSupport.expect(recording.island.width < bar / 2, "the island is half the bar or more at \(bar)")
                TestSupport.expect(cancel.x + cancel.width / 2 < bar / 2, "Cancel is not in the left half at \(bar): \(cancel)")
                TestSupport.expectEqual(cancel.x - recording.island.maxX, IslandLayout.cancelGap)
                // The wait keeps the same gap, mirrored.
                TestSupport.expect(abs(waiting.cancel!.x - waiting.island.maxX - IslandLayout.cancelGap) < 1e-9,
                                   "Cancel is \(waiting.cancel!.x - waiting.island.maxX) pt from the wait at \(bar)")
                TestSupport.expect(waiting.cancel!.x + waiting.cancel!.width / 2 < bar / 2, "Cancel leaves the left half at \(bar)")
                let circle = KeyRect(x: cancel.x, y: top + (height - cancel.width) / 2, width: cancel.width, height: cancel.width)
                let area = KeyboardMetrics.cancelTapArea(circle: circle, barHeight: barHeight, compact: compact)
                TestSupport.expectEqual(area.width, 44)
                let island = KeyRect(x: recording.island.x, y: top, width: recording.island.width, height: height)
                let stop = KeyboardMetrics.startTapArea(capsule: island, barHeight: barHeight, compact: compact, capturing: true)
                TestSupport.expect(area.x - stop.maxX >= 8, "Cancel and Stop are \(area.x - stop.maxX) pt apart at \(bar)")
                TestSupport.expect(stop.width < bar / 2, "Stop reaches across half the top row at \(bar)")
                TestSupport.expect(area.maxX <= recording.menu.x - IslandLayout.spacing, "Cancel's area reaches the menu at \(bar)")
                TestSupport.expect(recording.middle.width >= 100, "no room in the middle at \(bar)")
            }
        }
    }

    /// Left-handed, Stop's reach into the top row covers the keys under the mirrored island, at the bar's left, and no
    /// others: the top row's right-hand keys type while recording.
    private static func testLeftHandedStopReachesTheKeysUnderItsIsland() {
        let width = 402.0, barHeight = KeyboardMetrics.barHeight, height = KeyboardMetrics.barControlHeight
        let recording = layout(width, height, .expanded, leftHanded: true)
        let island = KeyRect(x: recording.island.x, y: (barHeight - height) / 2, width: recording.island.width, height: height)
        let stop = KeyboardMetrics.startTapArea(capsule: island, barHeight: barHeight, compact: false, capturing: true)
        let metrics = KeyboardMetrics(width: width, height: KeyboardMetrics.regularHeight)
        let keys = KeyboardLayout.keys(for: .letters, metrics: metrics, showsGlobe: false)
        let topRow = keys.filter { $0.frame.y == metrics.rowY(0) }
        let reached = topRow.filter { KeyboardMetrics.keyPointGoesToStart(x: $0.frame.midX, y: $0.frame.midY, barHeight: barHeight, start: stop) }
        TestSupport.expect(reached.contains { $0.label == "q" } && reached.contains { $0.label == "w" }, "Stop misses q and w: \(reached.map(\.label))")
        TestSupport.expect(!reached.contains { $0.label == "p" } && !reached.contains { $0.label == "o" }, "Stop takes p or o")
        TestSupport.expect(reached.allSatisfy { $0.frame.midX < width / 2 }, "Stop reaches the right half")
    }

    /// The middle's content starts beside the menu button, so left-handed the bar is a true mirror. Right-handed, Undo,
    /// "Insert last" and the status line sit left to right from the menu button on the left; left-handed, the same
    /// items run from the menu button on the right, Undo beside it. The candidate strip spans the middle in either
    /// hand.
    private static func testTheMiddleStartsBesideTheMenuInEitherHand() {
        for bar in barWidths {
            for form in forms {
                let right = layout(bar, 38, form), left = layout(bar, 38, form, leftHanded: true)
                TestSupport.expectEqual(right.middleStart, .left)
                TestSupport.expectEqual(left.middleStart, .right)
                // The menu button is at the middle's start.
                TestSupport.expect(right.middle.x - right.menu.maxX <= IslandLayout.spacing + 1e-9, "the middle starts away from the menu")
                TestSupport.expect(left.menu.x - left.middle.maxX <= IslandLayout.spacing + 1e-9, "the middle starts away from the menu")
                let items = ["undo", "insertLast", "status"]
                TestSupport.expectEqual(right.leftToRight(fromMenu: items), items)
                TestSupport.expectEqual(left.leftToRight(fromMenu: items), ["status", "insertLast", "undo"])
            }
        }
    }
}
