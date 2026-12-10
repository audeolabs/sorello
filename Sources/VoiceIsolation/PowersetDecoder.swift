import DictationCore
import Foundation

/// Decodes `pyannote-segmentation-3.0`'s powerset output (10 s windows of 589 frames of 270 samples, 7 classes:
/// silence, s0, s1, s2, s0+s1, s0+s2, s1+s2) into speaker tracks, solo spans and overlap spans. Log-probabilities
/// are frame-major, seven values a frame.
enum PowersetDecoder {
    static let frameShift = 270
    static let windowSamples = 160_000
    static let windowFrames = 589
    static let hopSamples = 80_000
    static let classCount = 7
    static let activeSpeakers: [[Bool]] = [
        [false, false, false], [true, false, false], [false, true, false], [false, false, true],
        [true, true, false], [true, false, true], [false, true, true],
    ]
    /// A speaker heard for less than this, in seconds, is dropped.
    static let minimumSpeakerSeconds = 0.25
    static let trackMinFrames = 6, trackMergeGapFrames = 14
    static let overlapMinFrames = 10, overlapMergeGapFrames = 36
    /// Frames two windows' local speakers must share to be taken for one person.
    static let stitchMinSharedFrames = 15
    /// Share of covering windows that must vote for overlap or speech.
    static let voteThreshold: Float = 0.45

    static func decodeWindow(logProbs: [Float], frameCount: Int, sampleCount: Int) -> SegmentationResult {
        let classes = argmaxClasses(logProbs, frames: max(0, frameCount))
        let tracks = (0..<3).map { speaker in classes.map { activeSpeakers[$0][speaker] } }
        return summarize(tracks: tracks, overlap: classes.map { $0 >= 4 }, speech: classes.map { $0 >= 1 },
                         frameCount: classes.count, sampleCount: sampleCount)
    }

    /// How many frames of the window starting at `windowStart` hold audio.
    static func validFrames(windowStart: Int, sampleCount: Int) -> Int {
        let audio = max(0, min(windowSamples, sampleCount - windowStart))
        return max(0, min(windowFrames, totalFrames(sampleCount) - frameIndex(windowStart),
                          ceilDivide(audio, frameShift)))
    }

    /// Votes each frame across the windows covering it and joins each window's local speakers to existing tracks, so
    /// one person keeps one track. A local speaker and a track are compared over the frames earlier windows covered,
    /// by intersection over union, and need at least 15 shared frames; the best-matching pairs are joined first, each
    /// speaker and track at most once, and a speaker left over starts a new track.
    static func decodeMultiWindow(windows: [(startSample: Int, validFrames: Int, logProbs: [Float])],
                                  totalSamples: Int) -> SegmentationResult {
        let total = totalFrames(totalSamples)
        var overlapVotes = [Float](repeating: 0, count: total), speechVotes = overlapVotes, coverage = overlapVotes
        var tracks: [[Bool]] = []
        for window in windows {
            let first = frameIndex(window.startSample)
            let valid = min(windowFrames, total - first, window.validFrames, window.logProbs.count / classCount)
            guard first >= 0, valid > 0 else { continue }
            let classes = argmaxClasses(window.logProbs, frames: valid)
            let covered = (0..<valid).filter { coverage[first + $0] > 0 }
            for (offset, label) in classes.enumerated() {
                overlapVotes[first + offset] += label >= 4 ? 1 : 0
                speechVotes[first + offset] += label >= 1 ? 1 : 0
                coverage[first + offset] += 1
            }
            let locals = (0..<3).map { speaker in classes.map { activeSpeakers[$0][speaker] } }
                .filter { local in seconds(frames: local.count { $0 }) >= minimumSpeakerSeconds }
            var candidates: [(local: Int, track: Int, iou: Double)] = []
            for (localIndex, local) in locals.enumerated() {
                for (trackIndex, track) in tracks.enumerated() {
                    let shared = covered.count { track[first + $0] && local[$0] }
                    guard shared >= stitchMinSharedFrames else { continue }
                    let either = covered.count { track[first + $0] || local[$0] }
                    candidates.append((localIndex, trackIndex, Double(shared) / Double(either)))
                }
            }
            candidates.sort { ($1.iou, $0.local, $0.track) < ($0.iou, $1.local, $1.track) }
            var assigned = [Int?](repeating: nil, count: locals.count)
            var usedTracks = Set<Int>()
            for candidate in candidates where assigned[candidate.local] == nil && !usedTracks.contains(candidate.track) {
                assigned[candidate.local] = candidate.track
                usedTracks.insert(candidate.track)
            }
            for (localIndex, local) in locals.enumerated() {
                let track: Int
                if let existing = assigned[localIndex] {
                    track = existing
                } else {
                    tracks.append([Bool](repeating: false, count: total))
                    track = tracks.count - 1
                }
                for offset in 0..<valid where local[offset] { tracks[track][first + offset] = true }
            }
        }
        let overlap = (0..<total).map { overlapVotes[$0] / max(coverage[$0], 1) >= voteThreshold }
        let speech = (0..<total).map { speechVotes[$0] / max(coverage[$0], 1) >= voteThreshold }
        return summarize(tracks: tracks, overlap: overlap, speech: speech, frameCount: total, sampleCount: totalSamples)
    }

