import Foundation
import MeetingTranscription
import Testing

// Synthetic audio for the turn detector: silence as zeros or quiet noise, speech as a tone or louder noise. Every
// random sample comes from a seeded generator, so a run is the same every time.

let rate = 16_000.0

/// The sample index of `seconds`.
func index(_ seconds: Double) -> Int { Int((seconds * rate).rounded()) }

/// A deterministic generator (SplitMix64).
struct Seeded: RandomNumberGenerator {
    private var state: UInt64

    init(_ seed: UInt64) { state = seed }

    mutating func next() -> UInt64 {
        state &+= 0x9E37_79B9_7F4A_7C15
        var z = state
        z = (z ^ (z >> 30)) &* 0xBF58_476D_1CE4_E5B9
        z = (z ^ (z >> 27)) &* 0x94D0_49BB_1331_11EB
        return z ^ (z >> 31)
    }
}

/// One speaker's audio, built from the start: each part follows the one before.
struct Signal {
    private(set) var samples: [Float] = []
    private var random: Seeded

    init(seed: UInt64 = 1) { random = Seeded(seed) }

    init(_ samples: [Float]) {
        self.samples = samples
        random = Seeded(1)
    }

    /// Seconds so far.
    var duration: Double { Double(samples.count) / rate }

    /// All-zero samples.
    mutating func silence(_ seconds: Double) { samples += Array(repeating: 0, count: index(seconds)) }

    /// A 440 Hz sine whose mean square is `dB` re full scale.
    mutating func tone(_ seconds: Double, dB: Double = -20) {
        let amplitude = (2 * pow(10, dB / 10)).squareRoot()
        let first = samples.count
        samples += (0..<index(seconds)).map { Float(amplitude * sin(2 * .pi * 440 * Double(first + $0) / rate)) }
    }

    /// Uniform noise whose mean square is `dB` re full scale.
    mutating func noise(_ seconds: Double, dB: Double) {
        let amplitude = (3 * pow(10, dB / 10)).squareRoot()
        for _ in 0..<index(seconds) { samples.append(Float(Double.random(in: -amplitude...amplitude, using: &random))) }
    }

    /// Another signal's samples, after these.
    mutating func append(_ other: Signal) { samples += other.samples }

    /// The samples from `start` to `end` seconds.
    func span(_ start: Double, _ end: Double) -> [Float] { Array(samples[index(start)..<index(end)]) }
}

/// What a test expects of a detector: a turn's beginning, or its end with the span of the signal that is its audio.
enum Expected {
    case began(Double)
    case ended(start: Double, from: Double, to: Double)

    func event(in signal: Signal) -> TurnEvent {
        switch self {
        case .began(let time): .began(at: time)
        case .ended(let start, let from, let to): .ended(Turn(start: start, samples: signal.span(from, to)))
        }
    }
}

/// Feeds `signal` to a new detector, in one `append` from time 0 unless `chunks` gives the sizes, then `finish()` when
/// asked. Returns every event.
func detect(_ signal: Signal, chunks: [Int]? = nil, finishing: Bool = false) -> [TurnEvent] {
    var detector = TurnDetector()
    var events: [TurnEvent] = []
    var offset = 0
    for size in chunks ?? [signal.samples.count] where offset < signal.samples.count {
        let end = min(offset + size, signal.samples.count)
        events += detector.append(Array(signal.samples[offset..<end]), at: Double(offset) / rate)
        offset = end
    }
    if finishing { events += detector.finish() }
    return events
}

/// Checks `events` against what was expected, comparing times to the microsecond and every sample of each turn, and
/// says what differed without printing the audio.
func expectEvents(_ events: [TurnEvent], _ expected: [Expected], in signal: Signal,
                  sourceLocation: SourceLocation = #_sourceLocation) {
    let wanted = expected.map { $0.event(in: signal) }
    let same = events.count == wanted.count && zip(events, wanted).allSatisfy(matches)
    if !same {
        Issue.record("got \(describe(events)), expected \(describe(wanted))", sourceLocation: sourceLocation)
    }
}

private func matches(_ a: TurnEvent, _ b: TurnEvent) -> Bool {
    switch (a, b) {
    case (.began(let x), .began(let y)): abs(x - y) < 1e-6
    case (.ended(let x), .ended(let y)): abs(x.start - y.start) < 1e-6 && x.samples == y.samples
    default: false
    }
}

/// Events in one line: times to the millisecond, and each turn's audio as its length.
func describe(_ events: [TurnEvent]) -> String {
    "[" + events.map { event in
        switch event {
        case .began(let time): String(format: "began(%.3f)", time)
        case .ended(let turn): String(format: "ended(start %.3f, %.3f s)", turn.start,
                                      Double(turn.samples.count) / rate)
        }
    }.joined(separator: ", ") + "]"
}
