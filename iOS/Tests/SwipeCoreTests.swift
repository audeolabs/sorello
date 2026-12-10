import Foundation

/// The swipe decoding core against the reference implementation's fixtures (ARCHITECTURE.md,
/// "Swipe typing", Decoding pipeline). Every input is synthetic.
enum SwipeCoreTests {
    static var tests: [TestCase] {
        [
            ("resampleMatchesReference", testResampleMatchesReference),
            ("decodeMatchesReference", testDecodeMatchesReference),
            ("decodeWithoutFramesFindsNothing", testDecodeWithoutFramesFindsNothing),
            ("decodeRefusesAnInvalidConfig", testDecodeRefusesAnInvalidConfig),
            ("decodeSurvivesUnboundedSettings", testDecodeSurvivesUnboundedSettings),
            ("bundleRejectsOutOfRangeSettings", testBundleRejectsOutOfRangeSettings),
            ("bundleOutsideTheKeyboardIsFullyValidated", testBundleOutsideTheKeyboardIsFullyValidated),
            ("lexiconReadsADataSlice", testLexiconReadsADataSlice),
            ("lexiconRejectsHeaderAndSizeCorruption", testLexiconRejectsHeaderAndSizeCorruption),
            ("lexiconRejectsBadEdges", testLexiconRejectsBadEdges),
            ("lexiconRejectsBadWords", testLexiconRejectsBadWords),
            ("trustedLexiconDecodesAsAValidatedOne", testTrustedLexiconDecodesAsAValidatedOne),
            ("trustedLexiconStillChecksHeaderSizeAndTree", testTrustedLexiconStillChecksHeaderSizeAndTree),
            ("equalTotalsKeepTheSmallerKey", testEqualTotalsKeepTheSmallerKey),
            ("lexiconNumberedAnyWayDecodesTheSame", testLexiconNumberedAnyWayDecodesTheSame),
            ("frameMatchesTrainingLayout", testFrameMatchesTrainingLayout),
            ("frameNeedsEveryLetter", testFrameNeedsEveryLetter),
        ]
    }

    private static let tolerance = 1e-9

    private static var lexiconBytes: Data { Data(base64Encoded: SwipeFixtures.lexiconBase64)! }

    private static func close(_ a: Double, _ b: Double) -> Bool {
        a == b || abs(a - b) <= tolerance
    }

    // MARK: - Resample

    private static func testResampleMatchesReference() {
        TestSupport.expectEqual(SwipeResampler.points, 64)
        TestSupport.expect(!SwipeFixtures.resample.isEmpty, "no resample fixtures")
        for (index, fixture) in SwipeFixtures.resample.enumerated() {
            let out = SwipeResampler.resample(t: fixture.t, x: fixture.x, y: fixture.y)
            TestSupport.expectEqual(out.count, SwipeResampler.points * 2)
            TestSupport.expectEqual(fixture.expected.count, SwipeResampler.points * 2)
            for (k, (actual, expected)) in zip(out, fixture.expected).enumerated() {
                TestSupport.expect(close(actual, expected), "resample case \(index) value \(k): \(actual) != \(expected)")
            }
        }
    }

    // MARK: - Decode

    private static func config(_ fixture: SwipeFixtures.Decode) -> SwipeDecodeConfig {
        SwipeDecodeConfig(beam: fixture.beam, topK: fixture.topK, lengthPower: fixture.lengthPower,
                          freqWeight: fixture.freqWeight, lengthBonus: fixture.lengthBonus)
    }