    /// Runs of true frames at least `minFrames` long, merged across gaps of at most `mergeGapFrames`, as sample spans
    /// clipped to `totalSamples`.
    static func framesToSpans(mask: [Bool], totalSamples: Int, minFrames: Int, mergeGapFrames: Int) -> [SpeechSpan] {
        var runs: [(start: Int, end: Int)] = []
        var start: Int?
        for (index, active) in (mask + [false]).enumerated() {
            if active, start == nil { start = index }
            guard !active, let runStart = start else { continue }
            start = nil
            guard index - runStart >= minFrames else { continue }
            if let last = runs.last, runStart - last.end <= mergeGapFrames {
                runs[runs.count - 1].end = index
            } else {
                runs.append((runStart, index))
            }
        }
        return runs.map { SpeechSpan(start: $0.start * frameShift, end: min(totalSamples, $0.end * frameShift)) }
    }

    private static func summarize(tracks: [[Bool]], overlap: [Bool], speech: [Bool], frameCount: Int,
                                  sampleCount: Int) -> SegmentationResult {
        let speakers = tracks.enumerated().compactMap { id, active -> SpeakerTrack? in
            let solo = zip(active, overlap).map { $0 && !$1 }
            let allSeconds = seconds(frames: active.count { $0 })
            guard allSeconds >= minimumSpeakerSeconds else { return nil }
            return SpeakerTrack(
                id: id,
                allSpans: framesToSpans(mask: active, totalSamples: sampleCount, minFrames: trackMinFrames,
                                        mergeGapFrames: trackMergeGapFrames),
                soloSpans: framesToSpans(mask: solo, totalSamples: sampleCount, minFrames: trackMinFrames,
                                         mergeGapFrames: trackMergeGapFrames),
                allSeconds: allSeconds, soloSeconds: seconds(frames: solo.count { $0 }))
        }
        return SegmentationResult(
            sampleCount: sampleCount, frameCount: frameCount, speakers: speakers,
            overlapSpans: framesToSpans(mask: overlap, totalSamples: sampleCount, minFrames: overlapMinFrames,
                                        mergeGapFrames: overlapMergeGapFrames),
            overlapSeconds: seconds(frames: overlap.count { $0 }), speechSeconds: seconds(frames: speech.count { $0 }))
    }

    /// Each frame's most likely class; frames without log-probabilities are silence.
    static func argmaxClasses(_ logProbs: [Float], frames: Int) -> [Int] {
        (0..<frames).map { frame in
            let base = frame * classCount
            guard base + classCount <= logProbs.count else { return 0 }
            var best = 0
            for label in 1..<classCount where logProbs[base + label] > logProbs[base + best] { best = label }
            return best
        }
    }

    static func seconds(frames: Int) -> Double { Double(frames * frameShift) / AudioFormat.sampleRate }
    static func totalFrames(_ sampleCount: Int) -> Int { max(1, ceilDivide(sampleCount, frameShift)) }
    static func frameIndex(_ sample: Int) -> Int { Int((Double(sample) / Double(frameShift)).rounded()) }
    static func ceilDivide(_ value: Int, _ divisor: Int) -> Int { value <= 0 ? 0 : (value + divisor - 1) / divisor }
}
