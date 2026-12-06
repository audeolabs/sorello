import Foundation

enum KeyboardLayoutTests {
    static var tests: [TestCase] {
        [
            ("portraitMetricsMatchApple", testPortraitMetricsMatchApple),
            ("lettersLayer", testLettersLayer),
            ("numberAndSymbolLayers", testNumberAndSymbolLayers),
            ("globeOnlyWhenNeeded", testGlobeOnlyWhenNeeded),
            ("keysStayInsideAndNeverOverlap", testKeysStayInsideAndNeverOverlap),
            ("nearestKeyHasNoDeadGaps", testNearestKeyHasNoDeadGaps),
            ("landscapeKeepsACenteredBand", testLandscapeKeepsACenteredBand),
            ("reachAboveTheKeysIsTheBarBelowItsControls", testReachAboveTheKeysIsTheBarBelowItsControls),
            ("theSpaceBarGetsTheLeastOfItsGaps", testTheSpaceBarGetsTheLeastOfItsGaps),
            ("theBarOutsideItsControlsGoesToTheKeys", testTheBarOutsideItsControlsGoesToTheKeys),
            ("theCandidateStripTakesTheBarAndTheGapBelowIt", testTheCandidateStripTakesTheBarAndTheGapBelowIt),
            ("startReachesUpAndStopReachesIntoTheTopRow", testStartReachesUpAndStopReachesIntoTheTopRow),
            ("theDeleteKeyReachesTowardsM", testTheDeleteKeyReachesTowardsM),
            ("letterPitchIsTheTopRowPitch", testLetterPitchIsTheTopRowPitch),
            ("letterIndexIsAToZOnly", testLetterIndexIsAToZOnly),
            ("fieldsChangeOnlyTheBottomRow", testFieldsChangeOnlyTheBottomRow),
            ("emailFieldsHaveAtAndPeriodBesideTheSpaceBar", testEmailFieldsHaveAtAndPeriodBesideTheSpaceBar),
            ("urlFieldsHaveDomainKeysInPlaceOfTheSpaceBar", testURLFieldsHaveDomainKeysInPlaceOfTheSpaceBar),
            ("theEmojiKeyIsBesideTheSpaceBarWhereItBelongs", testTheEmojiKeyIsBesideTheSpaceBarWhereItBelongs),
            ("theEmojiLayerHasItsBottomKeysAndPanel", testTheEmojiLayerHasItsBottomKeysAndPanel),
            ("appleExactPortraitAcrossDevicesAndOS", testAppleExactPortraitAcrossDevicesAndOS),
            ("appleExactLandscapeAcrossDevicesAndOS", testAppleExactLandscapeAcrossDevicesAndOS),
            ("appleExactDuoFoldedAndUnfolded", testAppleExactDuoFoldedAndUnfolded),
            ("appleExactRow2NumbersAlignWithZToM", testAppleExactRow2NumbersAlignWithZToM),
            ("appleExactHomeButtonFieldRows", testAppleExactHomeButtonFieldRows),
            ("iPadAndFaceIDGlobeAndRotationTransients", testIPadAndFaceIDGlobeAndRotationTransients),
            ("reachIntoKeysMatchesActiveMetricsAcrossForms", testReachIntoKeysMatchesActiveMetricsAcrossForms),
            ("allFormsFieldsAndLayersStayInBoundsAndContiguous", testAllFormsFieldsAndLayersStayInBoundsAndContiguous),
        ]
    }

    private static func keys(_ layer: KeyboardLayer, width: Double = 402, height: Double = KeyboardMetrics.regularHeight,
                             globe: Bool = false, field: KeyboardField = .standard) -> [PlacedKey] {
        KeyboardLayout.keys(for: layer, metrics: KeyboardMetrics(width: width, height: height), showsGlobe: globe, field: field)
    }

    private static func bottomRow(_ placed: [PlacedKey]) -> [PlacedKey] {
        let bottom = placed.map(\.frame.y).max()!
        return placed.filter { $0.frame.y == bottom }.sorted { $0.frame.x < $1.frame.x }
    }

    private static func key(_ action: KeyAction, in keys: [PlacedKey]) -> PlacedKey {
        keys.first { $0.action == action }!
    }

    private static func testPortraitMetricsMatchApple() {
        // iPhone 17 Pro (402 pt, Face ID) and SE (375 pt, Home button), measured on iOS 26.5 and 27.2.
        TestSupport.expectEqual(KeyboardMetrics.keyCornerRadius, 8.0)
        let pro26Env = KeyboardEnvironment(screenWidth: 402, screenHeight: 874, osMajorVersion: 26)
        let pro26 = KeyboardMetrics(width: 402, height: KeyboardMetrics.keyAreaHeight(width: 402, environment: pro26Env),
                                    environment: pro26Env)
        TestSupport.expectEqual(pro26.rowHeight, 43)
        TestSupport.expectEqual(pro26.rowGap, 11)
        TestSupport.expectEqual(pro26.sideMargin, 6.5)
        TestSupport.expectEqual(pro26.keyGap, 6)
        TestSupport.expect(abs(pro26.letterWidth - 33.5) < 0.01, "pro letter width \(pro26.letterWidth)")
        let seEnv = KeyboardEnvironment(screenWidth: 375, screenHeight: 667, showsGlobe: true, osMajorVersion: 27)
        let se = KeyboardMetrics(width: 375, height: KeyboardMetrics.keyAreaHeight(width: 375, environment: seEnv),
                                 environment: seEnv)
        TestSupport.expectEqual(se.rowHeight, 42)
        TestSupport.expectEqual(se.rowGap, 12)
        TestSupport.expect(abs(se.letterWidth - 30.8) < 0.01, "SE letter width \(se.letterWidth)")
        TestSupport.expectEqual(se.rowY(0), 8)
        TestSupport.expectEqual(se.rowY(3), 8 + 3 * 54)
    }

    private static func testLettersLayer() {
        let letters = keys(.letters)
        TestSupport.expectEqual(letters.count, 26 + 6)
        let rows = Dictionary(grouping: letters, by: { $0.frame.y }).sorted { $0.key < $1.key }.map(\.value)
        TestSupport.expectEqual(rows.map(\.count), [10, 9, 9, 4])
        TestSupport.expectEqual(rows[0].map(\.label).joined(), "qwertyuiop")
        TestSupport.expectEqual(rows[2].first?.action, .shift)
        TestSupport.expectEqual(rows[2].last?.action, .delete)
        TestSupport.expectEqual(rows[3].map(\.action), [.layer(.numbers), .layer(.emoji), .space, .returnKey])
        // The middle row is centered under the top row.
        let a = key(.character("a"), in: letters), l = key(.character("l"), in: letters)
        TestSupport.expect(abs((a.frame.x + l.frame.maxX) / 2 - 201) < 0.01, "middle row centered")
        TestSupport.expectEqual(key(.character("q"), in: letters).frame.x, 6.5)
        TestSupport.expectEqual(key(.space, in: letters).label, "space")
    }

    private static func testNumberAndSymbolLayers() {
        let numbers = keys(.numbers)
        TestSupport.expectEqual(numbers.filter { if case .character = $0.action { return true }; return false }
            .map(\.label).joined(), "1234567890-/:;()$&@\".,?!'")
        TestSupport.expectEqual(key(.layer(.symbols), in: numbers).label, "#+=")
        TestSupport.expectEqual(key(.layer(.letters), in: numbers).label, "ABC")
        let symbols = keys(.symbols)
        TestSupport.expectEqual(symbols.filter { if case .character = $0.action { return true }; return false }
            .map(\.label).joined(), "[]{}#%^*+=_\\|~<>€£¥•.,?!'")
        TestSupport.expectEqual(key(.layer(.numbers), in: symbols).label, "123")
        // The five punctuation keys are wider than letters, as on Apple's keyboard.
        let period = key(.character("."), in: numbers)
        TestSupport.expect(period.frame.width > KeyboardMetrics(width: 402, height: 216).letterWidth * 1.2, "wide punctuation")
    }

    private static func testGlobeOnlyWhenNeeded() {
        TestSupport.expect(!keys(.letters).contains { $0.action == .nextKeyboard }, "no globe")
        let withGlobe = keys(.letters, globe: true)
        let globe = key(.nextKeyboard, in: withGlobe)
        let numbers = key(.layer(.numbers), in: withGlobe)
        TestSupport.expectEqual(globe.frame.width, numbers.frame.width)
        TestSupport.expect(key(.space, in: withGlobe).frame.width < key(.space, in: keys(.letters)).frame.width, "space shrinks")
    }