    private static func expectReference(_ lexicon: SwipeLexicon, file: StaticString = #filePath, line: UInt = #line) {
        TestSupport.expectEqual(SwipeDecoder.columns, 27)
        TestSupport.expect(!SwipeFixtures.decode.isEmpty, "no decode fixtures")
        for (index, fixture) in SwipeFixtures.decode.enumerated() {
            TestSupport.expectEqual(fixture.logProbs.count, SwipeFixtures.frames * SwipeDecoder.columns)
            let out = SwipeDecoder.decode(logProbs: fixture.logProbs, frames: SwipeFixtures.frames, lexicon: lexicon,
                                          config: config(fixture))
            TestSupport.expect(out.map(\.word) == fixture.words,
                               "decode case \(index): \(out.map(\.word)) != \(fixture.words)", file: file, line: line)
            for (candidate, expected) in zip(out, fixture.scores) {
                TestSupport.expect(close(candidate.score, expected),
                                   "decode case \(index) \(candidate.word): \(candidate.score) != \(expected)",
                                   file: file, line: line)
            }
        }
    }

    private static func testDecodeMatchesReference() {
        expectReference(try! SwipeLexicon(data: lexiconBytes))
    }

    private static func testDecodeWithoutFramesFindsNothing() {
        let lexicon = try! SwipeLexicon(data: lexiconBytes)
        TestSupport.expectEqual(SwipeDecoder.decode(logProbs: [], frames: 0, lexicon: lexicon, config: SwipeDecodeConfig()),
                                [])
    }

    /// A beam or result count far past the lexicon's size neither traps nor changes the result.
    private static func testDecodeSurvivesUnboundedSettings() {
        let lexicon = try! SwipeLexicon(data: lexiconBytes)
        for fixture in SwipeFixtures.decode {
            var wide = config(fixture)
            wide.beam = 4096
            wide.topK = 4096
            var unbounded = wide
            unbounded.beam = .max
            unbounded.topK = .max
            let expected = SwipeDecoder.decode(logProbs: fixture.logProbs, frames: SwipeFixtures.frames, lexicon: lexicon,
                                               config: wide)
            TestSupport.expect(!expected.isEmpty, "a wide beam found nothing")
            TestSupport.expectEqual(SwipeDecoder.decode(logProbs: fixture.logProbs, frames: SwipeFixtures.frames,
                                                        lexicon: lexicon, config: unbounded), expected)
        }
    }

    private static func bundleManifest(beam: String = "32", topK: String = "5") -> Data {
        Data("""
        {"format": 1, "decode": {"beam": \(beam), "top_k": \(topK), "length_power": 0.0, "freq_weight": 0.02,
         "length_bonus": 0.0}, "files": {}}
        """.utf8)
    }

    /// `bundle.json` decode settings outside 1...1024 (beam) and 1...64 (top_k) reject the bundle.
    private static func testBundleRejectsOutOfRangeSettings() {
        for (beam, topK) in [("1", "1"), ("1024", "64"), ("32", "5")] {
            let config = try? SwipeBundleManifest.decodeConfig(from: bundleManifest(beam: beam, topK: topK))
            TestSupport.expectEqual(config, SwipeDecodeConfig(beam: Int(beam)!, topK: Int(topK)!))
        }
        let rejected = [("0", "5"), ("1025", "5"), ("\(Int.max)", "5"), ("-1", "5"),
                        ("32", "0"), ("32", "65"), ("32", "\(Int.max)")]
        for (beam, topK) in rejected {
            do {
                _ = try SwipeBundleManifest.decodeConfig(from: bundleManifest(beam: beam, topK: topK))
                TestSupport.expect(false, "beam \(beam), top_k \(topK) accepted")
            } catch {
                TestSupport.expectEqual(error as? SwipeEngineError, .invalidSettings)
            }
        }
        // A beam too large for an Int is not a number the manifest can hold.
        TestSupport.expect((try? SwipeBundleManifest.decodeConfig(from: bundleManifest(beam: "1e300"))) == nil,
                           "a huge beam accepted")
    }

    /// Only the keyboard extension's own bundle is trusted; a bundle in any other directory has every file checked.
    private static func testBundleOutsideTheKeyboardIsFullyValidated() {
        let directory = TestSupport.makeTemporaryDirectory()
        defer { try? FileManager.default.removeItem(at: directory) }
        try! bundleManifest().write(to: directory.appendingPathComponent("bundle.json"))
        TestSupport.expectEqual(SwipeBundle(directory: directory)?.validation, .full)
        TestSupport.expectEqual(SwipeBundle.decoded(at: directory)?.validation, .full)
    }

