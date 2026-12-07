import Foundation

/// Shortens silence in 16 kHz mono audio before chunking, so pauses cost no encoder time. Leading silence keeps its
/// last `margin` and trailing silence its first. A pause between speech longer than `interiorPause` is cut to exactly
/// that: its first half after speech and its last half before the next. Speech and shorter pauses, which cue
/// phrasing and punctuation, pass through unchanged: the output is the input's own runs in order, spliced without
/// resampling, gain or fades. A stream with no speech is emitted unchanged by `finish`, so audio is held until speech
/// starts; after that at most `interiorPause` is held. The output depends only on the samples, not on how they are
/// split across calls.
struct SilenceCompactor {
    static let defaultMargin = 4800  // 0.3 s
    /// A pause between speech, such as searching for a word, keeps up to 0.8 s; chosen on synthetic hesitations.
    static let defaultInteriorPause = 12_800  // 0.8 s
    /// Output is emitted in pieces of at most 1 s, so appending a whole recording at once never builds a second
    /// full-size copy.
    static let maxPieceSamples = 16_000
    /// 10 ms, the front end's hop. Speech is decided per frame.
    static let frameSamples = 160
    // Levels are a frame's mean square in dB relative to full scale. The noise floor follows the quietest recent
    // frames: it drops at once and, outside speech, rises 3 dB/s, so steady noise is learned within seconds while
    // speech, however long, is not. It stays within -70...-40 dB, so speech never starts below -60 dB, and frames
    // above -30 dB are always speech.
    private static let floorRange = -70.0 ... -40.0
    private static let floorRise = 0.03
    // A frame starts speech 10 dB over the floor and continues it 6 dB over.
    private static let onset = 10.0, release = 6.0

    let margin: Int
    let interiorPause: Int
    private var floor = floorRange.upperBound
    private var speaking = false
    private var heardSpeech = false
    private var frame: [Float] = []
    // Before speech, everything so far; in a later pause, the first half of `interiorPause`.
    private var held: [Float] = []
    // After speech, fixed-size ring buffer holding the last `interiorPause - interiorPause / 2` samples of a pause.
    private var tailRing: [Float] = []
    private var tailStart = 0
    private var tailCount = 0

    init(margin: Int = defaultMargin, interiorPause: Int = defaultInteriorPause) {
        // Trailing silence keeps its first margin from the pause's first half.
        precondition(margin >= 0 && interiorPause >= 2 * margin, "A kept pause must hold both edge margins")
        self.margin = margin
        self.interiorPause = interiorPause
    }

    mutating func append(_ samples: [Float], emit: ([Float]) throws -> Void) rethrows {
        var output: [Float] = [], rest = samples[...]
        if !frame.isEmpty {
            let take = min(Self.frameSamples - frame.count, rest.count)
            frame += rest.prefix(take)
            rest = rest.dropFirst(take)
            if frame.count == Self.frameSamples {
                process(frame[...], into: &output)
                frame = []
            }
        }
        while rest.count >= Self.frameSamples {
            process(rest.prefix(Self.frameSamples), into: &output)
            rest = rest.dropFirst(Self.frameSamples)
            try Self.flush(&output, whole: false, emit: emit)
        }
        frame += rest
        try Self.flush(&output, whole: true, emit: emit)
    }

    /// Emits what is held and starts again. Returns whether any speech was heard: without any, the input was emitted
    /// unchanged.
    @discardableResult
    mutating func finish(emit: ([Float]) throws -> Void) rethrows -> Bool {
        var output: [Float] = []
        if !frame.isEmpty { process(frame[...], into: &output) }
        let heard = heardSpeech
        // Trailing silence keeps its first margin. With no speech at all, the model hears the recording unchanged;
        // output is empty then, so the held recording moves rather than copies.
        if heardSpeech { output += held.prefix(margin) } else { swap(&output, &held) }
        self = Self(margin: margin, interiorPause: interiorPause)
        try Self.flush(&output, whole: true, emit: emit)
        return heard
    }