    private static func testKeysStayInsideAndNeverOverlap() {
        for width in [320.0, 375, 402, 440, 874] {
            for layer in [KeyboardLayer.letters, .numbers, .symbols, .emoji] { for field in [KeyboardField.standard, .email, .url, .webSearch] {
                let height = width > 600 ? KeyboardMetrics.compactHeight : KeyboardMetrics.regularHeight
                let placed = keys(layer, width: width, height: height, globe: true, field: field)
                if let space = placed.first(where: { $0.action == .space }) {
                    TestSupport.expect(space.frame.width >= 2.5 * KeyboardMetrics(width: width, height: height).letterWidth,
                                       "space bar too narrow in \(field) at \(width)")
                }
                for key in placed {
                    TestSupport.expect(key.frame.x >= 0 && key.frame.maxX <= width + 1e-9, "\(key.action) outside at \(width)")
                    TestSupport.expect(key.frame.y >= 0 && key.frame.maxY <= height + 1e-9, "\(key.action) below at \(width)")
                    TestSupport.expect(key.frame.width > 10, "\(key.action) too narrow at \(width)")
                }
                for (i, first) in placed.enumerated() {
                    for second in placed[(i + 1)...] {
                        let overlaps = first.frame.x < second.frame.maxX - 1e-9 && second.frame.x < first.frame.maxX - 1e-9
                            && first.frame.y < second.frame.maxY - 1e-9 && second.frame.y < first.frame.maxY - 1e-9
                        TestSupport.expect(!overlaps, "\(first.action) overlaps \(second.action) at \(width)")
                    }
                }
            } }
        }
    }

    private static func testNearestKeyHasNoDeadGaps() {
        let letters = keys(.letters)
        let q = key(.character("q"), in: letters), w = key(.character("w"), in: letters)
        func hit(_ x: Double, _ y: Double) -> KeyAction? {
            KeyboardLayout.nearestKey(toX: x, y: y, in: letters).map { letters[$0].action }
        }
        TestSupport.expectEqual(hit(q.frame.midX, q.frame.midY), .character("q"))
        // In the gap between q and w, slightly nearer w.
        TestSupport.expectEqual(hit(w.frame.x - 1, q.frame.midY), .character("w"))
        TestSupport.expectEqual(hit(q.frame.maxX + 1, q.frame.midY), .character("q"))
        // Above the keyboard's first row and between rows still hit a key.
        TestSupport.expectEqual(hit(q.frame.midX, -20), .character("q"))
        let a = key(.character("a"), in: letters)
        TestSupport.expectEqual(hit(a.frame.midX, a.frame.y - 2), .character("a"))
        // Left of "a" (the half-key indent) goes to "a", not into nothing.
        TestSupport.expectEqual(hit(1, a.frame.midY), .character("a"))
        TestSupport.expectEqual(hit(201, 400), .space)
        TestSupport.expectEqual(KeyboardLayout.nearestKey(toX: 0, y: 0, in: []), nil)
    }

    private static func testLandscapeKeepsACenteredBand() {
        let metrics = KeyboardMetrics(width: 874, height: KeyboardMetrics.compactHeight)
        TestSupport.expectEqual(metrics.sideMargin, 79)
        TestSupport.expectEqual(metrics.rowGap, 8)
        TestSupport.expect(metrics.rowHeight >= 31 && metrics.rowHeight <= 33, "landscape row height \(metrics.rowHeight)")
        let placed = keys(.letters, width: 874, height: KeyboardMetrics.compactHeight)
        TestSupport.expectEqual(key(.character("q"), in: placed).frame.x, 79)
    }

    private static func testReachAboveTheKeysIsTheBarBelowItsControls() {
        // ARCHITECTURE.md, "Reach and touch regions", Reach above the keys: the key area takes the strip of the bar
        // below its controls, half the difference of their heights (the controls are centred in the bar).
        TestSupport.expectEqual(KeyboardMetrics.barHeight, 56)
        TestSupport.expectEqual(KeyboardMetrics.barControlHeight, 38)
        TestSupport.expectEqual(KeyboardMetrics.compactBarHeight, 40)
        TestSupport.expectEqual(KeyboardMetrics.compactBarControlHeight, 32)
        TestSupport.expectEqual(KeyboardMetrics.reachAboveKeys(compact: false), 9)
        TestSupport.expectEqual(KeyboardMetrics.reachAboveKeys(compact: true), 4)
        // A touch there is the top-row key below it, in every layer, portrait and landscape.
        for (width, height, compact) in [(402.0, KeyboardMetrics.regularHeight, false), (874, KeyboardMetrics.compactHeight, true)] {
            let reach = KeyboardMetrics.reachAboveKeys(compact: compact)
            for layer in [KeyboardLayer.letters, .numbers, .symbols] {
                let placed = keys(layer, width: width, height: height)
                let top = placed.map(\.frame.y).min()!
                for key in placed where key.frame.y == top {
                    let hit = KeyboardLayout.nearestKey(toX: key.frame.midX, y: -reach, in: placed).map { placed[$0].action }
                    TestSupport.expectEqual(hit, key.action)
                }
            }
        }
    }

    private static func testTheSpaceBarGetsTheLeastOfItsGaps() {
        // ARCHITECTURE.md, "Reach and touch regions", A stricter space bar: a point outside the space bar counts as
        // `spaceMissPenalty` (8 pt) farther from it, so a low tap on the bottom letter row types its letter.
        TestSupport.expectEqual(KeyboardLayout.spaceMissPenalty, 8)
        for globe in [false, true] {
            let letters = keys(.letters, globe: globe)
            func hit(_ x: Double, _ y: Double) -> KeyAction? {
                KeyboardLayout.nearestKey(toX: x, y: y, in: letters).map { letters[$0].action }
            }
            let space = key(.space, in: letters).frame, n = key(.character("n"), in: letters).frame
            TestSupport.expect(n.midX > space.x && n.midX < space.maxX, "n is not above the space bar")
            // Portrait row gap (11 pt on Face ID): 9.5 pt for the letter, 1.5 pt for the space bar.
            TestSupport.expectEqual(hit(n.midX, n.maxY + 6), .character("n"))
            TestSupport.expectEqual(hit(n.midX, space.y - 2.0), .character("n"))
            TestSupport.expectEqual(hit(n.midX, space.y - 1.0), .space)
            // Inside its frame, and below it, the space bar as before.
            TestSupport.expectEqual(hit(n.midX, space.y + 0.5), .space)
            TestSupport.expectEqual(hit(space.midX, space.maxY + 3), .space)
            // The gaps beside it go to the neighbours, right up to its edge.
            let left = letters[letters.firstIndex { $0.action == .space }! - 1]
            TestSupport.expectEqual(hit(space.x - 0.5, space.midY), left.action)
            TestSupport.expectEqual(hit(space.maxX + 0.5, space.midY), .returnKey)
            TestSupport.expectEqual(hit(space.x + 0.5, space.midY), .space)
            // Other keys are unchanged: the gap between two letters still splits in half.
            let m = key(.character("m"), in: letters).frame
            TestSupport.expectEqual(hit(n.maxX + 0.4 * (m.x - n.maxX), n.midY), .character("n"))
            TestSupport.expectEqual(hit(n.maxX + 0.6 * (m.x - n.maxX), n.midY), .character("m"))
        }
        // In landscape the letters take the whole 7 pt gap above it.
        let landscape = keys(.letters, width: 874, height: KeyboardMetrics.compactHeight)
        let space = key(.space, in: landscape).frame, n = key(.character("n"), in: landscape).frame
        TestSupport.expect(n.midX > space.x && n.midX < space.maxX, "n is not above the landscape space bar")
        let hit = KeyboardLayout.nearestKey(toX: n.midX, y: space.y - 0.5, in: landscape).map { landscape[$0].action }
        TestSupport.expectEqual(hit, .character("n"))
    }

    private static func testTheBarOutsideItsControlsGoesToTheKeys() {
        // ARCHITECTURE.md, "Reach and touch regions", The bar outside its controls: any point of the bar outside every
        // control's frame goes to the keys (each control's tap area is exactly its frame, so no point is dead); with
        // no control frames reported yet, only the strip below the controls.
        let bar = KeyboardMetrics.barHeight
        let menu = KeyRect(x: 8, y: 9, width: 38, height: 38), start = KeyRect(x: 300, y: 9, width: 92, height: 38)
        func goes(_ x: Double, _ y: Double, compact: Bool = false, _ controls: [KeyRect] = [menu, start]) -> Bool {
            KeyboardMetrics.barPointGoesToKeys(x: x, y: y, barHeight: compact ? KeyboardMetrics.compactBarHeight : bar,
                                               compact: compact, controls: controls)
        }
        // Empty bar space, top to bottom, and the status line's place in the middle.
        TestSupport.expect(goes(150, 0) && goes(150, menu.midY) && goes(150, bar - 0.5), "empty bar space kept from the keys")
        // On a control, its edges included, the bar keeps the touch; just outside, the keys take it.
        TestSupport.expect(!goes(20, menu.midY), "the menu button")
        TestSupport.expect(!goes(menu.maxX, menu.midY) && !goes(start.x, start.maxY), "a control's edge")
        TestSupport.expect(goes(menu.maxX + 0.5, menu.midY), "just right of the menu button")
        TestSupport.expect(goes(350, start.maxY + 0.5), "just below the Start capsule")
        TestSupport.expect(goes(start.x - 0.5, start.y - 0.5), "just outside the Start capsule's corner")
        // Outside the bar, nothing.
        TestSupport.expect(!goes(150, -1) && !goes(150, bar + 1), "outside the bar")
        // No frames yet: only the strip below the controls (9 pt in portrait, 4 in landscape).
        TestSupport.expect(goes(150, bar - 8.5, []) && !goes(150, bar - 9.5, []), "portrait strip without frames")
        let compactBar = KeyboardMetrics.compactBarHeight
        TestSupport.expect(goes(150, compactBar - 3.5, compact: true, []) && !goes(150, compactBar - 4.5, compact: true, []),
                           "landscape strip without frames")
    }