    private static func testDecodeRefusesAnInvalidConfig() {
        let lexicon = try! SwipeLexicon(data: lexiconBytes)
        let fixture = SwipeFixtures.decode[0]
        for bad in [SwipeDecodeConfig(beam: 0), SwipeDecodeConfig(topK: 0)] {
            TestSupport.expectEqual(SwipeDecoder.decode(logProbs: fixture.logProbs, frames: SwipeFixtures.frames,
                                                        lexicon: lexicon, config: bad), [])
        }
    }

    // MARK: - Lexicon

    /// A memory-mapped or sliced `Data` need not start at index 0.
    private static func testLexiconReadsADataSlice() {
        let padded = Data([0xEE, 0xEE, 0xEE]) + lexiconBytes + Data([0xEE])
        let slice = padded[3 ..< padded.count - 1]
        expectReference(try! SwipeLexicon(data: slice))
    }

    private struct Layout {
        let nodes: Int, edges: Int, words: Int, blob: Int
        var edgeStart: Int { 24 }
        var edgeLetter: Int { edgeStart + 4 * (nodes + 1) }
        var edgeChild: Int { edgeLetter + edges }
        var wordStart: Int { edgeChild + 4 * edges }
        var wordFreq: Int { wordStart + 4 * (nodes + 1) }
        var textStart: Int { wordFreq + words }
        var blobStart: Int { textStart + 4 * (words + 1) }

        init(_ data: Data) {
            nodes = Int(SwipeCoreTests.u32(data, 8))
            edges = Int(SwipeCoreTests.u32(data, 12))
            words = Int(SwipeCoreTests.u32(data, 16))
            blob = Int(SwipeCoreTests.u32(data, 20))
        }
    }

    private static func u32(_ data: Data, _ offset: Int) -> UInt32 {
        (0 ..< 4).reduce(UInt32(0)) { $0 | UInt32(data[data.startIndex + offset + $1]) << (8 * UInt32($1)) }
    }

    private static func setU32(_ data: inout Data, _ offset: Int, _ value: UInt32) {
        for k in 0 ..< 4 {
            data[data.startIndex + offset + k] = UInt8(truncatingIfNeeded: value >> (8 * UInt32(k)))
        }
    }

    private static func expectRejected(_ data: Data, _ expected: SwipeLexicon.FormatError, _ what: String,
                                       validation: LFBinaryFile.Validation = .full,
                                       file: StaticString = #filePath, line: UInt = #line) {
        do {
            _ = try SwipeLexicon(data: data, validation: validation)
            TestSupport.expect(false, "\(what): accepted", file: file, line: line)
        } catch let error as SwipeLexicon.FormatError {
            TestSupport.expect(error == expected, "\(what): \(error), expected \(expected)", file: file, line: line)
        } catch {
            TestSupport.expect(false, "\(what): unexpected error \(error)", file: file, line: line)
        }
    }

    private static func mutated(_ change: (inout Data, Layout) -> Void) -> Data {
        var data = lexiconBytes
        change(&data, Layout(data))
        return data
    }

    /// A valid lexicon loaded as `.trustedBundle` decodes every reference fixture as a validated one does.
    private static func testTrustedLexiconDecodesAsAValidatedOne() {
        let trusted = try! SwipeLexicon(data: lexiconBytes, validation: .trustedBundle)
        let full = try! SwipeLexicon(data: lexiconBytes)
        TestSupport.expectEqual([trusted.nodeCount, trusted.edgeCount, trusted.wordCount], [full.nodeCount, full.edgeCount, full.wordCount])
        expectReference(trusted)
        let padded = Data([0xEE, 0xEE, 0xEE]) + lexiconBytes + Data([0xEE])
        expectReference(try! SwipeLexicon(data: padded[3 ..< padded.count - 1], validation: .trustedBundle))
    }

