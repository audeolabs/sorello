import Foundation
import MeetingTranscription
import Testing

/// `TurnDetector` with synthetic signals (ARCHITECTURE.md, section 15, "Turns"). Silence is zeros or noise around
/// −60 dB, speech a tone or noise around −20 dB. A turn's expected audio is given as the span of the signal it is.
@Suite("Turn detector")
struct TurnDetectorTests {
    // MARK: Beginning and ending

    @Test func aTurnBeginsAtItsFirstSpeechAndEndsAfterAPause() {
        var signal = Signal()
        signal.silence(1)
        signal.tone(2)
        signal.silence(2)
        expectEvents(detect(signal), [.began(1), .ended(start: 1, from: 0.7, to: 3.3)], in: signal)
    }

    @Test func aTurnIsReportedOnceConfirmedAndEndedOnceThePauseIsHeard() {
        var signal = Signal()
        signal.silence(1)
        signal.tone(1)
        signal.silence(2)
        var detector = TurnDetector()
        var heard = 0.0
        func hear(to time: Double) -> [TurnEvent] {
            defer { heard = time }
            return detector.append(signal.span(heard, time), at: heard)
        }
        #expect(hear(to: 1.19).isEmpty, "0.19 s of speech is not yet a turn")
        expectEvents(hear(to: 1.2), [.began(1)], in: signal)
        #expect(hear(to: 2.79).isEmpty, "0.79 s of silence does not end it")
        expectEvents(hear(to: 2.8), [.ended(start: 1, from: 0.7, to: 2.3)], in: signal)
        #expect(hear(to: 4).isEmpty)
    }

    @Test func aClickTooShortIsNothing() {
        var signal = Signal()
        signal.silence(1)
        signal.tone(0.15)
        signal.silence(2)
        #expect(detect(signal, finishing: true).isEmpty)
        var longer = Signal()
        longer.silence(1)
        longer.tone(0.25)
        longer.silence(2)
        expectEvents(detect(longer), [.began(1), .ended(start: 1, from: 0.7, to: 1.55)], in: longer)
    }

    @Test func shortSoundsApartDoNotAddUp() {
        var signal = Signal()
        signal.silence(1)
        signal.tone(0.15)
        signal.silence(0.35)
        signal.tone(0.15)
        signal.silence(2)
        #expect(detect(signal, finishing: true).isEmpty)
    }

    @Test func speechBrokenByShortGapsAddsUpToATurn() {
        var signal = Signal()
        signal.silence(1)
        signal.tone(0.1)
        signal.silence(0.2)
        signal.tone(0.15)
        signal.silence(2)
        expectEvents(detect(signal), [.began(1), .ended(start: 1, from: 0.7, to: 1.75)], in: signal)
    }

    @Test func aPauseShorterThanEightTenthsOfASecondDoesNotEndTheTurn() {
        var signal = Signal()
        signal.silence(1)
        signal.tone(1)
        signal.silence(0.7)
        signal.tone(1)
        signal.silence(2)
        expectEvents(detect(signal), [.began(1), .ended(start: 1, from: 0.7, to: 4)], in: signal)
    }

    @Test func aLongerPauseMakesTwoTurns() {
        var signal = Signal()
        signal.silence(1)
        signal.tone(1)
        signal.silence(0.9)
        signal.tone(1)
        signal.silence(2)
        expectEvents(detect(signal), [.began(1), .ended(start: 1, from: 0.7, to: 2.3),
                                      .began(2.9), .ended(start: 2.9, from: 2.6, to: 4.2)], in: signal)
    }

    // MARK: Long turns

    @Test func afterTwentySecondsABreathEndsTheTurn() {
        var signal = Signal()
        signal.silence(1)
        signal.tone(9)
        signal.silence(0.4)  // at 10 s: too early to end it
        signal.tone(11.6)
        signal.silence(0.4)  // at 22 s: ends it after 0.3 s
        signal.tone(1.6)
        signal.silence(2)
        // The next turn's margin before is only what the last turn did not take.
        expectEvents(detect(signal), [.began(1), .ended(start: 1, from: 0.7, to: 22.3),
                                      .began(22.4), .ended(start: 22.4, from: 22.3, to: 24.3)], in: signal)
    }

    @Test func atThirtySecondsTheTurnIsCutAndTheNextBeginsAtOnce() {
        var signal = Signal()
        signal.silence(1)
        signal.tone(39)
        signal.silence(2)
        // The two turns' audio meets at the cut: no sample is in both, and none is lost.
        expectEvents(detect(signal), [.began(1), .ended(start: 1, from: 0.7, to: 31),
                                      .began(31), .ended(start: 31, from: 31, to: 40.3)], in: signal)
    }

    // MARK: Margins

    @Test func theMarginBeforeStopsAtTheStartOfTheAudio() {
        var signal = Signal()
        signal.silence(0.1)
        signal.tone(1)
        signal.silence(2)
        expectEvents(detect(signal), [.began(0.1), .ended(start: 0.1, from: 0, to: 1.4)], in: signal)
    }

