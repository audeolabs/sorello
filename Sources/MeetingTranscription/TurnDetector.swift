import Foundation

/// One speaker's turn: a stretch of speech that is transcribed whole.
public struct Turn: Equatable, Sendable {
    /// When its speech began, in seconds on the capture's clock.
    public let start: TimeInterval
    /// 16 kHz mono: from up to `TurnDetector.margin` before `start` to up to `margin` after its last speech.
    public let samples: [Float]

    public init(start: TimeInterval, samples: [Float]) {
        self.start = start
        self.samples = samples
    }
}

/// What `TurnDetector` reports. Every `began` is followed by exactly one `ended` with the same start, before any other
/// `began`.
public enum TurnEvent: Equatable, Sendable {
    /// A turn's speech began at this time, and has gone on long enough to be a turn.
    case began(at: TimeInterval)
    case ended(Turn)
}

/// Cuts one speaker's audio into turns (ARCHITECTURE.md, section 15, "Turns"). A value with no clock of its own: time
/// is what the audio says. The events do not depend on how the audio is split into calls.
public struct TurnDetector: Sendable {
    /// Seconds of speech a sound needs to be a turn.
    public static let confirmation = 0.2
    /// Seconds of audio kept before a turn's start and after its last speech.
    public static let margin = 0.3
    /// Seconds of silence that end a turn.
    public static let pause = 0.8
    /// Seconds after which a shorter silence, `breath`, ends a turn.
    public static let softLimit = 20.0
    public static let breath = 0.3
    /// Seconds after which a turn ends whatever is said.
    public static let hardLimit = 30.0

    public init() {}

    /// Adds audio. `time` is when its first sample was heard, in seconds on the capture's clock. The audio begins at the
    /// first chunk's time. A later chunk that starts more than `margin` after the audio so far ends is preceded by
    /// silence; any other chunk continues the audio.
    public mutating func append(_ samples: [Float], at time: TimeInterval) -> [TurnEvent] {
        guard let origin else {
            guard !samples.isEmpty else { return [] }
            self.origin = time
            return hear(samples)
        }
        let gap = Self.samples(time - origin) - count
        return (gap > Self.samples(Self.margin) ? silence(gap) : []) + hear(samples)
    }

    /// Nothing was heard up to `time`: the stretch from the end of the audio so far is silence. Does nothing before
    /// any audio, or when `time` is not past that end.
    public mutating func advance(to time: TimeInterval) -> [TurnEvent] {
        guard let origin else { return [] }
        let gap = Self.samples(time - origin) - count
        return gap > 0 ? silence(gap) : []
    }

    /// The audio has ended: a turn in progress ends with the audio it has, and a sound too short to be a turn is
    /// nothing. The detector is then as new.
    public mutating func finish() -> [TurnEvent] {
        var events: [TurnEvent] = []
        if let turn { events.append(end(turn, at: min(turn.lastSpeech + Self.samples(Self.margin), count))) }
        self = TurnDetector()
        return events
    }

    // MARK: Judging

    private static let rate = 16_000.0
    private static let frame = 160

    private static func samples(_ seconds: TimeInterval) -> Int { Int((seconds * rate).rounded()) }
    private static func frames(_ seconds: TimeInterval) -> Int { samples(seconds) / frame }

    /// The capture time of sample 0, once there is audio.
    private var origin: TimeInterval?
    /// Samples heard, a part of a frame included. `kept` holds those from `keptFrom` on.
    private var count = 0
    private var kept: [Float] = []
    private var keptFrom = 0
    /// Frames judged so far.
    private var judged = 0
    /// The noise floor, in dB.
    private var floor = -40.0
    /// The last frame was speech.
    private var speaking = false
    /// A sound that may become a turn: its first frame, its speech frames, and the silent frames since its last.
    private var candidate: (first: Int, speech: Int, silence: Int)?
    /// The turn in progress: its first frame, the sample after its last speech, and the silent frames since.
    private var turn: (first: Int, lastSpeech: Int, silence: Int)?
    /// Samples before this belong to an earlier turn.
    private var taken = 0

    /// Hears `gap` samples of silence. Past a second, silence changes nothing more: a second of it ends any turn and
    /// drops any sound not yet one. So only that second is heard, and the origin moves on by the rest.
    private mutating func silence(_ gap: Int) -> [TurnEvent] {
        let heard = min(gap, Self.samples(1))
        defer { origin? += Double(gap - heard) / Self.rate }
        return hear(Array(repeating: 0, count: heard))
    }

    private mutating func hear(_ samples: [Float]) -> [TurnEvent] {
        kept += samples
        count += samples.count
        var events: [TurnEvent] = []
        while (judged + 1) * Self.frame <= count {
            if let event = judge(judged) { events.append(event) }
            judged += 1
        }
        // Keep what a turn, or the margin of one that may begin, can still need.
        let needed = (turn?.first ?? candidate?.first ?? judged) * Self.frame - Self.samples(Self.margin)
        if needed - keptFrom >= Self.samples(1) {
            kept.removeFirst(needed - keptFrom)
            keptFrom = needed
        }
        return events
    }

    private mutating func judge(_ index: Int) -> TurnEvent? {
        let start = index * Self.frame - keptFrom
        let energy = kept[start..<start + Self.frame].reduce(0.0) { $0 + Double($1) * Double($1) }
        var speech = false
        if energy > 0 {
            let level = 10 * log10(energy / Double(Self.frame))
            speech = level > floor + (speaking ? 6 : 10)
            if level < floor {
                floor = level
            } else if !speech {
                floor += 3 * Double(Self.frame) / Self.rate
            }
            floor = min(max(floor, -70), -40)
        }
        speaking = speech
        let edge = (index + 1) * Self.frame

        if var current = turn {
            current.silence = speech ? 0 : current.silence + 1
            if speech { current.lastSpeech = edge }
            turn = current
            let length = index + 1 - current.first
            if current.silence >= Self.frames(Self.pause)
                || (length >= Self.frames(Self.softLimit) && current.silence >= Self.frames(Self.breath)) {
                return end(current, at: current.lastSpeech + Self.samples(Self.margin))
            }
            return length >= Self.frames(Self.hardLimit) ? end(current, at: edge) : nil
        }

        if speech {
            var sound = candidate ?? (first: index, speech: 0, silence: 0)
            sound.speech += 1
            sound.silence = 0
            guard sound.speech >= Self.frames(Self.confirmation) else {
                candidate = sound
                return nil
            }
            candidate = nil
            turn = (first: sound.first, lastSpeech: edge, silence: 0)
            return .began(at: time(sound.first * Self.frame))
        }
        if var sound = candidate {
            sound.silence += 1
            candidate = sound.silence >= Self.frames(0.3) ? nil : sound  // 0.3 s of silence: it was nothing
        }
        return nil
    }

    /// Ends the turn in progress with its audio up to sample `last`.
    private mutating func end(_ current: (first: Int, lastSpeech: Int, silence: Int), at last: Int) -> TurnEvent {
        let first = max(current.first * Self.frame - Self.samples(Self.margin), taken, 0)
        let samples = Array(kept[(first - keptFrom)..<(last - keptFrom)])
        taken = last
        turn = nil
        return .ended(Turn(start: time(current.first * Self.frame), samples: samples))
    }

    private func time(_ sample: Int) -> TimeInterval { (origin ?? 0) + Double(sample) / Self.rate }
}