    /// `.trustedBundle` checks the header, the length and the edges it walks to rank the keys; without a level the
    /// words are checked too.
    private static func testTrustedLexiconStillChecksHeaderSizeAndTree() {
        let good = lexiconBytes
        let layout = Layout(good)
        func trusted(_ data: Data, _ expected: SwipeLexicon.FormatError, _ what: String, line: UInt = #line) {
            expectRejected(data, expected, what, validation: .trustedBundle, line: line)
        }
        trusted(mutated { data, _ in data[0] = UInt8(ascii: "X") }, .badMagic, "bad magic")
        trusted(mutated { data, _ in setU32(&data, 4, 2) }, .unsupportedVersion, "version 2")
        trusted(good.prefix(20), .wrongSize, "truncated header")
        trusted(good.dropLast(), .wrongSize, "truncated blob")
        trusted(good + Data([0]), .wrongSize, "trailing byte")
        trusted(mutated { data, _ in setU32(&data, 8, 0) }, .wrongSize, "no root node")
        trusted(mutated { data, _ in setU32(&data, 12, .max) }, .wrongSize, "huge edge count")
        trusted(mutated { data, layout in setU32(&data, layout.edgeStart, 1) }, .badEdgeOffsets, "edges not starting at 0")
        trusted(mutated { data, layout in setU32(&data, layout.edgeStart + 4, u32(data, layout.edgeStart + 8) + 1) },
                .badEdgeOffsets, "decreasing edge offsets")
        trusted(mutated { data, layout in setU32(&data, layout.edgeChild, UInt32(layout.nodes)) }, .badChild, "child out of range")
        trusted(mutated { data, layout in setU32(&data, layout.edgeChild + 4, u32(data, layout.edgeChild)) }, .badChild,
                "node with two parents")
        trusted(mutated { data, layout in setU32(&data, layout.wordStart + 4 * layout.nodes, UInt32(layout.words + 1)) },
                .badWordOffsets, "last word offset past the word count")
        trusted(mutated { data, layout in setU32(&data, layout.textStart, 1) }, .badTextOffsets, "text not starting at 0")
        trusted(mutated { data, layout in setU32(&data, layout.textStart + 4 * layout.words, UInt32(layout.blob - 1)) },
                .badTextOffsets, "last text offset short of the blob")

        // The words are not read: invalid UTF-8 loads trusted and is refused by default.
        let badText = mutated { data, layout in data[layout.blobStart] = 0xFF }
        expectRejected(badText, .invalidUTF8, "invalid byte, default validation")
        TestSupport.expect((try? SwipeLexicon(data: badText, validation: .trustedBundle)) != nil, "trusted lexicon read its words")
        TestSupport.expectEqual(layout.blobStart + layout.blob, good.count)
    }

    private static func testLexiconRejectsHeaderAndSizeCorruption() {
        let good = lexiconBytes
        let layout = Layout(good)
        TestSupport.expectEqual(layout.blobStart + layout.blob, good.count)

        expectRejected(mutated { data, _ in data[0] = UInt8(ascii: "X") }, .badMagic, "bad magic")
        expectRejected(mutated { data, _ in setU32(&data, 4, 2) }, .unsupportedVersion, "version 2")
        expectRejected(mutated { data, _ in setU32(&data, 4, 0) }, .unsupportedVersion, "version 0")
        expectRejected(Data(), .wrongSize, "empty")
        expectRejected(good.prefix(3), .wrongSize, "shorter than the magic")
        expectRejected(good.prefix(20), .wrongSize, "truncated header")
        expectRejected(good.dropLast(), .wrongSize, "truncated blob")
        expectRejected(good.prefix(layout.wordStart), .wrongSize, "truncated tables")
        expectRejected(good + Data([0]), .wrongSize, "trailing byte")
        expectRejected(mutated { data, _ in setU32(&data, 8, 0) }, .wrongSize, "no root node")
        expectRejected(mutated { data, layout in setU32(&data, 20, UInt32(layout.blob + 1)) }, .wrongSize,
                       "blob size larger than the data")
        expectRejected(mutated { data, _ in setU32(&data, 12, .max) }, .wrongSize, "huge edge count")
        // The magic is checked before the size, and the size of the header before the version.
        expectRejected(Data("XFLX".utf8), .badMagic, "bad magic without a header")
        expectRejected(good.prefix(4), .wrongSize, "the magic alone")
        expectRejected(mutated { data, _ in setU32(&data, 4, 2) }.prefix(20), .wrongSize, "truncated header of version 2")
    }

