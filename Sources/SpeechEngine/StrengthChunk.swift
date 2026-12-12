import DictionaryKit
import Foundation

/// A chunk starts with one path shared by all strengths. At a split, keep the recurrent state just
/// before predicting the new token. Stronger paths do no more work until the caller asks for them.
/// Every split partitions the remaining slots, so at most strengths.count - 1 saved states can be live.
final class StrengthChunk {
    private final class Path {
        var cursor = SpeechCore.Cursor()
        var state = StrengthBias.State()
        var tokens: [DecodedToken] = []
        var saved: FloatBuffer?

        private let limit: Int

        init(frames: Int, prefix: [DecodedToken] = []) {
            limit = frames * SpeechCore.Cursor.maxSymbols
            tokens.reserveCapacity(max(frames, prefix.count))
            tokens.append(contentsOf: prefix)
        }

        /// Grow explicitly so the old allocation is wiped before it is released.
        func append(_ token: DecodedToken) {
            if tokens.count == tokens.capacity {
                var larger: [DecodedToken] = []
                larger.reserveCapacity(min(limit, max(1, tokens.count * 2)))
                larger.append(contentsOf: tokens)
                wipeTokens()
                tokens = larger
            }
            tokens.append(token)
        }

        private func wipeTokens() {
            tokens.withUnsafeMutableBytes { bytes in
                if let p = bytes.baseAddress { _ = memset_s(p, bytes.count, 0, bytes.count) }
            }
        }

        func wipeState() {
            if let saved {
                let bytes = saved.count * MemoryLayout<Float>.stride
                _ = memset_s(saved.pointer, bytes, 0, bytes)
                self.saved = nil
            }
        }

        deinit {
            wipeState()
            wipeTokens()
        }
    }

    let projection: Projection
    private let bias: StrengthBias
    let cache: TokenProjectionCache
    private var paths: [Path]

    init(projection: Projection, bias: StrengthBias,
         cache: TokenProjectionCache = TokenProjectionCache(capacity: NativeMath.defaultCacheCapacity)) {
        self.projection = projection
        self.bias = bias
        self.cache = cache
        paths = Array(repeating: Path(frames: projection.frames), count: StrengthBias.strengths.count)
    }

    func decode(_ strength: Float, math: NativeMath, check: () throws -> Void) throws -> [DecodedToken] {
        try check()
        guard let slot = StrengthBias.strengths.firstIndex(of: strength) else {
            throw TranscriptionError.invalidModelOutput
        }
        let path = paths[slot]
        if path.cursor.frame >= projection.frames { return path.tokens }
        do {
            return try math.decode(self, slot: slot, check: check)
        } catch {
            // Scratch was wiped on exit. Never resume a partial prefix without its recurrent state.
            paths = Array(repeating: Path(frames: projection.frames), count: paths.count)
            throw error
        }
    }

    /// All pointers are borrowed for this call only. The saved state is an owned copy.
    func run(slot: Int, hidden: UnsafeMutablePointer<Float>, cell: UnsafeMutablePointer<Float>,
             output: UnsafeMutablePointer<Float>, predict: (Int) -> Void,
             joint: (Int) throws -> (UnsafePointer<Float>, Int, Int), check: () throws -> Void) throws -> [DecodedToken] {
        let path = paths[slot]
        let h = NativeWeights.hidden
        if let saved = path.saved {
            hidden.update(from: saved.pointer, count: 2 * h)
            cell.update(from: saved.pointer + 2 * h, count: 2 * h)
            output.update(from: saved.pointer + 4 * h, count: h)
            path.wipeState()
        } else {
            predict(SpeechCore.blank)
        }

        while path.cursor.frame < projection.frames {
            try check()
            let frame = path.cursor.frame
            let (logits, unbiased, duration) = try joint(frame)
            let decisions = bias.decisions(path.state, logits: logits, unbiased: unbiased) { paths[$0] === path }
            let token = Int(decisions[slot])
            // Leave a fork at the current frame. On resume it recomputes this one joint decision
            // from the saved output. That handles blanks and zero-duration emissions identically.
            if paths.indices.contains(where: { decisions[$0] >= 0 && decisions[$0] != token }) {
                let fork = Path(frames: projection.frames, prefix: path.tokens)
                fork.cursor = path.cursor
                fork.state = path.state
                let saved = FloatBuffer(count: 5 * h)
                saved.pointer.update(from: hidden, count: 2 * h)
                (saved.pointer + 2 * h).update(from: cell, count: 2 * h)
                (saved.pointer + 4 * h).update(from: output, count: h)
                fork.saved = saved
                for other in paths.indices where decisions[other] >= 0 && decisions[other] != token {
                    paths[other] = fork
                }
            }
            if token != SpeechCore.blank {
                path.append(DecodedToken(id: token, frame: frame))
                bias.advance(&path.state, token: token)
                predict(token)
            }
            path.cursor.advance(token: token, duration: duration)
        }
        return path.tokens
    }
}