    private static func testTheCandidateStripTakesTheBarAndTheGapBelowIt() {
        // ARCHITECTURE.md, "Reach and touch regions" (AJ, 2026-11-04: taps on a suggestion typed a top-row letter; AJ,
        // 2026-11-16: so did taps in the gap between the bar and the top row): the candidate strip's tap area is its
        // width, from the bar's top down through the gap above the top row of keys, so no point above or below a
        // suggestion goes to the keys. Under the strip the top-row keys keep exactly their frames; beside the strip
        // the keys still take the bar and the gap.
        for (width, height, compact) in [(402.0, KeyboardMetrics.regularHeight, false), (874, KeyboardMetrics.compactHeight, true)] {
            let bar = compact ? KeyboardMetrics.compactBarHeight : KeyboardMetrics.barHeight
            let words = (compact ? KeyboardMetrics.compactBarControlHeight : KeyboardMetrics.barControlHeight) - 8
            let metrics = KeyboardMetrics(width: width, height: height)
            let gap = metrics.rowY(0)
            TestSupport.expectEqual(KeyboardMetrics.candidateReachIntoKeys(compact: compact), gap)
            TestSupport.expectEqual(gap, compact ? 5 : 8)
            let strip = KeyRect(x: 54, y: (bar - words) / 2, width: 230, height: words)
            let area = KeyboardMetrics.candidateTapArea(strip: strip, barHeight: bar, compact: compact)
            TestSupport.expectEqual(area, KeyRect(x: strip.x, y: 0, width: strip.width, height: bar + gap))

            // In the bar: every point on the strip, top to bottom, is the strip's.
            let start = KeyboardMetrics.startTapArea(capsule: KeyRect(x: 300, y: (bar - words - 8) / 2, width: 92, height: words + 8),
                                                     barHeight: bar, compact: compact, capturing: false)
            func goes(_ x: Double, _ y: Double) -> Bool {
                KeyboardMetrics.barPointGoesToKeys(x: x, y: y, barHeight: bar, compact: compact, controls: [area, start])
            }
            for x in [strip.x, strip.midX, strip.maxX] {
                for y in stride(from: 0, through: bar, by: 0.5) {
                    TestSupport.expect(!goes(x, y), "(\(x), \(y)) on the strip goes to the keys, compact \(compact)")
                }
            }
            TestSupport.expect(goes(strip.x - 0.5, bar - 1) && goes(strip.maxX + 0.5, bar - 1),
                               "beside the strip the keys lost the bar, compact \(compact)")

            // In the key area (its own coordinates): the gap above the top row under the strip is the strip's, to the
            // top row's edge; the top-row keys under it keep their whole frames, and beside it the keys keep the gap.
            func toStrip(_ x: Double, _ y: Double, _ strip: KeyRect? = area) -> Bool {
                KeyboardMetrics.keyPointGoesToCandidates(x: x, y: y, barHeight: bar, strip: strip)
            }
            for x in [strip.x, strip.midX, strip.maxX] {
                for y in stride(from: 0, through: gap, by: 0.5) {
                    TestSupport.expect(toStrip(x, y), "(\(x), \(y)) in the gap under the strip types, compact \(compact)")
                }
            }
            let placed = keys(.letters, width: width, height: height)
            for key in placed where key.frame.x < area.maxX && key.frame.maxX > area.x {
                let x = min(max(key.frame.midX, area.x), area.maxX)
                for y in stride(from: key.frame.y + 0.5, through: key.frame.maxY, by: 0.5) {
                    TestSupport.expect(!toStrip(x, y), "\(key.label) at y \(y) under the strip, compact \(compact)")
                }
            }
            TestSupport.expect(!toStrip(area.x - 0.5, 1) && !toStrip(area.maxX + 0.5, 1),
                               "beside the strip the keys lost the gap, compact \(compact)")
            TestSupport.expect(!toStrip(strip.midX, -1), "above the key area, compact \(compact)")
            TestSupport.expect(!toStrip(strip.midX, 1, nil), "no strip, compact \(compact)")
        }
    }

    private static func testStartReachesUpAndStopReachesIntoTheTopRow() {
        // ARCHITECTURE.md, "Reach and touch regions": the Start capsule's tap area is its frame inset by
        // `startHitInset` (6 pt) at the sides and bottom, reaching up to the bar's top; while dictation is starting
        // or recording it also reaches down through the top key row, to halfway into the gap below it.
        TestSupport.expectEqual(KeyboardMetrics.startHitInset, 6)
        for (width, height, compact) in [(402.0, KeyboardMetrics.regularHeight, false), (874, KeyboardMetrics.compactHeight, true)] {
            let bar = compact ? KeyboardMetrics.compactBarHeight : KeyboardMetrics.barHeight
            let control = compact ? KeyboardMetrics.compactBarControlHeight : KeyboardMetrics.barControlHeight
            let top = KeyboardMetrics.reachAboveKeys(compact: compact)
            let capsule = KeyRect(x: width - 100, y: top, width: 92, height: control)
            let idle = KeyboardMetrics.startTapArea(capsule: capsule, barHeight: bar, compact: compact, capturing: false)
            let stop = KeyboardMetrics.startTapArea(capsule: capsule, barHeight: bar, compact: compact, capturing: true)
            TestSupport.expectEqual(idle, KeyRect(x: capsule.x + 6, y: 0, width: 80, height: capsule.maxY - 6))
            TestSupport.expectEqual(stop, KeyRect(x: capsule.x + 6, y: 0, width: 80,
                                                  height: bar + KeyboardMetrics.stopReachIntoKeys(compact: compact)))

            // Into the keys only while capturing, and only through the top row: the row below keeps all its keys.
            let metrics = KeyboardMetrics(width: width, height: height)
            TestSupport.expectEqual(KeyboardMetrics.stopReachIntoKeys(compact: compact),
                                    metrics.rowY(0) + metrics.rowHeight + metrics.rowGap / 2)
            let placed = keys(.letters, width: width, height: height)
            for key in placed where key.frame.x < stop.maxX && key.frame.maxX > stop.x {
                let point = (x: min(max(key.frame.midX, stop.x), stop.maxX), y: key.frame.midY)
                let underStop = KeyboardMetrics.keyPointGoesToStart(x: point.x, y: point.y, barHeight: bar, start: stop)
                TestSupport.expect(underStop == (key.frame.y == metrics.rowY(0)), "\(key.label) under Stop: \(underStop)")
                TestSupport.expect(!KeyboardMetrics.keyPointGoesToStart(x: point.x, y: point.y, barHeight: bar, start: idle),
                                   "\(key.label) under Start")
            }
            let below = KeyboardMetrics.stopReachIntoKeys(compact: compact)
            TestSupport.expect(KeyboardMetrics.keyPointGoesToStart(x: stop.midX, y: below, barHeight: bar, start: stop)
                               && !KeyboardMetrics.keyPointGoesToStart(x: stop.midX, y: below + 0.5, barHeight: bar, start: stop)
                               && !KeyboardMetrics.keyPointGoesToStart(x: stop.x - 0.5, y: 1, barHeight: bar, start: stop),
                               "Stop's edges in the keys")
            // Points above the key area are the bar's (`barPointGoesToKeys`), never this test's.
            TestSupport.expect(!KeyboardMetrics.keyPointGoesToStart(x: stop.midX, y: -1, barHeight: bar, start: stop),
                               "above the key area")
            TestSupport.expect(!KeyboardMetrics.keyPointGoesToStart(x: stop.midX, y: 1, barHeight: bar, start: nil), "no frame")

            // In the bar: everything above the capsule is Start's; the ring below and beside it is still the keys'.
            func goes(_ x: Double, _ y: Double, _ area: KeyRect) -> Bool {
                KeyboardMetrics.barPointGoesToKeys(x: x, y: y, barHeight: bar, compact: compact, controls: [area])
            }
            TestSupport.expect(!goes(capsule.midX, 0, idle) && !goes(capsule.midX, top / 2, idle), "above Start")
            TestSupport.expect(goes(capsule.midX, idle.maxY + 0.5, idle) && goes(capsule.x + 5.5, capsule.midY, idle),
                               "the ring around Start")
            TestSupport.expect(!goes(capsule.midX, bar, stop), "below Stop")
        }
    }

    private static func testTheDeleteKeyReachesTowardsM() {
        // ARCHITECTURE.md, "Reach and touch regions", A wider delete key: delete's frame counts `deleteReachLeft`
        // (8 pt) further left.
        TestSupport.expectEqual(KeyboardLayout.deleteReachLeft, 8)
        for globe in [false, true] {
            let letters = keys(.letters, globe: globe)
            func hit(_ x: Double, _ y: Double) -> KeyAction? {
                KeyboardLayout.nearestKey(toX: x, y: y, in: letters).map { letters[$0].action }
            }
            let delete = key(.delete, in: letters).frame, m = key(.character("m"), in: letters).frame
            let gap = delete.x - m.maxX
            TestSupport.expect(gap > 8, "the gap beside m is only \(gap)")
            // The gap splits at 8 pt plus half the rest from delete's edge, not at half.
            let split = 8 + (gap - 8) / 2
            TestSupport.expectEqual(hit(delete.x - split + 0.5, delete.midY), .delete)
            TestSupport.expectEqual(hit(delete.x - split - 0.5, delete.midY), .character("m"))
            TestSupport.expectEqual(hit(m.maxX - 0.5, delete.midY), .character("m"))
            // Above and below its frame, the gaps split as before.
            let l = key(.character("l"), in: letters).frame, ret = key(.returnKey, in: letters).frame
            TestSupport.expectEqual(hit(delete.midX, delete.y - (delete.y - l.maxY) / 2 + 0.5), .delete)
            TestSupport.expectEqual(hit(delete.midX, delete.y - (delete.y - l.maxY) / 2 - 0.5), .character("l"))
            TestSupport.expectEqual(hit(delete.midX, delete.maxY + (ret.y - delete.maxY) / 2 - 0.5), .delete)
            TestSupport.expectEqual(hit(delete.midX, delete.maxY + (ret.y - delete.maxY) / 2 + 0.5), .returnKey)
        }
    }
}