    private static func testLexiconRejectsBadEdges() {
        // Edge offsets: the root's must start at 0, they never decrease, and the last is the edge count.
        expectRejected(mutated { data, layout in setU32(&data, layout.edgeStart, 1) }, .badEdgeOffsets,
                       "edges not starting at 0")
        expectRejected(mutated { data, layout in setU32(&data, layout.edgeStart + 4 * layout.nodes, UInt32(layout.edges - 1)) },
                       .badEdgeOffsets, "last edge offset short of the edge count")
        expectRejected(mutated { data, layout in
            setU32(&data, layout.edgeStart + 4, u32(data, layout.edgeStart + 8) + 1)
        }, .badEdgeOffsets, "decreasing edge offsets")

        // Letters: 'a'...'z', strictly ascending within a node. The root's edges are a, b, c, ...
        let good = lexiconBytes
        let layout = Layout(good)
        TestSupport.expect(good[layout.edgeLetter] == UInt8(ascii: "a") && good[layout.edgeLetter + 1] == UInt8(ascii: "b"),
                           "fixture root edges changed")
        expectRejected(mutated { data, layout in data.swapAt(layout.edgeLetter, layout.edgeLetter + 1) }, .badLetters,
                       "descending letters")
        expectRejected(mutated { data, layout in data[layout.edgeLetter + 1] = UInt8(ascii: "a") }, .badLetters,
                       "repeated letter")
        expectRejected(mutated { data, layout in data[layout.edgeLetter] = UInt8(ascii: "A") }, .badLetters,
                       "uppercase letter")
        expectRejected(mutated { data, layout in data[layout.edgeLetter] = UInt8(ascii: "'") }, .badLetters,
                       "apostrophe edge")

        // Children: in range, never the root, and the edges form a tree.
        expectRejected(mutated { data, layout in setU32(&data, layout.edgeChild, UInt32(layout.nodes)) }, .badChild,
                       "child out of range")
        expectRejected(mutated { data, layout in setU32(&data, layout.edgeChild, .max) }, .badChild, "child way out of range")
        expectRejected(mutated { data, layout in setU32(&data, layout.edgeChild, 0) }, .badChild, "edge back to the root")
        expectRejected(mutated { data, layout in setU32(&data, layout.edgeChild + 4, u32(data, layout.edgeChild)) },
                       .badChild, "node with two parents")
        // Node 1 ("a") pointing at itself, and node 1's first child pointing back at node 1: cycles.
        expectRejected(mutated { data, layout in
            let first = Int(u32(data, layout.edgeStart + 4))
            setU32(&data, layout.edgeChild + 4 * first, 1)
        }, .badChild, "cycle")
    }