    @Test func theAudioBeginsAtTheFirstChunksTime() {
        var signal = Signal()
        signal.silence(0.1)
        signal.tone(1)
        signal.silence(2)
        var detector = TurnDetector()
        #expect(detector.advance(to: 3).isEmpty, "before any audio, advance does nothing")
        // Nothing comes before 5 s, so the margin before the turn stops there.
        expectEvents(detector.append(signal.samples, at: 5), [.began(5.1), .ended(start: 5.1, from: 0, to: 1.4)],
                     in: signal)
    }

    @Test func theMarginAfterStopsAtTheEndOfTheAudio() {
        var signal = Signal()
        signal.silence(1)
        signal.tone(1)
        signal.silence(0.1)
        expectEvents(detect(signal, finishing: true), [.began(1), .ended(start: 1, from: 0.7, to: 2.1)], in: signal)
    }

    // MARK: Time

    @Test func aGapOfMoreThanThreeTenthsOfASecondIsSilence() {
        var first = Signal()
        first.silence(1)
        first.tone(0.5)
        var second = Signal()
        second.tone(0.5)
        second.silence(2)
        var detector = TurnDetector()
        let events = detector.append(first.samples, at: 0) + detector.append(second.samples, at: 1.9)
        var heard = first
        heard.silence(0.4)
        heard.append(second)
        expectEvents(events, [.began(1), .ended(start: 1, from: 0.7, to: 2.7)], in: heard)
    }

    @Test func aGapLongEnoughEndsTheTurnWithSilenceAsItsMargin() {
        var first = Signal()
        first.silence(1)
        first.tone(1)
        var detector = TurnDetector()
        let events = detector.append(first.samples, at: 0) + detector.append([Float](repeating: 0, count: 1600), at: 4)
        var heard = first
        heard.silence(2.1)
        expectEvents(events, [.began(1), .ended(start: 1, from: 0.7, to: 2.3)], in: heard)
    }

    @Test func aGapOfADayCostsNoMoreThanASecondOfSilence() {
        var first = Signal()
        first.silence(1)
        first.tone(1)
        var second = Signal()
        second.tone(1)
        second.silence(2)
        let day = 86_400.0
        // What is heard: the first chunk, one second of the gap, the second chunk.
        var heard = first
        heard.silence(1)
        heard.append(second)

        var short = TurnDetector()
        let shortGap = short.append(first.samples, at: 0) + short.append(second.samples, at: 4)
        var long = TurnDetector()
        let longGap = long.append(first.samples, at: 0) + long.append(second.samples, at: 2 + day)
        expectEvents(longGap, [.began(1), .ended(start: 1, from: 0.7, to: 2.3),
                               .began(2 + day), .ended(start: 2 + day, from: 2.7, to: 4.3)], in: heard)
        let sameEnd = Array(shortGap.prefix(2)) == Array(longGap.prefix(2))
        #expect(sameEnd, "the turn in progress ends as a 2 s gap ends it")

        var stepped = TurnDetector()
        var steps = stepped.append(first.samples, at: 0)
        for hour in 1...24 { steps += stepped.advance(to: 2 + Double(hour) * 3600) }
        steps += stepped.append(second.samples, at: 2 + day)
        let same = steps == longGap
        #expect(same, "advanced in steps: \(describe(steps))")
    }

    @Test(arguments: [1.3, 1.5, 1.75])
    func aChunkThatStartsSoonEnoughContinuesTheAudio(time: Double) {
        var first = Signal()
        first.silence(1)
        first.tone(0.5)
        var second = Signal()
        second.tone(0.5)
        second.silence(2)
        var detector = TurnDetector()
        let events = detector.append(first.samples, at: 0) + detector.append(second.samples, at: time)
        var heard = first
        heard.append(second)
        expectEvents(events, [.began(1), .ended(start: 1, from: 0.7, to: 2.3)], in: heard)
    }

    @Test func advanceIsSilenceUpToThatTime() {
        var first = Signal()
        first.silence(1)
        first.tone(1)
        var second = Signal()
        second.tone(1)
        second.silence(2)
        var detector = TurnDetector()
        var heard = first
        heard.silence(0.8)
        heard.append(second)

        expectEvents(detector.append(first.samples, at: 0), [.began(1)], in: heard)
        #expect(detector.advance(to: 1.5).isEmpty, "not past the audio: nothing")
        #expect(detector.advance(to: 2.79).isEmpty)
        expectEvents(detector.advance(to: 2.8), [.ended(start: 1, from: 0.7, to: 2.3)], in: heard)
        // A chunk heard before the end of the audio so far continues it.
        expectEvents(detector.append(second.samples, at: 2.5), [.began(2.8), .ended(start: 2.8, from: 2.5, to: 4.1)],
                     in: heard)
    }

    // MARK: Finishing

    @Test func finishEndsATurnInProgressWithTheAudioItHas() {
        var signal = Signal()
        signal.silence(1)
        signal.tone(1.5)
        var detector = TurnDetector()
        expectEvents(detector.append(signal.samples, at: 0), [.began(1)], in: signal)
        expectEvents(detector.finish(), [.ended(start: 1, from: 0.7, to: 2.5)], in: signal)
    }