// MARK: Letter pitch

extension KeyboardLayoutTests {
    /// Every key area the keyboard lays out: iPhone portrait and landscape widths, iPad widths, at the
    /// regular and compact heights, with and without the globe.
    static var shippedMetrics: [(metrics: KeyboardMetrics, globe: Bool)] {
        let widths: [Double] = [320, 375, 390, 393, 402, 414, 428, 430, 440, 667, 744, 812, 820, 844, 852, 874, 896,
                                926, 932, 956, 1024, 1180, 1366]
        let heights = [KeyboardMetrics.regularHeight, KeyboardMetrics.compactHeight, 260]
        return widths.flatMap { width in
            heights.flatMap { height in [false, true].map { (KeyboardMetrics(width: width, height: height), $0) } }
        }
    }

    fileprivate static func testLetterPitchIsTheTopRowPitch() {
        // The distance between neighbouring top-row letter centres on the letters layer; the other layers
        // have no letters, so no pitch.
        for (metrics, globe) in shippedMetrics {
            let letters = KeyboardLayout.keys(for: .letters, metrics: metrics, showsGlobe: globe)
            let pitch = KeyboardLayout.letterPitch(in: letters)
            TestSupport.expect(pitch.map { abs($0 - (metrics.letterWidth + metrics.keyGap)) < 1e-9 } == true,
                               "pitch \(String(describing: pitch)) at \(metrics.width)×\(metrics.height)")
            for layer in [KeyboardLayer.numbers, .symbols] {
                let keys = KeyboardLayout.keys(for: layer, metrics: metrics, showsGlobe: globe)
                TestSupport.expectEqual(KeyboardLayout.letterPitch(in: keys), nil)
            }
        }
        TestSupport.expectEqual(KeyboardLayout.letterPitch(in: []), nil)
        // One top-row letter has no pitch.
        let q = keys(.letters).filter { $0.action == .character("q") }
        TestSupport.expectEqual(KeyboardLayout.letterPitch(in: q), nil)
    }

    fileprivate static func testLetterIndexIsAToZOnly() {
        let alphabet = "abcdefghijklmnopqrstuvwxyz".map { KeyAction.character(String($0)).letterIndex }
        TestSupport.expectEqual(alphabet, Array(0 ..< 26))
        let others: [KeyAction] = [.character("A"), .character("é"), .character("e\u{301}"), .character("1"),
                                   .character("ab"), .character(""), .character("'"), .space, .shift, .delete, .returnKey,
                                   .layer(.numbers), .nextKeyboard]
        TestSupport.expectEqual(others.map(\.letterIndex), Array(repeating: nil, count: others.count))
        // The tap prior's columns: the letters, then the space bar.
        TestSupport.expectEqual(TapDecoder.outputIndex(of: .space), 26)
        TestSupport.expectEqual(TapDecoder.outputIndex(of: .character("q")), 16)
        TestSupport.expectEqual(others.filter { $0 != .space }.map { TapDecoder.outputIndex(of: $0) },
                                Array(repeating: nil, count: others.count - 1))
    }

    /// Only the bottom row differs between fields; the letter rows, and the number and symbol layers (but for the emoji
    /// key), are the same everywhere, so the keyboard keeps its shape in every app.
    private static func testFieldsChangeOnlyTheBottomRow() {
        for width in [375.0, 402] {
            for globe in [false, true] {
                let standard = keys(.letters, width: width, globe: globe)
                let bottom = standard.map(\.frame.y).max()!
                for field in [KeyboardField.email, .url, .webSearch] {
                    let other = keys(.letters, width: width, globe: globe, field: field)
                    TestSupport.expectEqual(other.filter { $0.frame.y != bottom }, standard.filter { $0.frame.y != bottom })
                    TestSupport.expect(other.filter { $0.frame.y == bottom }.allSatisfy { $0.frame.height == standard.last!.frame.height },
                                       "bottom row height in \(field)")
                    for layer in [KeyboardLayer.numbers, .symbols] {
                        let plain = keys(layer, width: width, globe: globe).filter { $0.action != .layer(.emoji) }
                        let fieldKeys = keys(layer, width: width, globe: globe, field: field)
                        TestSupport.expectEqual(fieldKeys.filter { $0.frame.y != bottom }, plain.filter { $0.frame.y != bottom })
                        TestSupport.expectEqual(bottomRow(fieldKeys).map(\.action).filter { $0 != .layer(.emoji) },
                                                bottomRow(plain).map(\.action))
                    }
                }
            }
        }
    }

    /// Apple's email keyboard: "@" and "." (1.25 pitches wide in portrait) between a narrower space bar and return.
    /// They type themselves, and the return key keeps its width.
    private static func testEmailFieldsHaveAtAndPeriodBesideTheSpaceBar() {
        for globe in [false, true] {
            let row = bottomRow(keys(.letters, width: 375, globe: globe, field: .email))
            let expected: [KeyAction] = [.layer(.numbers)] + (globe ? [.nextKeyboard] : []) + [.space, .character("@"), .character("."), .returnKey]
            TestSupport.expectEqual(row.map(\.action), expected)
            let metrics = KeyboardMetrics(width: 375, height: KeyboardMetrics.regularHeight)
            let expectedFieldWidth = 1.25 * metrics.pitch - metrics.keyGap
            for key in row where key.action == .character("@") || key.action == .character(".") {
                TestSupport.expect(abs(key.frame.width - expectedFieldWidth) < 1e-9, "email key width \(key.frame.width)")
                TestSupport.expectEqual(key.label, key.action == .character("@") ? "@" : ".")
            }
            TestSupport.expect(abs(row.last!.frame.width - metrics.returnWidth) < 1e-9, "return width \(row.last!.frame.width)")
            TestSupport.expect(row.first { $0.action == .space }!.frame.width
                               < bottomRow(keys(.letters, width: 375, globe: globe)).first { $0.action == .space }!.frame.width,
                               "email space bar is not narrower")
        }
    }

    /// Apple's URL keyboard: ".", "/" and ".com" share the space bar's room (there is none), equally wide.
    private static func testURLFieldsHaveDomainKeysInPlaceOfTheSpaceBar() {
        for globe in [false, true] {
            let row = bottomRow(keys(.letters, width: 375, globe: globe, field: .url))
            let expected: [KeyAction] = [.layer(.numbers)] + (globe ? [.nextKeyboard] : [])
                + [.character("."), .character("/"), .character(KeyboardLayout.dotCom), .returnKey]
            TestSupport.expectEqual(row.map(\.action), expected)
            let domain = row.filter { if case .character = $0.action { return true }; return false }
            TestSupport.expectEqual(domain.map(\.label), [".", "/", ".com"])
            TestSupport.expect(domain.allSatisfy { abs($0.frame.width - domain[0].frame.width) < 1e-9 }, "unequal domain keys")
            TestSupport.expect(domain[0].frame.width > KeyboardMetrics(width: 375, height: 216).letterWidth * 1.5, "domain keys too narrow")
        }
        // Web search fields (a browser's address bar) keep the space bar, with "." beside a narrower Go/Search Return.
        let search = bottomRow(keys(.letters, field: .webSearch))
        TestSupport.expectEqual(search.map(\.action), [.layer(.numbers), .layer(.emoji), .space, .character("."), .returnKey])
        let standard = bottomRow(keys(.letters, field: .standard))
        TestSupport.expect(search.last!.frame.width < standard.last!.frame.width, "webSearch return matches Apple's narrower Go key")
    }

    /// The emoji key sits between the layer key (and the globe, when shown) and the space bar, on every layer;
    /// without a globe it splits Apple's left block with the layer key, and with a globe it sits in Apple's mic slot,
    /// keeping Space and Return aligned with Apple; email and URL fields have none.
    private static func testTheEmojiKeyIsBesideTheSpaceBarWhereItBelongs() {
        TestSupport.expect(KeyboardField.standard.showsEmojiKey && KeyboardField.webSearch.showsEmojiKey, "emoji key missing")
        TestSupport.expect(!KeyboardField.email.showsEmojiKey && !KeyboardField.url.showsEmojiKey, "emoji key in email or URL")
        for layer in [KeyboardLayer.letters, .numbers, .symbols] {
            for globe in [false, true] {
                let row = bottomRow(keys(layer, width: 375, globe: globe))
                let index = row.firstIndex { $0.action == .layer(.emoji) }!
                TestSupport.expectEqual(index, globe ? 2 : 1)
                TestSupport.expectEqual(row[index + 1].action, .space)
                if !globe {
                    TestSupport.expect(abs(row[index].frame.width - row[0].frame.width) < 1e-9, "123 and emoji split left block")
                } else {
                    let metrics = KeyboardMetrics(width: 375, height: KeyboardMetrics.regularHeight)
                    TestSupport.expect(abs(row[index].frame.width - metrics.letterWidth) < 1e-9, "SE emoji takes 1-pitch mic slot")
                }
                for field in [KeyboardField.email, .url] {
                    TestSupport.expect(!keys(layer, globe: globe, field: field).contains { $0.action == .layer(.emoji) },
                                       "emoji key in \(field)")
                }
            }
        }
    }