    private static func testLexiconRejectsBadWords() {
        expectRejected(mutated { data, layout in setU32(&data, layout.wordStart, 1) }, .badWordOffsets,
                       "words not starting at 0")
        expectRejected(mutated { data, layout in setU32(&data, layout.wordStart + 4 * layout.nodes, UInt32(layout.words + 1)) },
                       .badWordOffsets, "last word offset past the word count")
        expectRejected(mutated { data, layout in
            // Every node from 1 on gets more words than there are.
            for node in 1 ..< layout.nodes { setU32(&data, layout.wordStart + 4 * node, UInt32(layout.words + 1)) }
        }, .badWordOffsets, "word offsets past the word count")

        expectRejected(mutated { data, layout in setU32(&data, layout.textStart, 1) }, .badTextOffsets,
                       "text not starting at 0")
        expectRejected(mutated { data, layout in setU32(&data, layout.textStart + 4, UInt32(layout.blob + 1)) },
                       .badTextOffsets, "text offset past the blob")
        expectRejected(mutated { data, layout in setU32(&data, layout.textStart + 4 * layout.words, UInt32(layout.blob - 1)) },
                       .badTextOffsets, "last text offset short of the blob")
        expectRejected(mutated { data, layout in setU32(&data, layout.textStart + 8, u32(data, layout.textStart + 4)) },
                       .badTextOffsets, "empty word")
        expectRejected(mutated { data, layout in
            setU32(&data, layout.textStart + 8, u32(data, layout.textStart + 4) - 1)
        }, .badTextOffsets, "decreasing text offsets")

        expectRejected(mutated { data, layout in data[layout.blobStart] = 0xFF }, .invalidUTF8, "invalid byte")
        expectRejected(mutated { data, layout in data[layout.blobStart] = 0xC3 }, .invalidUTF8, "truncated sequence")
        // Replaces the bytes of the first word of `bytes.count` bytes.
        func word(_ bytes: [UInt8]) -> Data {
            mutated { data, layout in
                for j in 0 ..< layout.words {
                    let start = Int(u32(data, layout.textStart + 4 * j)), end = Int(u32(data, layout.textStart + 4 * j + 4))
                    guard end - start == bytes.count else { continue }
                    for (k, byte) in bytes.enumerated() { data[layout.blobStart + start + k] = byte }
                    return
                }
                TestSupport.expect(false, "no fixture word of \(bytes.count) bytes")
            }
        }
        expectRejected(word([0xC0, 0xAF]), .invalidUTF8, "overlong encoding")
        expectRejected(word([0xE0, 0x80, 0xAF]), .invalidUTF8, "overlong three-byte encoding")
        expectRejected(word([0xED, 0xA0, 0x80]), .invalidUTF8, "surrogate")
        expectRejected(word([0xF4, 0x90, 0x80, 0x80]), .invalidUTF8, "past U+10FFFF")
        expectRejected(word([0x80, 0x61]), .invalidUTF8, "lone continuation byte")
        // Valid multi-byte words are accepted.
        _ = try! SwipeLexicon(data: word([0xC3, 0xA9]))
        _ = try! SwipeLexicon(data: word([0xE2, 0x80, 0x99]))
        _ = try! SwipeLexicon(data: word([0xF0, 0x9F, 0x98, 0x80]))
        expectRejected(mutated { data, layout in
            // A two-byte character split across the first two words.
            let end = Int(u32(data, layout.textStart + 4))
            data[layout.blobStart + end - 1] = 0xC3
            data[layout.blobStart + end] = 0xA9
        }, .invalidUTF8, "character split across words")
    }

    // MARK: - Ties and node numbering