    @Test func finishDropsASoundTooShortToBeATurn() {
        var signal = Signal()
        signal.silence(1)
        signal.tone(0.15)
        var detector = TurnDetector()
        #expect(detector.append(signal.samples, at: 0).isEmpty)
        #expect(detector.finish().isEmpty)
        var empty = TurnDetector()
        #expect(empty.finish().isEmpty)
    }

    @Test func afterFinishTheDetectorIsAsNew() {
        var signal = Signal()
        signal.silence(1)
        signal.tone(1.5)
        signal.silence(2)
        let fresh = detect(signal)
        var detector = TurnDetector()
        _ = detector.append(signal.span(0, 2), at: 0)
        _ = detector.finish()
        let again = detector.append(signal.samples, at: 0)
        expectEvents(fresh, [.began(1), .ended(start: 1, from: 0.7, to: 2.8)], in: signal)
        let same = again == fresh
        #expect(same, "\(describe(again))")
    }

    // MARK: Splitting

    @Test(arguments: [UInt64(1), 2, 3])
    func theEventsDoNotDependOnHowTheAudioIsSplit(seed: UInt64) {
        var signal = Signal(seed: seed)
        signal.silence(0.5)
        signal.tone(0.15)
        signal.silence(1)
        signal.noise(3, dB: -20)
        signal.silence(1)
        signal.tone(2)
        signal.silence(2)
        let whole = detect(signal)
        expectEvents(whole, [.began(1.65), .ended(start: 1.65, from: 1.35, to: 4.95),
                             .began(5.65), .ended(start: 5.65, from: 5.35, to: 7.95)], in: signal)

        var random = Seeded(seed)
        let sizes = (0..<2000).map { _ in Int.random(in: 1...4000, using: &random) }
        for chunks in [sizes, [159], [161], [1, 2, 3, 157, 160, 320, 7]] {
            let repeating = chunks.count < 10 ? Array(repeating: chunks, count: 20_000).flatMap { $0 } : chunks
            let split = detect(signal, chunks: repeating)
            let same = split == whole
            #expect(same, "split into \(chunks.prefix(4))…: \(describe(split))")
        }
    }

    // MARK: The noise floor

    @Test func quietNoiseIsSilenceAndLoudNoiseIsSpeech() {
        var signal = Signal()
        signal.noise(1, dB: -60)
        signal.noise(1, dB: -20)
        signal.noise(2, dB: -60)
        expectEvents(detect(signal), [.began(1), .ended(start: 1, from: 0.7, to: 2.3)], in: signal)
    }

    @Test func speechStartsMoreThanTenDecibelsAboveTheFloor() {
        var signal = Signal()
        signal.noise(1, dB: -60)
        signal.tone(1, dB: -53)  // 7 dB above: not speech
        signal.noise(1, dB: -60)
        signal.tone(1, dB: -45)  // 15 dB above
        signal.noise(2, dB: -60)
        expectEvents(detect(signal), [.began(3), .ended(start: 3, from: 2.7, to: 4.3)], in: signal)
    }

    @Test(arguments: [(-52.0, 3.3), (-57.0, 2.3)])
    func speechContinuesMoreThanSixDecibelsAboveTheFloor(tail: Double, end: Double) {
        var signal = Signal()
        signal.noise(1, dB: -60)
        signal.tone(1, dB: -20)
        signal.tone(1, dB: tail)  // 8 dB above the floor continues the speech; 3 dB does not
        signal.noise(2, dB: -60)
        expectEvents(detect(signal), [.began(1), .ended(start: 1, from: 0.7, to: end)], in: signal)
    }

    @Test func theFloorGoesNoLowerThanSeventyDecibelsDown() {
        var signal = Signal()
        signal.noise(2, dB: -80)
        signal.tone(1, dB: -62)  // 18 dB above the noise, but 8 dB above −70
        signal.noise(1, dB: -80)
        signal.tone(1, dB: -55)
        signal.noise(2, dB: -80)
        expectEvents(detect(signal), [.began(4), .ended(start: 4, from: 3.7, to: 5.3)], in: signal)
    }

    @Test func theFloorGoesNoHigherThanFortyDecibelsDown() {
        var signal = Signal()
        signal.noise(3, dB: -33)  // 7 dB above −40: not speech, and the floor does not follow it up
        signal.silence(0.5)
        signal.tone(1, dB: -25)  // 8 dB above the noise, but 15 dB above −40
        signal.silence(2)
        expectEvents(detect(signal), [.began(3.5), .ended(start: 3.5, from: 3.2, to: 4.8)], in: signal)
    }

    @Test func theFloorRisesOutsideSpeechAndZerosLeaveItAlone() {
        var signal = Signal()
        signal.noise(1, dB: -60)
        signal.noise(4, dB: -52)  // 8 dB above: not speech; the floor rises to it
        signal.tone(1, dB: -43)  // 17 dB above where the floor was, 9 dB above where it is
        signal.silence(1)
        signal.tone(1, dB: -35)
        signal.silence(2)
        expectEvents(detect(signal), [.began(7), .ended(start: 7, from: 6.7, to: 8.3)], in: signal)
    }
}