    /// The emoji panel keeps the keyboard's height: its grid fills the area above the bottom row, whose layer key
    /// ("ABC", back to letters), globe and delete sit where they are on the letters layer, and the jump bar takes the
    /// rest of the bottom, so every point of the panel is the grid's, the jump bar's or a key's.
    private static func testTheEmojiLayerHasItsBottomKeysAndPanel() {
        for (width, height) in [(375.0, KeyboardMetrics.regularHeight), (402, KeyboardMetrics.regularHeight), (874, KeyboardMetrics.compactHeight)] {
            for globe in [false, true] {
                let metrics = KeyboardMetrics(width: width, height: height)
                let emoji = keys(.emoji, width: width, height: height, globe: globe)
                let letters = keys(.letters, width: width, height: height, globe: globe)
                TestSupport.expectEqual(emoji.map(\.action), [.layer(.letters)] + (globe ? [.nextKeyboard] : []) + [.delete])
                TestSupport.expectEqual(emoji[0].label, "ABC")
                TestSupport.expectEqual(emoji[0].frame, key(.layer(.numbers), in: letters).frame)
                if globe { TestSupport.expectEqual(emoji[1].frame, key(.nextKeyboard, in: letters).frame) }
                TestSupport.expectEqual(emoji.last!.frame.maxX, key(.delete, in: letters).frame.maxX)
                TestSupport.expectEqual(emoji.last!.frame.y, metrics.rowY(3))
                let grid = KeyboardLayout.emojiGridFrame(metrics: metrics)
                let jump = KeyboardLayout.emojiJumpBarFrame(metrics: metrics, showsGlobe: globe)
                TestSupport.expectEqual(grid.y, 0)
                TestSupport.expectEqual(grid.width, width)
                TestSupport.expectEqual(jump.y, grid.maxY)
                TestSupport.expectEqual(jump.maxY, height)
                TestSupport.expect(jump.x > emoji[globe ? 1 : 0].frame.maxX && jump.maxX < emoji.last!.frame.x, "jump bar overlaps a key")
                TestSupport.expect(jump.width > 120, "jump bar too narrow at \(width)")
            }
        }
    }

    /// Measured Apple portrait keyboard frames across Home-button, mini, standard Face ID and large-format Face ID
    /// iPhones on both iOS 26 and iOS 27 (within 0.35 pt of simulator captures).
    private static func testAppleExactPortraitAcrossDevicesAndOS() {
        struct Case {
            var name: String
            var sw: Double, sh: Double
            var globe: Bool
            var scaleRatio: Double
            var os: Int
            var rowH: Double, rowGap: Double, bottomPad: Double
            var letW: Double, shiftW: Double, spaceW: Double, retW: Double
        }
        let cases: [Case] = [
            Case(name: "SE3-26",      sw: 375, sh: 667, globe: true,  scaleRatio: 1.0,  os: 26, rowH: 42.0, rowGap: 12.0,  bottomPad: 4.0, letW: 30.8, shiftW: 42.00, spaceW: 141.20, retW: 86.00),
            Case(name: "SE3-27",      sw: 375, sh: 667, globe: true,  scaleRatio: 1.0,  os: 27, rowH: 42.0, rowGap: 12.0,  bottomPad: 4.0, letW: 30.8, shiftW: 42.00, spaceW: 141.20, retW: 86.00),
            Case(name: "11Pro-26",    sw: 375, sh: 812, globe: false, scaleRatio: 1.0,  os: 26, rowH: 43.0, rowGap: 11.0,  bottomPad: 3.0, letW: 30.8, shiftW: 42.00, spaceW: 178.00, retW: 86.00),
            Case(name: "11Pro-27",    sw: 375, sh: 812, globe: false, scaleRatio: 1.0,  os: 27, rowH: 43.0, rowGap: 11.0,  bottomPad: 0.0, letW: 30.8, shiftW: 42.00, spaceW: 178.00, retW: 86.00),
            Case(name: "13mini-26",   sw: 375, sh: 812, globe: false, scaleRatio: 0.96, os: 26, rowH: 45.5, rowGap: 10.75, bottomPad: 3.0, letW: 30.8, shiftW: 42.00, spaceW: 178.00, retW: 86.00),
            Case(name: "13mini-27",   sw: 375, sh: 812, globe: false, scaleRatio: 0.96, os: 27, rowH: 45.5, rowGap: 10.75, bottomPad: 0.0, letW: 30.8, shiftW: 42.00, spaceW: 178.00, retW: 86.00),
            Case(name: "17e-26",      sw: 390, sh: 844, globe: false, scaleRatio: 1.0,  os: 26, rowH: 43.0, rowGap: 11.0,  bottomPad: 3.0, letW: 32.3, shiftW: 43.88, spaceW: 185.50, retW: 89.75),
            Case(name: "17e-27",      sw: 390, sh: 844, globe: false, scaleRatio: 1.0,  os: 27, rowH: 43.0, rowGap: 11.0,  bottomPad: 0.0, letW: 32.3, shiftW: 43.88, spaceW: 185.50, retW: 89.75),
            Case(name: "16-26",       sw: 393, sh: 852, globe: false, scaleRatio: 1.0,  os: 26, rowH: 43.0, rowGap: 11.0,  bottomPad: 3.0, letW: 32.6, shiftW: 44.25, spaceW: 187.00, retW: 90.50),
            Case(name: "17Pro-26",    sw: 402, sh: 874, globe: false, scaleRatio: 1.0,  os: 26, rowH: 43.0, rowGap: 11.0,  bottomPad: 3.0, letW: 33.5, shiftW: 45.38, spaceW: 191.50, retW: 92.75),
            Case(name: "17Pro-27",    sw: 402, sh: 874, globe: false, scaleRatio: 1.0,  os: 27, rowH: 43.0, rowGap: 11.0,  bottomPad: 0.0, letW: 33.5, shiftW: 45.38, spaceW: 191.50, retW: 92.75),
            Case(name: "11-26",       sw: 414, sh: 896, globe: false, scaleRatio: 1.0,  os: 26, rowH: 45.0, rowGap: 11.0,  bottomPad: 5.0, letW: 34.7, shiftW: 46.88, spaceW: 197.50, retW: 95.75),
            Case(name: "11-27",       sw: 414, sh: 896, globe: false, scaleRatio: 1.0,  os: 27, rowH: 45.0, rowGap: 11.0,  bottomPad: 7.0, letW: 34.7, shiftW: 46.88, spaceW: 197.50, retW: 95.75),
            Case(name: "Air-26",      sw: 420, sh: 912, globe: false, scaleRatio: 1.0,  os: 26, rowH: 45.0, rowGap: 11.0,  bottomPad: 5.0, letW: 35.3, shiftW: 47.62, spaceW: 200.50, retW: 97.25),
            Case(name: "Air-27",      sw: 420, sh: 912, globe: false, scaleRatio: 1.0,  os: 27, rowH: 45.0, rowGap: 11.0,  bottomPad: 7.0, letW: 35.3, shiftW: 47.62, spaceW: 200.50, retW: 97.25),
            Case(name: "17ProMax-26", sw: 440, sh: 956, globe: false, scaleRatio: 1.0,  os: 26, rowH: 45.0, rowGap: 11.0,  bottomPad: 5.0, letW: 37.3, shiftW: 50.12, spaceW: 210.50, retW: 102.25),
            Case(name: "17ProMax-27", sw: 440, sh: 956, globe: false, scaleRatio: 1.0,  os: 27, rowH: 45.0, rowGap: 11.0,  bottomPad: 7.0, letW: 37.3, shiftW: 50.12, spaceW: 210.50, retW: 102.25),
        ]
        for c in cases {
            let env = KeyboardEnvironment(screenWidth: c.sw, screenHeight: c.sh, isCompact: false,
                                          showsGlobe: c.globe, displayScaleRatio: c.scaleRatio, osMajorVersion: c.os)
            let h = KeyboardMetrics.keyAreaHeight(width: c.sw, environment: env)
            let m = KeyboardMetrics(width: c.sw, height: h, environment: env)
            let placed = KeyboardLayout.keys(for: .letters, metrics: m, showsGlobe: c.globe)
            TestSupport.expect(abs(m.rowHeight - c.rowH) < 0.05, "\(c.name) rowH \(m.rowHeight)")
            TestSupport.expect(abs(m.rowGap - c.rowGap) < 0.05, "\(c.name) rowGap \(m.rowGap)")
            TestSupport.expect(abs(m.bottomPadding - c.bottomPad) < 0.05, "\(c.name) bottomPad \(m.bottomPadding)")
            TestSupport.expect(abs(m.letterWidth - c.letW) < 0.05, "\(c.name) letW \(m.letterWidth)")
            TestSupport.expect(abs(key(.shift, in: placed).frame.width - c.shiftW) < 0.05, "\(c.name) shiftW")
            TestSupport.expect(abs(key(.space, in: placed).frame.width - c.spaceW) < 0.05, "\(c.name) spaceW")
            TestSupport.expect(abs(key(.returnKey, in: placed).frame.width - c.retW) < 0.05, "\(c.name) retW")
            // z..m align identically with s..k.
            let s = key(.character("s"), in: placed), k = key(.character("k"), in: placed)
            let z = key(.character("z"), in: placed), mm = key(.character("m"), in: placed)
            TestSupport.expect(abs(z.frame.x - s.frame.x) < 1e-9, "\(c.name) z aligns with s")
            TestSupport.expect(abs(mm.frame.maxX - k.frame.maxX) < 1e-9, "\(c.name) m aligns with k")
        }
    }