    /// An LFLX lexicon of `words` (frequency 100 each) whose nodes other than the root are numbered in reverse of a
    /// depth-first walk (`reversed`) or in its order: any numbering of a tree is valid.
    private static func swipeLexicon(_ words: [String], reversed: Bool) -> Data {
        // The trie: children by letter, in letter order.
        var children: [[UInt8: Int]] = [[:]]
        var wordsAt: [[String]] = [[]]
        for word in words {
            var node = 0
            for byte in word.utf8 {
                if let child = children[node][byte] {
                    node = child
                } else {
                    children.append([:])
                    wordsAt.append([])
                    children[node][byte] = children.count - 1
                    node = children.count - 1
                }
            }
            wordsAt[node].append(word)
        }
        var order: [Int] = []
        func walk(_ node: Int) {
            order.append(node)
            for byte in children[node].keys.sorted() { walk(children[node][byte]!) }
        }
        walk(0)
        let n = order.count
        var id = [Int](repeating: 0, count: n)
        for (position, node) in order.enumerated() where position > 0 { id[node] = reversed ? n - position : position }
        let byID = (0 ..< n).map { want in order.first { id[$0] == want }! }
        var edgeStart: [UInt32] = [0], letters: [UInt8] = [], childIDs: [UInt32] = []
        var wordStart: [UInt32] = [0], freqs: [UInt8] = [], textStart: [UInt32] = [0], blob: [UInt8] = []
        for node in byID {
            for byte in children[node].keys.sorted() {
                letters.append(byte)
                childIDs.append(UInt32(id[children[node][byte]!]))
            }
            edgeStart.append(UInt32(letters.count))
            for word in wordsAt[node] {
                freqs.append(100)
                blob += Array(word.utf8)
                textStart.append(UInt32(blob.count))
            }
            wordStart.append(UInt32(freqs.count))
        }
        var data = Data("LFLX".utf8)
        func u32(_ value: UInt32) { withUnsafeBytes(of: value.littleEndian) { data.append(contentsOf: $0) } }
        for value in [1, n, letters.count, freqs.count, blob.count] { u32(UInt32(value)) }
        edgeStart.forEach(u32)
        data.append(contentsOf: letters)
        childIDs.forEach(u32)
        wordStart.forEach(u32)
        data.append(contentsOf: freqs)
        textStart.forEach(u32)
        data.append(contentsOf: blob)
        return data
    }

    private static func uniformFrames(_ frames: Int) -> [Double] {
        [Double](repeating: log(1.0 / 27), count: frames * SwipeDecoder.columns)
    }

    private static func decodeWords(_ words: [String], frames: Int, beam: Int, reversed: Bool,
                                    validation: LFBinaryFile.Validation) -> [String] {
        let lexicon = try! SwipeLexicon(data: swipeLexicon(words, reversed: reversed), validation: validation)
        return SwipeDecoder.decode(logProbs: uniformFrames(frames), frames: frames, lexicon: lexicon,
                                   config: SwipeDecodeConfig(beam: beam, topK: 5)).map(\.word)
    }

    /// Uniform frames tie every prefix of a frame's step to the bit; the beam keeps the smaller keys (a key before its
    /// extensions), whatever the nodes' numbers. One frame: "", "a" and "b" tie, so a beam of 2 keeps "" and "a". Two
    /// frames, a beam of 2: "a" leads, then "", "ab" and "b" tie and "" stays, so no word. A beam of 3: "a" and "b" tie
    /// first, then "" and "ab", and "" stays, so "b" alone.
    private static func testEqualTotalsKeepTheSmallerKey() {
        for validation in [LFBinaryFile.Validation.full, .trustedBundle] {
            for reversed in [true, false] {
                TestSupport.expectEqual(decodeWords(["a", "b"], frames: 1, beam: 2, reversed: reversed, validation: validation), ["a"])
                TestSupport.expectEqual(decodeWords(["b", "ab"], frames: 2, beam: 3, reversed: reversed, validation: validation),
                                        ["b"])
                TestSupport.expectEqual(decodeWords(["b", "ab"], frames: 2, beam: 2, reversed: reversed, validation: validation), [])
            }
        }
    }

    /// A lexicon decodes the same whichever way its nodes are numbered: the decoder reads keys, not node numbers.
    private static func testLexiconNumberedAnyWayDecodesTheSame() {
        let words = ["the", "then", "they", "hello", "help", "held", "a", "an", "and", "ant", "b", "be", "bee", "zoo"]
        for frames in 1 ... 4 {
            for beam in [1, 2, 3, 5, 64] {
                TestSupport.expectEqual(decodeWords(words, frames: frames, beam: beam, reversed: true, validation: .full),
                                        decodeWords(words, frames: frames, beam: beam, reversed: false, validation: .trustedBundle))
            }
        }
    }

    // MARK: - Frame