    /// Before any speech, once more than `limit` samples are held, keeps only the last `margin` of them: all that
    /// speech starting would emit, so the output is the same if speech comes. Should none come, the input would have
    /// been emitted unchanged, and what was dropped is gone: only a caller that can read its input again uses this,
    /// and does so then. Returns whether anything was dropped. Does nothing once speech has been heard.
    mutating func dropLeadingSilence(beyond limit: Int) -> Bool {
        guard !heardSpeech, held.count > max(limit, margin) else { return false }
        held.removeFirst(held.count - margin)
        return true
    }

    /// Samples held back now, for tests of what the compactor keeps.
    var heldSamples: Int { held.count + tailCount + frame.count }

    /// Emits full pieces of `output`, and with `whole` the rest too, keeping order.
    private static func flush(_ output: inout [Float], whole: Bool, emit: ([Float]) throws -> Void) rethrows {
        var start = 0
        while output.count - start >= maxPieceSamples || (whole && start < output.count) {
            let end = min(start + maxPieceSamples, output.count)
            try emit(Array(output[start..<end]))
            start = end
        }
        output.removeFirst(start)
    }

    private mutating func process(_ samples: ArraySlice<Float>, into output: inout [Float]) {
        if isSpeech(samples) {
            if heardSpeech {
                output += held
                if tailCount > 0 {
                    let capacity = tailRing.count
                    let first = min(tailCount, capacity - tailStart)
                    output += tailRing[tailStart..<(tailStart + first)]
                    if first < tailCount { output += tailRing[0..<(tailCount - first)] }
                    tailStart = 0
                    tailCount = 0
                }
                held.removeAll(keepingCapacity: true)
            } else {
                output += held.suffix(margin)
                heardSpeech = true
                held = []
            }
            output += samples
        } else if !heardSpeech {
            held += samples
        } else {
            // After speech, a pause keeps only what speech resuming or the stream ending could need: the first half in
            // `held` and the last half in the ring buffer `tailRing`, avoiding repeated memmoves during long pauses.
            let headCap = interiorPause / 2
            let tailCap = interiorPause - headCap
            var rest = samples
            if held.count < headCap {
                let take = min(headCap - held.count, rest.count)
                held += rest.prefix(take)
                rest = rest.dropFirst(take)
            }
            if !rest.isEmpty && tailCap > 0 {
                appendToTail(rest, capacity: tailCap)
            }
        }
    }

    private mutating func appendToTail(_ samples: ArraySlice<Float>, capacity: Int) {
        if tailRing.isEmpty { tailRing = [Float](repeating: 0, count: capacity) }
        if samples.count >= capacity {
            let suffix = samples.suffix(capacity)
            tailRing.withUnsafeMutableBufferPointer { dst in
                suffix.withUnsafeBufferPointer { src in
                    if let d = dst.baseAddress, let s = src.baseAddress { d.update(from: s, count: capacity) }
                }
            }
            tailStart = 0
            tailCount = capacity
            return
        }
        let count = samples.count
        let writePos = (tailStart + tailCount) % capacity
        let first = min(count, capacity - writePos)
        tailRing.withUnsafeMutableBufferPointer { dst in
            samples.withUnsafeBufferPointer { src in
                guard let d = dst.baseAddress, let s = src.baseAddress else { return }
                (d + writePos).update(from: s, count: first)
                let remaining = count - first
                if remaining > 0 { d.update(from: s + first, count: remaining) }
            }
        }
        if tailCount + count <= capacity {
            tailCount += count
        } else {
            tailStart = (tailStart + tailCount + count - capacity) % capacity
            tailCount = capacity
        }
    }

    private mutating func isSpeech(_ samples: ArraySlice<Float>) -> Bool {
        var energy = 0.0
        for sample in samples { energy += Double(sample) * Double(sample) }
        // Invalid samples are kept, so the model rejects them.
        guard energy.isFinite else { speaking = true; return true }
        // Digital silence is silence and says nothing about the room's noise.
        guard energy > 0 else { speaking = false; return false }
        let level = 10 * log10(energy / Double(samples.count))
        speaking = level > floor + (speaking ? Self.release : Self.onset)
        let next = level < floor ? level : speaking ? floor : floor + Self.floorRise
        floor = min(max(next, Self.floorRange.lowerBound), Self.floorRange.upperBound)
        return speaking
    }
}