    /// Measured Apple landscape keyboard frames across Home-button, mini, standard and large-format Face ID iPhones
    /// on both iOS 26 (27.33 pt keys) and iOS 27 (32 pt keys), using iOS's actual inset extension container width.
    private static func testAppleExactLandscapeAcrossDevicesAndOS() {
        struct Case {
            var name: String
            var viewW: Double, sw: Double, sh: Double
            var globe: Bool
            var scaleRatio: Double
            var os: Int
            var sideMargin: Double, rowH: Double, rowGap: Double, bottomPad: Double
            var letW: Double, shiftW: Double, spaceW: Double, retW: Double
        }
        let cases: [Case] = [
            Case(name: "SE3-26",      viewW: 667, sw: 667, sh: 375, globe: true,  scaleRatio: 1.0,  os: 26, sideMargin: 72, rowH: 32.0,     rowGap: 8.0, bottomPad: 4.0, letW: 46.9, shiftW: 62.77, spaceW: 269.08, retW: 99.80),
            Case(name: "SE3-27",      viewW: 667, sw: 667, sh: 375, globe: true,  scaleRatio: 1.0,  os: 27, sideMargin: 72, rowH: 32.0,     rowGap: 8.0, bottomPad: 4.0, letW: 46.9, shiftW: 62.77, spaceW: 269.08, retW: 99.80),
            Case(name: "13mini-26",   viewW: 662, sw: 812, sh: 375, globe: false, scaleRatio: 0.96, os: 26, sideMargin: 4,  rowH: 28.8,     rowGap: 8.0, bottomPad: 4.2, letW: 60.0, shiftW: 79.80, spaceW: 390.00, retW: 126.00),
            Case(name: "13mini-27",   viewW: 662, sw: 812, sh: 375, globe: false, scaleRatio: 0.96, os: 27, sideMargin: 4,  rowH: 33.8,     rowGap: 7.8, bottomPad: 2.1, letW: 60.0, shiftW: 79.80, spaceW: 390.00, retW: 126.00),
            Case(name: "17e-26",      viewW: 694, sw: 844, sh: 390, globe: false, scaleRatio: 1.0,  os: 26, sideMargin: 4,  rowH: 82.0 / 3, rowGap: 8.0, bottomPad: 4.0, letW: 63.2, shiftW: 83.96, spaceW: 409.20, retW: 132.40),
            Case(name: "17e-27",      viewW: 694, sw: 844, sh: 390, globe: false, scaleRatio: 1.0,  os: 27, sideMargin: 4,  rowH: 32.0,     rowGap: 8.0, bottomPad: 2.0, letW: 63.2, shiftW: 83.96, spaceW: 409.20, retW: 132.40),
            Case(name: "17Pro-26",    viewW: 724, sw: 874, sh: 402, globe: false, scaleRatio: 1.0,  os: 26, sideMargin: 4,  rowH: 82.0 / 3, rowGap: 8.0, bottomPad: 4.0, letW: 66.2, shiftW: 87.86, spaceW: 427.20, retW: 138.40),
            Case(name: "17Pro-27",    viewW: 724, sw: 874, sh: 402, globe: false, scaleRatio: 1.0,  os: 27, sideMargin: 4,  rowH: 32.0,     rowGap: 8.0, bottomPad: 2.0, letW: 66.2, shiftW: 87.86, spaceW: 427.20, retW: 138.40),
            Case(name: "Air-26",      viewW: 678, sw: 912, sh: 420, globe: false, scaleRatio: 1.0,  os: 26, sideMargin: 4,  rowH: 82.0 / 3, rowGap: 8.0, bottomPad: 4.0, letW: 61.6, shiftW: 81.88, spaceW: 399.60, retW: 129.20),
            Case(name: "Air-27",      viewW: 678, sw: 912, sh: 420, globe: false, scaleRatio: 1.0,  os: 27, sideMargin: 4,  rowH: 32.0,     rowGap: 8.0, bottomPad: 2.0, letW: 61.6, shiftW: 81.88, spaceW: 399.60, retW: 129.20),
            Case(name: "17ProMax-26", viewW: 722, sw: 956, sh: 440, globe: false, scaleRatio: 1.0,  os: 26, sideMargin: 4,  rowH: 82.0 / 3, rowGap: 8.0, bottomPad: 4.0, letW: 66.0, shiftW: 87.60, spaceW: 426.00, retW: 138.00),
            Case(name: "17ProMax-27", viewW: 722, sw: 956, sh: 440, globe: false, scaleRatio: 1.0,  os: 27, sideMargin: 4,  rowH: 32.0,     rowGap: 8.0, bottomPad: 2.0, letW: 66.0, shiftW: 87.60, spaceW: 426.00, retW: 138.00),
        ]
        for c in cases {
            let env = KeyboardEnvironment(screenWidth: c.sw, screenHeight: c.sh, isCompact: true,
                                          showsGlobe: c.globe, displayScaleRatio: c.scaleRatio, osMajorVersion: c.os)
            let h = KeyboardMetrics.keyAreaHeight(width: c.viewW, environment: env)
            let m = KeyboardMetrics(width: c.viewW, height: h, environment: env)
            let placed = KeyboardLayout.keys(for: .letters, metrics: m, showsGlobe: c.globe)
            TestSupport.expect(abs(m.sideMargin - c.sideMargin) < 0.05, "\(c.name) sideMargin \(m.sideMargin)")
            TestSupport.expect(abs(m.rowHeight - c.rowH) < 0.05, "\(c.name) rowH \(m.rowHeight)")
            TestSupport.expect(abs(m.rowGap - c.rowGap) < 0.05, "\(c.name) rowGap \(m.rowGap)")
            TestSupport.expect(abs(m.bottomPadding - c.bottomPad) < 0.05, "\(c.name) bottomPad \(m.bottomPadding)")
            TestSupport.expect(abs(m.letterWidth - c.letW) < 0.05, "\(c.name) letW \(m.letterWidth)")
            TestSupport.expect(abs(key(.shift, in: placed).frame.width - c.shiftW) < 0.05, "\(c.name) shiftW")
            TestSupport.expect(abs(key(.space, in: placed).frame.width - c.spaceW) < 0.05, "\(c.name) spaceW")
            TestSupport.expect(abs(key(.returnKey, in: placed).frame.width - c.retW) < 0.05, "\(c.name) retW")
        }
    }

    /// Measured Apple iPhone Duo layouts across all four postures (folded portrait/landscape, unfolded
    /// portrait/landscape), including iOS's host horizontal inset and Duo's own key gaps and row-3 proportions.
    private static func testAppleExactDuoFoldedAndUnfolded() {
        struct Case {
            var name: String
            var viewW: Double, sw: Double, sh: Double, compact: Bool
            var sideMargin: Double, keyGap: Double, rowH: Double, rowGap: Double, bottomPad: Double
            var letW: Double, shiftW: Double, retW: Double
        }
        let cases: [Case] = [
            Case(name: "Duo-folded-port",   viewW: 453, sw: 466, sh: 678, compact: false, sideMargin: 0.0,  keyGap: 6,  rowH: 45.0,       rowGap: 11, bottomPad: 7, letW: 39.9, shiftW: 53.67, retW: 62.85),
            Case(name: "Duo-folded-land",   viewW: 528, sw: 678, sh: 466, compact: true,  sideMargin: 5.0,  keyGap: 7,  rowH: 100.0 / 3,  rowGap: 9,  bottomPad: 4, letW: 45.5, shiftW: 61.25, retW: 71.75),
            Case(name: "Duo-unfolded-port", viewW: 656, sw: 669, sh: 951, compact: false, sideMargin: 11.5, keyGap: 9,  rowH: 137.0 / 3,  rowGap: 14, bottomPad: 3, letW: 55.2, shiftW: 74.46, retW: 80.88),
            Case(name: "Duo-unfolded-land", viewW: 801, sw: 951, sh: 669, compact: false, sideMargin: 10.0, keyGap: 10, rowH: 116.0 / 3,  rowGap: 13, bottomPad: 4, letW: 69.1, shiftW: 92.83, retW: 100.74),
        ]
        for c in cases {
            let env = KeyboardEnvironment(screenWidth: c.sw, screenHeight: c.sh, isCompact: c.compact,
                                          showsGlobe: true, displayScaleRatio: 1.0, osMajorVersion: 27)
            let h = KeyboardMetrics.keyAreaHeight(width: c.viewW, environment: env)
            let m = KeyboardMetrics(width: c.viewW, height: h, environment: env)
            let placed = KeyboardLayout.keys(for: .letters, metrics: m, showsGlobe: true)
            TestSupport.expect(abs(m.sideMargin - c.sideMargin) < 0.05, "\(c.name) sideMargin \(m.sideMargin)")
            TestSupport.expectEqual(m.keyGap, c.keyGap)
            TestSupport.expect(abs(m.rowHeight - c.rowH) < 0.05, "\(c.name) rowH \(m.rowHeight)")
            TestSupport.expectEqual(m.rowGap, c.rowGap)
            TestSupport.expectEqual(m.bottomPadding, c.bottomPad)
            TestSupport.expect(abs(m.letterWidth - c.letW) < 0.05, "\(c.name) letW \(m.letterWidth)")
            TestSupport.expect(abs(key(.shift, in: placed).frame.width - c.shiftW) < 0.05, "\(c.name) shiftW")
            TestSupport.expect(abs(key(.returnKey, in: placed).frame.width - c.retW) < 0.05, "\(c.name) retW")
        }
        // Duo unfolded landscape must stay `.duoUnfoldedLandscape` even if `isCompact` is true.
        let compactUnfolded = KeyboardEnvironment(screenWidth: 951, screenHeight: 669, isCompact: true,
                                                  showsGlobe: true, displayScaleRatio: 1.0, osMajorVersion: 27)
        let cuH = KeyboardMetrics.keyAreaHeight(width: 801, environment: compactUnfolded)
        let cuM = KeyboardMetrics(width: 801, height: cuH, environment: compactUnfolded)
        TestSupport.expectEqual(cuM.form, .duoUnfoldedLandscape)
        TestSupport.expect(abs(cuM.rowHeight - 116.0 / 3) < 0.05, "compact unfolded rowH \(cuM.rowHeight)")
    }