    private static func centers(_ frame: SwipeFrame) -> [Character: (x: Double, y: Double)] {
        let letters = Array("abcdefghijklmnopqrstuvwxyz")
        let values = frame.letterCenters
        TestSupport.expectEqual(values.count, 52)
        var out: [Character: (x: Double, y: Double)] = [:]
        for (index, letter) in letters.enumerated() { out[letter] = (values[2 * index], values[2 * index + 1]) }
        return out
    }

    private static func testFrameMatchesTrainingLayout() {
        let metrics = KeyboardMetrics(width: 402, height: 216)
        let keys = KeyboardLayout.keys(for: .letters, metrics: metrics, showsGlobe: false)
        guard let frame = SwipeFrame(keys: keys) else {
            TestSupport.expect(false, "no frame for the letters layer")
            return
        }
        let c = centers(frame)
        func near(_ value: Double, _ expected: Double, _ what: String, _ tolerance: Double = 1e-6) {
            TestSupport.expect(abs(value - expected) <= tolerance, "\(what): \(value), expected \(expected)")
        }
        near(c["q"]!.x, 0.05, "q x", 1e-9)
        near(c["p"]!.x, 0.95, "p x", 1e-9)
        near(c["a"]!.x, 0.10, "a x", 1e-3)
        near(c["z"]!.x, 0.20, "z x", 1e-3)

        // The top row's center sits half a row pitch below y = 0, and the rows are one pitch apart,
        // in units of the frame width (54-point pitch, 395-point frame width on Apple's 402-point layout).
        let pitch = metrics.rowHeight + metrics.rowGap
        let width = 395.0
        near(c["q"]!.y, 0.5 * pitch / width, "top row y")
        near(c["a"]!.y, 1.5 * pitch / width, "middle row y")
        near(c["z"]!.y, 2.5 * pitch / width, "bottom row y")
        near(c["a"]!.y / c["q"]!.y, 3, "middle row / top row")
        near(c["m"]!.y / c["p"]!.y, 5, "bottom row / top row")

        // normalize is the same map: the frame origin and the top row's centers.
        let origin = frame.normalize(x: 3.5, y: 2.5)
        near(origin.x, 0, "origin x")
        near(origin.y, 0, "origin y")
        let right = frame.normalize(x: 398.5, y: 2.5 + 395)
        near(right.x, 1, "frame right edge")
        near(right.y, 1, "one frame width down")
        guard let q = keys.first(where: { $0.action == .character("q") }) else { return }
        let qn = frame.normalize(x: q.frame.midX, y: q.frame.midY)
        near(qn.x, c["q"]!.x, "normalize q x", 1e-12)
        near(qn.y, c["q"]!.y, "normalize q y", 1e-12)
    }

    private static func testFrameNeedsEveryLetter() {
        let metrics = KeyboardMetrics(width: 402, height: 216)
        TestSupport.expect(SwipeFrame(keys: KeyboardLayout.keys(for: .numbers, metrics: metrics, showsGlobe: false)) == nil,
                           "numbers layer has a frame")
        TestSupport.expect(SwipeFrame(keys: KeyboardLayout.keys(for: .symbols, metrics: metrics, showsGlobe: false)) == nil,
                           "symbols layer has a frame")
        TestSupport.expect(SwipeFrame(keys: []) == nil, "no keys has a frame")
        let letters = KeyboardLayout.keys(for: .letters, metrics: metrics, showsGlobe: true)
        TestSupport.expect(SwipeFrame(keys: letters) != nil, "letters layer with a globe has no frame")
        TestSupport.expect(SwipeFrame(keys: letters.filter { $0.action != .character("j") }) == nil,
                           "letters without j have a frame")
        // Letters are stored lowercase; an uppercase caption key is not the letter.
        let upper = letters.map { key -> PlacedKey in
            var key = key
            if key.action == .character("k") { key.action = .character("K") }
            return key
        }
        TestSupport.expect(SwipeFrame(keys: upper) == nil, "uppercase K counts as k")
    }
}
