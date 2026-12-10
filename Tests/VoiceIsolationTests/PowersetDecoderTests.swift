import Foundation
import Testing
@testable import VoiceIsolation

/// Decoding `pyannote-segmentation-3.0`'s seven powerset classes into speakers, solo turns and overlap.
@Suite struct PowersetDecoderTests {
    let shift = PowersetDecoder.frameShift

    static func frames(_ label: Int, _ count: Int) -> [Int] { [Int](repeating: label, count: count) }
    static func seconds(_ frames: Int) -> Double { Double(frames * PowersetDecoder.frameShift) / 16_000 }

    func decode(_ classes: [Int]) -> SegmentationResult {
        PowersetDecoder.decodeWindow(logProbs: powersetLogProbs(classes), frameCount: classes.count,
                                     sampleCount: classes.count * shift)
    }

    @Test func constantsMatchTheSegmentationModel() {
        #expect(PowersetDecoder.frameShift == 270)
        #expect(PowersetDecoder.windowSamples == 160_000)
        #expect(PowersetDecoder.windowFrames == 589)
        #expect(PowersetDecoder.hopSamples == 80_000)
        #expect(PowersetDecoder.activeSpeakers == [
            [false, false, false], [true, false, false], [false, true, false], [false, false, true],
            [true, true, false], [true, false, true], [false, true, true],
        ])
    }

    @Test func overlapClassesCountForBothSpeakersButNotAsSolo() {
        // s0 alone, then s0 + s1 (class 4), then s1 alone, then silence.
        let result = decode(Self.frames(1, 100) + Self.frames(4, 50) + Self.frames(2, 100) + Self.frames(0, 20))
        #expect(result.speakers.map(\.id) == [0, 1])
        #expect(result.speakers[0].allSpans == [SpeechSpan(start: 0, end: 40_500)])
        #expect(result.speakers[0].soloSpans == [SpeechSpan(start: 0, end: 27_000)])
        #expect(result.speakers[0].allSeconds == 2.53125)
        #expect(result.speakers[0].soloSeconds == 1.6875)
        #expect(result.speakers[1].soloSpans == [SpeechSpan(start: 40_500, end: 67_500)])
        #expect(result.overlapSpans == [SpeechSpan(start: 27_000, end: 40_500)])
        #expect(result.overlapSeconds == 0.84375)
        #expect(result.speechSeconds == 4.21875)
    }

    @Test func everyPairClassMapsToItsSpeakers() {
        let result = decode(Self.frames(5, 30) + Self.frames(6, 30) + Self.frames(3, 30))
        #expect(result.speakers.map(\.allSpans) == [
            [SpeechSpan(start: 0, end: 30 * shift)], [SpeechSpan(start: 30 * shift, end: 60 * shift)],
            [SpeechSpan(start: 0, end: 90 * shift)],
        ])
        #expect(result.speakers[2].soloSpans == [SpeechSpan(start: 60 * shift, end: 90 * shift)])
        #expect(result.overlapSpans == [SpeechSpan(start: 0, end: 60 * shift)])
    }

    @Test func speakersUnderAQuarterSecondAreDropped() {
        // 14 frames is 0.236 s; 15 frames is 0.253 s.
        let result = decode(Self.frames(1, 60) + Self.frames(0, 20) + Self.frames(2, 14) + Self.frames(0, 20)
                            + Self.frames(3, 15))
        #expect(result.speakers.map(\.id) == [0, 2])
    }

    @Test func overlapSpansNeedTenFramesAndMergeAcrossThirtySix() {
        let blip = decode(Self.frames(1, 50) + Self.frames(4, 9) + Self.frames(1, 50))
        #expect(blip.overlapSpans.isEmpty)
        #expect(blip.overlapSeconds == Self.seconds(9))
        let merged = decode(Self.frames(4, 10) + Self.frames(1, 36) + Self.frames(4, 10) + Self.frames(1, 37)
                            + Self.frames(4, 10))
        #expect(merged.overlapSpans == [SpeechSpan(start: 0, end: 56 * shift),
                                        SpeechSpan(start: 93 * shift, end: 103 * shift)])
    }

    @Test func turnsDropRunsUnderSixFramesBeforeMergingGapsOfFourteen() {
        var mask = [Bool](repeating: false, count: 200)
        for index in 0..<5 { mask[index] = true }
        for index in 10..<20 { mask[index] = true }
        for index in 34..<44 { mask[index] = true }
        for index in 59..<69 { mask[index] = true }
        let spans = PowersetDecoder.framesToSpans(mask: mask, totalSamples: 200 * shift, minFrames: 6,
                                                  mergeGapFrames: 14)
        #expect(spans == [SpeechSpan(start: 10 * shift, end: 44 * shift),
                          SpeechSpan(start: 59 * shift, end: 69 * shift)])
        #expect(PowersetDecoder.framesToSpans(mask: [Bool](repeating: true, count: 10), totalSamples: 2_000,
                                              minFrames: 6, mergeGapFrames: 14) == [SpeechSpan(start: 0, end: 2_000)])
    }

    @Test func framesWithoutLogProbabilitiesAreSilence() {
        let result = PowersetDecoder.decodeWindow(logProbs: powersetLogProbs(Self.frames(1, 20)), frameCount: 40,
                                                  sampleCount: 40 * shift)
        #expect(result.frameCount == 40)
        #expect(result.speechSeconds == Self.seconds(20))
        #expect(PowersetDecoder.decodeWindow(logProbs: [], frameCount: 0, sampleCount: 0).speakers.isEmpty)
    }

    @Test func validFramesCoverTheWindowsAudioOnly() {
        #expect(PowersetDecoder.validFrames(windowStart: 0, sampleCount: 240_000) == 589)
        #expect(PowersetDecoder.validFrames(windowStart: 80_000, sampleCount: 240_000) == 589)
        #expect(PowersetDecoder.validFrames(windowStart: 80_000, sampleCount: 100_000) == 75)
    }

    @Test func longRecordingsStitchOnePersonAcrossWindows() {
        // Windows at 0 and 80 000 samples (frame 296). One person speaks over global frames 300..<500: window 0
        // calls them s0, window 1 calls them s2. Another speaks over 696..<796, heard by window 1 alone as s0.
        var first = Self.frames(0, 589)
        for frame in 300..<500 { first[frame] = 1 }
        var second = Self.frames(0, 589)
        for frame in 4..<204 { second[frame] = 3 }
        for frame in 400..<500 { second[frame] = 1 }
        let result = PowersetDecoder.decodeMultiWindow(
            windows: [(0, 589, powersetLogProbs(first)), (80_000, 589, powersetLogProbs(second))],
            totalSamples: 240_000)
        #expect(result.frameCount == 889)
        #expect(result.speakers.map(\.allSpans) == [[SpeechSpan(start: 300 * shift, end: 500 * shift)],
                                                    [SpeechSpan(start: 696 * shift, end: 796 * shift)]])
        #expect(result.speechSeconds == Self.seconds(300))
    }

    @Test func stitchingNeedsFifteenSharedFrames() {
        var first = Self.frames(0, 589)
        for frame in 500..<589 { first[frame] = 1 }
        var second = Self.frames(0, 589)
        for frame in (575 - 296)..<(700 - 296) { second[frame] = 1 }
        let result = PowersetDecoder.decodeMultiWindow(
            windows: [(0, 589, powersetLogProbs(first)), (80_000, 589, powersetLogProbs(second))],
            totalSamples: 240_000)
        #expect(result.speakers.count == 2)
    }

    @Test func aContestedTrackGoesToItsBestMatch() {
        // Window 0 hears A over global frames 300..<500 (as s0) and B over 520..<589 (as s1). Window 1, at frame
        // 296, calls A's speaker s1 (300..<500, plus 520..<540 under B) and hears someone new, s0, over 400..<500.
        // s1 is A's best match (IoU 0.91) and s0 a worse one (0.5): A goes to s1, so s1 does not take B (0.07) and
        // s0 starts a track of its own. Joining in speaker order would give A to s0 and A's own speaker to B.
        var first = Self.frames(0, 589)
        for frame in 300..<500 { first[frame] = 1 }
        for frame in 520..<589 { first[frame] = 2 }
        var second = Self.frames(0, 589)
        for frame in (300 - 296)..<(400 - 296) { second[frame] = 2 }
        for frame in (400 - 296)..<(500 - 296) { second[frame] = 4 }
        for frame in (520 - 296)..<(540 - 296) { second[frame] = 2 }
        let result = PowersetDecoder.decodeMultiWindow(
            windows: [(0, 589, powersetLogProbs(first)), (80_000, 589, powersetLogProbs(second))],
            totalSamples: 240_000)
        #expect(result.speakers.map(\.allSpans) == [
            [SpeechSpan(start: 300 * shift, end: 500 * shift), SpeechSpan(start: 520 * shift, end: 540 * shift)],
            [SpeechSpan(start: 520 * shift, end: 589 * shift)],
            [SpeechSpan(start: 400 * shift, end: 500 * shift)],
        ])
    }

    @Test func overlapIsVotedAcrossWindows() {
        // Window 0 hears overlap over 400..<440; window 1 hears one voice there. Half the votes reach 0.45.
        var first = Self.frames(0, 589)
        for frame in 350..<400 { first[frame] = 1 }
        for frame in 400..<440 { first[frame] = 4 }
        var second = Self.frames(0, 589)
        for frame in (350 - 296)..<(440 - 296) { second[frame] = 1 }
        let result = PowersetDecoder.decodeMultiWindow(
            windows: [(0, 589, powersetLogProbs(first)), (80_000, 589, powersetLogProbs(second))],
            totalSamples: 240_000)
        #expect(result.overlapSpans == [SpeechSpan(start: 400 * shift, end: 440 * shift)])
        #expect(result.speechSeconds == Self.seconds(90))
        #expect(result.speakers.count == 2)
        #expect(result.speakers[0].soloSpans == [SpeechSpan(start: 350 * shift, end: 400 * shift)])
    }

    @Test func masksPadAndRampWithAHalfCosineAndMergeTouchingSpans() {
        let mask = VoiceMath.mask(sampleCount: 16_000, spans: [SpeechSpan(start: 4_000, end: 6_000)], pad: 0.01,
                                  fade: 0.005)
        // Padded to 3 840..<6 160, with 80-sample ramps inside both ends.
        #expect(mask[3_839] == 0)
        #expect(abs(mask[3_880] - 0.5) < 1e-5)
        #expect(mask[3_920] == 1 && mask[5_000] == 1)
        #expect(abs(mask[6_119] - 0.5) < 1e-5)
        #expect(mask[6_160] == 0)
        let merged = VoiceMath.mask(sampleCount: 1_000,
                                    spans: [SpeechSpan(start: 250, end: 400), SpeechSpan(start: 100, end: 200)],
                                    pad: 0.005, fade: 0.001)
        #expect(merged[19] == 0)
        #expect((36..<464).allSatisfy { merged[$0] == 1 })
        #expect(merged[480] == 0)
    }
}