    /// On the numbers and symbols layers, the five punctuation keys `.,?!'` span the exact `z..m` interval on
    /// portrait, landscape and iPhone Duo, just as on Apple's keyboard.
    private static func testAppleExactRow2NumbersAlignWithZToM() {
        let envs: [(Double, KeyboardEnvironment)] = [
            (402, KeyboardEnvironment(screenWidth: 402, screenHeight: 874, osMajorVersion: 27)),
            (724, KeyboardEnvironment(screenWidth: 874, screenHeight: 402, isCompact: true, osMajorVersion: 27)),
            (453, KeyboardEnvironment(screenWidth: 466, screenHeight: 678, showsGlobe: true, osMajorVersion: 27)),
            (801, KeyboardEnvironment(screenWidth: 951, screenHeight: 669, showsGlobe: true, osMajorVersion: 27)),
        ]
        for (w, env) in envs {
            let h = KeyboardMetrics.keyAreaHeight(width: w, environment: env)
            let m = KeyboardMetrics(width: w, height: h, environment: env)
            let letters = KeyboardLayout.keys(for: .letters, metrics: m, showsGlobe: env.showsGlobe)
            let numbers = KeyboardLayout.keys(for: .numbers, metrics: m, showsGlobe: env.showsGlobe)
            let z = key(.character("z"), in: letters), mm = key(.character("m"), in: letters)
            let dot = key(.character("."), in: numbers), apos = key(.character("'"), in: numbers)
            TestSupport.expect(abs(dot.frame.x - z.frame.x) < 1e-9, "dot x matches z at \(w)")
            TestSupport.expect(abs(apos.frame.maxX - mm.frame.maxX) < 1e-9, "apostrophe maxX matches m at \(w)")
        }
    }

    /// Measured Apple Home-button (SE 3) email, URL and web-search bottom rows in portrait and landscape, checking
    /// exact x positions and widths of Space, field keys and Return.
    private static func testAppleExactHomeButtonFieldRows() {
        let portEnv = KeyboardEnvironment(screenWidth: 375, screenHeight: 667, isCompact: false, showsGlobe: true, osMajorVersion: 27)
        let pm = KeyboardMetrics(width: 375, height: KeyboardMetrics.keyAreaHeight(width: 375, environment: portEnv), environment: portEnv)
        let pEmail = KeyboardLayout.keys(for: .letters, metrics: pm, showsGlobe: true, field: .email)
        TestSupport.expect(abs(key(.space, in: pEmail).frame.x - 98.5) < 0.05 && abs(key(.space, in: pEmail).frame.width - 86.0) < 0.05, "SE port email space")
        TestSupport.expect(abs(key(.character("@"), in: pEmail).frame.x - 190.5) < 0.05 && abs(key(.character("@"), in: pEmail).frame.width - 40.0) < 0.05, "SE port email @")
        TestSupport.expect(abs(key(.returnKey, in: pEmail).frame.x - 282.5) < 0.05 && abs(key(.returnKey, in: pEmail).frame.width - 86.0) < 0.05, "SE port email ret")
        let pWeb = KeyboardLayout.keys(for: .letters, metrics: pm, showsGlobe: true, field: .webSearch)
        TestSupport.expect(abs(key(.space, in: pWeb).frame.x - 135.3) < 0.25 && abs(key(.space, in: pWeb).frame.width - 132.0) < 0.25, "SE port web space")
        TestSupport.expect(abs(key(.returnKey, in: pWeb).frame.x - 310.1) < 0.25 && abs(key(.returnKey, in: pWeb).frame.width - 58.4) < 0.25, "SE port web ret")

        let landEnv = KeyboardEnvironment(screenWidth: 667, screenHeight: 375, isCompact: true, showsGlobe: true, osMajorVersion: 27)
        let lm = KeyboardMetrics(width: 667, height: KeyboardMetrics.keyAreaHeight(width: 667, environment: landEnv), environment: landEnv)
        let lEmail = KeyboardLayout.keys(for: .letters, metrics: lm, showsGlobe: true, field: .email)
        TestSupport.expect(abs(key(.space, in: lEmail).frame.x - 177.8) < 0.25 && abs(key(.space, in: lEmail).frame.width - 205.6) < 0.25, "SE land email space")
        TestSupport.expect(abs(key(.returnKey, in: lEmail).frame.x - 495.2) < 0.25 && abs(key(.returnKey, in: lEmail).frame.width - 99.8) < 0.25, "SE land email ret")
        let lWeb = KeyboardLayout.keys(for: .letters, metrics: lm, showsGlobe: true, field: .webSearch)
        TestSupport.expect(abs(key(.space, in: lWeb).frame.x - 220.1) < 0.25 && abs(key(.space, in: lWeb).frame.width - 258.6) < 0.25, "SE land web space")
        TestSupport.expect(abs(key(.returnKey, in: lWeb).frame.x - 526.9) < 0.25 && abs(key(.returnKey, in: lWeb).frame.width - 68.1) < 0.25, "SE land web ret")
    }

    /// iPad (full-width and floating) never matches iPhone Duo or drops sideMargin to 0; a Face ID iPhone with
    /// `showsGlobe == true` keeps Face ID metrics instead of SE metrics; mid-rotation swapped `screenWidth`/`screenHeight`
    /// never misclassifies margins or large-phone height.
    private static func testIPadAndFaceIDGlobeAndRotationTransients() {
        let ipadCases: [(String, Double, Double, Double)] = [
            ("iPad-mini-port", 744, 744, 1133),
            ("iPad-mini-land", 1133, 1133, 744),
            ("iPad-10-port", 820, 820, 1180),
            ("iPad-floating", 320, 820, 1180),
        ]
        for (name, viewW, sw, sh) in ipadCases {
            let env = KeyboardEnvironment(screenWidth: sw, screenHeight: sh, isCompact: false,
                                          showsGlobe: true, osMajorVersion: 27, isPhone: false)
            let h = KeyboardMetrics.keyAreaHeight(width: viewW, environment: env)
            let m = KeyboardMetrics(width: viewW, height: h, environment: env)
            TestSupport.expectEqual(m.form, .portrait)
            TestSupport.expectEqual(m.sideMargin, 6.5)
            TestSupport.expect(m.letterWidth > 1, "\(name) positive letterWidth")
        }

        // Face ID iPhone (402×874) with showsGlobe == true keeps Face ID portrait metrics (43 pt rows, not SE 42 pt).
        let faceIDGlobe = KeyboardEnvironment(screenWidth: 402, screenHeight: 874, isCompact: false,
                                              showsGlobe: true, osMajorVersion: 27, isPhone: true)
        let fgH = KeyboardMetrics.keyAreaHeight(width: 402, environment: faceIDGlobe)
        let fgM = KeyboardMetrics(width: 402, height: fgH, environment: faceIDGlobe)
        TestSupport.expect(abs(fgM.rowHeight - 43.0) < 0.05, "Face ID + globe keeps 43 pt rows, got \(fgM.rowHeight)")
        TestSupport.expectEqual(fgM.sideMargin, 6.5)

        // Mid-rotation transient: screen already landscape (874×402) while view is still portrait (402, isCompact false).
        let rotToLand = KeyboardEnvironment(screenWidth: 874, screenHeight: 402, isCompact: false,
                                            showsGlobe: false, osMajorVersion: 27, isPhone: true)
        let r1H = KeyboardMetrics.keyAreaHeight(width: 402, environment: rotToLand)
        let r1M = KeyboardMetrics(width: 402, height: r1H, environment: rotToLand)
        TestSupport.expectEqual(r1M.sideMargin, 6.5)
        TestSupport.expect(abs(r1M.rowHeight - 43.0) < 0.05, "transient portrait keeps regular Face ID height \(r1M.rowHeight)")

        // Reverse transient: screen still portrait (402×874) while compact landscape view is 724.
        let rotToPort = KeyboardEnvironment(screenWidth: 402, screenHeight: 874, isCompact: true,
                                            showsGlobe: false, osMajorVersion: 27, isPhone: true)
        let r2H = KeyboardMetrics.keyAreaHeight(width: 724, environment: rotToPort)
        let r2M = KeyboardMetrics(width: 724, height: r2H, environment: rotToPort)
        TestSupport.expect(abs(r2M.sideMargin - 4.0) < 0.05, "transient landscape keeps 4 pt margin, got \(r2M.sideMargin)")
    }

