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

    /// Votes each frame across the windows covering it and joins each window's local speakers to the track they share
    /// most frames with (intersection over union, at least 15 frames), so one person keeps one track.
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
            for (offset, label) in classes.enumerated() {
                overlapVotes[first + offset] += label >= 4 ? 1 : 0
                speechVotes[first + offset] += label >= 1 ? 1 : 0
                coverage[first + offset] += 1
            }
            var used = Set<Int>()
            for speaker in 0..<3 {
                let local = classes.map { activeSpeakers[$0][speaker] }
                guard seconds(frames: local.count { $0 }) >= minimumSpeakerSeconds else { continue }
                var best = (track: -1, iou: 0.0)
                for (index, track) in tracks.enumerated() where !used.contains(index) {
                    let shared = (0..<valid).count { track[first + $0] && local[$0] }
                    let either = (0..<valid).count { track[first + $0] || local[$0] }
                    let iou = Double(shared) / Double(max(1, either))
                    if shared >= stitchMinSharedFrames && iou > best.iou { best = (index, iou) }
                }
                if best.track < 0 {
                    tracks.append([Bool](repeating: false, count: total))
                    best.track = tracks.count - 1
                }
                for offset in 0..<valid where local[offset] { tracks[best.track][first + offset] = true }
                used.insert(best.track)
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