    /// `stopReachIntoKeys(metrics:)`, `startTapArea(metrics:)` and `candidateTapArea(metrics:)` track each form's
    /// actual top padding, row height and row gap, and the `compact:` overloads agree with default `keyAreaHeight`.
    private static func testReachIntoKeysMatchesActiveMetricsAcrossForms() {
        for compact in [false, true] {
            let w: Double = compact ? 874 : 402
            let env = KeyboardEnvironment(isCompact: compact)
            let m = KeyboardMetrics(width: w, height: KeyboardMetrics.keyAreaHeight(width: w, environment: env), environment: env)
            TestSupport.expectEqual(KeyboardMetrics.stopReachIntoKeys(compact: compact),
                                    KeyboardMetrics.stopReachIntoKeys(metrics: m))
            TestSupport.expectEqual(KeyboardMetrics.candidateReachIntoKeys(compact: compact),
                                    KeyboardMetrics.candidateReachIntoKeys(metrics: m))
        }

        let configs: [(String, Double, KeyboardEnvironment)] = [
            ("17Pro-port", 402, KeyboardEnvironment(screenWidth: 402, screenHeight: 874, osMajorVersion: 27)),
            ("17ProMax-port", 440, KeyboardEnvironment(screenWidth: 440, screenHeight: 956, osMajorVersion: 27)),
            ("17Pro-land-26", 724, KeyboardEnvironment(screenWidth: 874, screenHeight: 402, isCompact: true, osMajorVersion: 26)),
            ("17Pro-land-27", 724, KeyboardEnvironment(screenWidth: 874, screenHeight: 402, isCompact: true, osMajorVersion: 27)),
            ("Duo-folded-land", 528, KeyboardEnvironment(screenWidth: 678, screenHeight: 466, isCompact: true, showsGlobe: true, osMajorVersion: 27)),
            ("Duo-unfolded-port", 656, KeyboardEnvironment(screenWidth: 669, screenHeight: 951, isCompact: false, showsGlobe: true, osMajorVersion: 27)),
            ("Duo-unfolded-land", 801, KeyboardEnvironment(screenWidth: 951, screenHeight: 669, isCompact: false, showsGlobe: true, osMajorVersion: 27)),
        ]
        for (name, w, env) in configs {
            let h = KeyboardMetrics.keyAreaHeight(width: w, environment: env)
            let m = KeyboardMetrics(width: w, height: h, environment: env)
            let bar = env.isCompact ? KeyboardMetrics.compactBarHeight : KeyboardMetrics.barHeight
            let expectedStop = m.rowY(0) + m.rowHeight + m.rowGap / 2
            let stopReach = KeyboardMetrics.stopReachIntoKeys(metrics: m)
            TestSupport.expect(abs(stopReach - expectedStop) < 1e-9, "\(name) stopReach \(stopReach) != \(expectedStop)")
            let capsule = KeyRect(x: w - 100, y: 4, width: 92, height: 32)
            let startArea = KeyboardMetrics.startTapArea(capsule: capsule, barHeight: bar, compact: env.isCompact,
                                                         capturing: true, metrics: m)
            TestSupport.expect(abs(startArea.maxY - (bar + stopReach)) < 1e-9, "\(name) startArea maxY")
            let strip = KeyRect(x: 54, y: 4, width: 200, height: 30)
            let candArea = KeyboardMetrics.candidateTapArea(strip: strip, barHeight: bar, compact: env.isCompact, metrics: m)
            TestSupport.expect(abs(candArea.maxY - (bar + m.rowY(0))) < 1e-9, "\(name) candArea stops at rowY(0)")
        }
    }

    /// Property sweep across every supported form factor, OS version (26 and 27), field type and layer: every key
    /// stays inside bounds, no two keys overlap, and non-emoji bottom rows run contiguously from `sideMargin` to
    /// `width - sideMargin` separated by `keyGap`.
    private static func testAllFormsFieldsAndLayersStayInBoundsAndContiguous() {
        let envs: [(String, Double, KeyboardEnvironment)] = [
            ("SE3-p", 375, KeyboardEnvironment(screenWidth: 375, screenHeight: 667, showsGlobe: true)),
            ("SE3-l", 667, KeyboardEnvironment(screenWidth: 667, screenHeight: 375, isCompact: true, showsGlobe: true)),
            ("13mini-p", 375, KeyboardEnvironment(screenWidth: 375, screenHeight: 812, displayScaleRatio: 0.96)),
            ("13mini-l", 662, KeyboardEnvironment(screenWidth: 812, screenHeight: 375, isCompact: true, displayScaleRatio: 0.96)),
            ("17Pro-p", 402, KeyboardEnvironment(screenWidth: 402, screenHeight: 874)),
            ("17Pro-l", 724, KeyboardEnvironment(screenWidth: 874, screenHeight: 402, isCompact: true)),
            ("17ProMax-p", 440, KeyboardEnvironment(screenWidth: 440, screenHeight: 956)),
            ("17ProMax-l", 722, KeyboardEnvironment(screenWidth: 956, screenHeight: 440, isCompact: true)),
            ("Duo-fp", 453, KeyboardEnvironment(screenWidth: 466, screenHeight: 678, showsGlobe: true)),
            ("Duo-fl", 528, KeyboardEnvironment(screenWidth: 678, screenHeight: 466, isCompact: true, showsGlobe: true)),
            ("Duo-up", 656, KeyboardEnvironment(screenWidth: 669, screenHeight: 951, showsGlobe: true)),
            ("Duo-ul", 801, KeyboardEnvironment(screenWidth: 951, screenHeight: 669, showsGlobe: true)),
            ("iPad-p", 820, KeyboardEnvironment(screenWidth: 820, screenHeight: 1180, showsGlobe: true, isPhone: false)),
            ("iPad-float", 320, KeyboardEnvironment(screenWidth: 820, screenHeight: 1180, showsGlobe: true, isPhone: false)),
        ]
        for os in [26, 27] {
            for (name, w, base) in envs {
                var env = base
                env.osMajorVersion = os
                let h = KeyboardMetrics.keyAreaHeight(width: w, environment: env)
                let m = KeyboardMetrics(width: w, height: h, environment: env)
                for field in [KeyboardField.standard, .email, .url, .webSearch] {
                    for layer in [KeyboardLayer.letters, .numbers, .symbols, .emoji] {
                        let placed = KeyboardLayout.keys(for: layer, metrics: m, showsGlobe: env.showsGlobe, field: field)
                        for i in placed.indices {
                            let a = placed[i].frame
                            TestSupport.expect(a.width >= 1 && a.height >= 1, "\(name)-\(os) \(layer) \(field) tiny key")
                            TestSupport.expect(a.x >= -1e-9 && a.maxX <= w + 1e-9, "\(name)-\(os) \(layer) \(field) x bounds")
                            TestSupport.expect(a.y >= -1e-9 && a.maxY <= h + 1e-9, "\(name)-\(os) \(layer) \(field) y bounds")
                            for j in (i + 1) ..< placed.count {
                                let b = placed[j].frame
                                let overlaps = a.x < b.maxX - 1e-9 && b.x < a.maxX - 1e-9
                                    && a.y < b.maxY - 1e-9 && b.y < a.maxY - 1e-9
                                TestSupport.expect(!overlaps, "\(name)-\(os) \(layer) \(field) overlap \(placed[i].label)/\(placed[j].label)")
                            }
                        }
                        if layer != .emoji {
                            let row3 = placed.filter { abs($0.frame.y - m.rowY(3)) < 1e-9 }.sorted { $0.frame.x < $1.frame.x }
                            TestSupport.expect(!row3.isEmpty, "\(name)-\(os) \(layer) \(field) empty row3")
                            TestSupport.expect(abs(row3.first!.frame.x - m.sideMargin) < 1e-6, "\(name)-\(os) \(layer) \(field) row3 left")
                            TestSupport.expect(abs(row3.last!.frame.maxX - (w - m.sideMargin)) < 1e-6, "\(name)-\(os) \(layer) \(field) row3 right")
                            for i in 0 ..< (row3.count - 1) {
                                let gap = row3[i + 1].frame.x - row3[i].frame.maxX
                                TestSupport.expect(abs(gap - m.keyGap) < 1e-6, "\(name)-\(os) \(layer) \(field) row3 gap \(gap)")
                            }
                        }
                    }
                }
            }
        }
    }
}
