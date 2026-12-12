import Foundation

// DESIGN refers to docs/dictionary/DESIGN.md; pins to docs/dictionary/DESIGN-pins.md.

/// A dictionary phrase was not a valid path in the graph: empty, with a token outside the vocabulary, or with a
/// strength that is not finite and positive.
public struct BiasGraphError: Error, Equatable, Sendable {}

/// How the dictionary biases decoding (DESIGN §1.2): an Aho-Corasick trie over token ids with per-entry strengths.
/// A token that continues a dictionary phrase earns a bonus added to its logit. Immutable after construction, so one
/// graph serves every decode of a dictionary snapshot; the decoder keeps its own state.
public final class BiasGraph: Sendable {
    static let alpha = 1.414
    static let contextScore = 1.0
    static let depthScaling = 3.0
    /// The state before any phrase has started.
    public static let root = 0

    private struct Edge: Sendable {
        let token: Int32
        let child: Int32
        let bonus: Float
    }

    /// Non-blank vocabulary size; the blank is row `tokens`.
    public let tokens: Int
    /// Start index into `edges` for each state (count == states + 1).
    private let edgeStart: [Int]
    /// Outgoing transitions per state, sorted by `token`, carrying the destination's precomputed bonus.
    private let edges: [Edge]
    /// Direct O(1) transitions from the root (0 when absent).
    private let rootChildren: [Int32]
    private let fail: [Int]
    /// α · score(n), computed in f64 and stored as f32.
    private let bonus: [Float]

    var isEmpty: Bool { fail.count == 1 }

    /// Builds the trie from token sequences. Throws if `tokens` is outside `0...Int32.max`, the trie exceeds
    /// `Int32.max` states, or any phrase is empty, has a token outside `0..<tokens`, or has a strength that is not
    /// finite and positive.
    public init(phrases: [(tokens: [Int], strength: Float)], tokens: Int) throws(BiasGraphError) {
        guard tokens >= 0, tokens <= Int(Int32.max) else { throw BiasGraphError() }
        self.tokens = tokens
        var children: [[Int: Int]] = [[:]]
        var depth = [0]
        var sigma: [Double] = [0]
        for phrase in phrases {
            guard !phrase.tokens.isEmpty, phrase.strength.isFinite, phrase.strength > 0,
                  phrase.tokens.allSatisfy({ (0..<tokens).contains($0) }) else {
                throw BiasGraphError()
            }
            let strength = Double(phrase.strength)
            var node = Self.root
            for token in phrase.tokens {
                if let next = children[node][token] {
                    node = next
                } else {
                    guard children.count < Int(Int32.max) else { throw BiasGraphError() }
                    children.append([:])
                    depth.append(depth[node] + 1)
                    sigma.append(0)
                    children[node][token] = children.count - 1
                    node = children.count - 1
                }
                // σ: the strongest phrase passing through or ending at the node.
                sigma[node] = max(sigma[node], strength)
            }
        }
        let stateCount = children.count
        var fail = [Int](repeating: Self.root, count: stateCount)
        var score = [Double](repeating: 0, count: stateCount)
        // Breadth-first, so each failure target is final before it is read.
        var queue: [Int] = []
        queue.reserveCapacity(stateCount)
        queue.append(contentsOf: children[Self.root].values)
        var head = 0
        while head < queue.count {
            let node = queue[head]
            head += 1
            let own = sigma[node] * (Self.contextScore + Self.depthScaling * log(Double(depth[node])))
            score[node] = max(own, score[fail[node]])
            for (token, child) in children[node] {
                fail[child] = Self.transition(children, fail, from: fail[node], token: token)
                queue.append(child)
            }
        }
        let bonus = score.map { Float(Self.alpha * $0) }
        var edgeStart = [Int](repeating: 0, count: stateCount + 1)
        var edges: [Edge] = []
        edges.reserveCapacity(max(stateCount - 1, 0))
        for node in 0..<stateCount {
            edgeStart[node] = edges.count
            for (token, child) in children[node].sorted(by: { $0.key < $1.key }) {
                edges.append(Edge(token: Int32(token), child: Int32(child), bonus: bonus[child]))
            }
        }
        edgeStart[stateCount] = edges.count
        var rootChildren = [Int32](repeating: 0, count: max(tokens, 0))
        for (token, child) in children[Self.root] {
            rootChildren[token] = Int32(child)
        }
        self.edgeStart = edgeStart
        self.edges = edges
        self.rootChildren = rootChildren
        self.fail = fail
        self.bonus = bonus
    }

    /// The deepest state reached by `token` from `state` or the first of its suffixes that has a transition.
    private static func transition(_ children: [[Int: Int]], _ fail: [Int], from state: Int, token: Int) -> Int {
        var state = state
        while true {
            if let next = children[state][token] { return next }
            if state == Self.root { return Self.root }
            state = fail[state]
        }
    }

    @inline(__always)
    private func child(of state: Int, for token: Int) -> Int {
        if state == Self.root {
            guard token >= 0, token < rootChildren.count else { return 0 }
            return Int(rootChildren[token])
        }
        guard token >= 0, token <= Int(Int32.max) else { return 0 }
        let target = Int32(token)
        let start = edgeStart[state]
        let end = edgeStart[state + 1]
        return edges.withUnsafeBufferPointer { edgePtr in
            guard let base = edgePtr.baseAddress else { return 0 }
            if end - start <= 8 {
                var i = start
                while i < end {
                    if base[i].token == target { return Int(base[i].child) }
                    i += 1
                }
                return 0
            }
            var lo = start
            var hi = end
            while lo < hi {
                let mid = lo + (hi - lo) / 2
                let current = base[mid].token
                if current == target { return Int(base[mid].child) }
                if current < target { lo = mid + 1 } else { hi = mid }
            }
            return 0
        }
    }

    /// `goto(state, token)` and the bonus for taking a non-blank token there. The blank keeps the state and earns
    /// nothing.
    public func step(_ state: Int, _ token: Int) -> (state: Int, bonus: Float) {
        guard token != tokens else { return (state, 0) }
        var current = state
        while true {
            let next = child(of: current, for: token)
            if next != 0 { return (next, bonus[next]) }
            if current == Self.root { return (Self.root, 0) }
            current = fail[current]
        }
    }

    /// The decision rule: argmax over rows 0...tokens of f64(logit) + f64(bonus), the first maximum winning.
    /// `logits` must hold at least `tokens + 1` finite values.
    public func biasedArgmax(state: Int, logits: UnsafePointer<Float>) -> Int {
        var unbiasedBest = 0
        var maxLogit = logits[0]
        for index in 1..<(tokens + 1) {
            let value = logits[index]
            if value > maxLogit {
                unbiasedBest = index
                maxLogit = value
            }
        }
        return biasedArgmax(state: state, logits: logits, unbiasedBest: unbiasedBest)
    }

    /// The decision rule reusing an already-computed unbiased argmax `unbiasedBest` over `0...tokens` (first maximum).
    /// Because every non-zero bonus is positive and `score(c) >= score(fail[c])` along every failure chain, the biased
    /// maximum is either `unbiasedBest` or a token with an outgoing transition on `state`'s failure chain, with the
    /// deepest transition on any token holding its largest bonus.
    public func biasedArgmax(state: Int, logits: UnsafePointer<Float>, unbiasedBest: Int) -> Int {
        precondition((0...tokens).contains(unbiasedBest), "unbiasedBest must be in 0...tokens")
        precondition(state >= 0 && state < fail.count, "state out of range")
        return bestTransition(state: state, logits: logits, best: unbiasedBest, value: Double(logits[unbiasedBest]))
    }

    func bestTransition(state: Int, logits: UnsafePointer<Float>, best initial: Int, value: Double) -> Int {
        var best = initial
        var bestValue = value
        edges.withUnsafeBufferPointer { edgePtr in
            edgeStart.withUnsafeBufferPointer { startPtr in
                fail.withUnsafeBufferPointer { failPtr in
                    guard let edgeBase = edgePtr.baseAddress, let startBase = startPtr.baseAddress,
                          let failBase = failPtr.baseAddress else { return }
                    var node = state
                    while true {
                        var i = startBase[node]
                        let end = startBase[node + 1]
                        while i < end {
                            let edge = edgeBase[i]
                            let token = Int(edge.token)
                            let value = Double(logits[token]) + Double(edge.bonus)
                            if value > bestValue || (value == bestValue && token < best) {
                                best = token
                                bestValue = value
                            }
                            i += 1
                        }
                        if node == Self.root { break }
                        node = failBase[node]
                    }
                }
            }
        }
        return best
    }

    /// Phrase surfaces of an entry, deduplicated by scalars: the text, its fold, `upper1`, and every word through
    /// `upper1`.
    static func surfaces(of text: String) -> [[Unicode.Scalar]] {
        let scalars = Array(text.unicodeScalars)
        let words = scalars.split(separator: " ", omittingEmptySubsequences: false)
        var eachWord: [Unicode.Scalar] = []
        for (index, word) in words.enumerated() {
            if index > 0 { eachWord.append(" ") }
            eachWord += DictionaryText.upper1(word)
        }
        var result: [[Unicode.Scalar]] = []
        for surface in [scalars, DictionaryText.fold(scalars), DictionaryText.upper1(scalars), eachWord]
        where !result.contains(surface) {
            result.append(surface)
        }
        return result
    }

    /// Encodable token sequences of one entry's surfaces (no `<unk>`), deduplicated in first-seen order.
    public static func encodedSurfaces(of text: String, encoder: BPEEncoder) -> [[Int]] {
        var seen: Set<[Int]> = []
        var result: [[Int]] = []
        for surface in surfaces(of: text) {
            let tokens = encoder.encode(DictionaryText.string(surface))
            guard !tokens.isEmpty, !tokens.contains(BPEEncoder.unknownID) else { continue }
            if seen.insert(tokens).inserted { result.append(tokens) }
        }
        return result
    }

    /// The graph for `entries`, or nil when no surface encodes, including an empty dictionary: decoding then takes
    /// the unbiased path.
    public static func build(entries: [DictionaryEntry], encoder: BPEEncoder) -> BiasGraph? {
        build(phrases: phrases(entries: entries, encoder: encoder))
    }

    /// The graph for pre-encoded `phrases`, or nil when empty.
    public static func build(phrases: [(tokens: [Int], strength: Float)]) -> BiasGraph? {
        guard !phrases.isEmpty else { return nil }
        return try? BiasGraph(phrases: phrases, tokens: BPEEncoder.vocabularySize)
    }

    /// The token sequences an entry list boosts, in first-seen order: each entry's surfaces, then each of its
    /// spellings' surfaces at its strength (DESIGN §3.7). Surfaces with <unk> are skipped; duplicate sequences keep the
    /// largest strength.
    public static func phrases(entries: [DictionaryEntry], encoder: BPEEncoder) -> [(tokens: [Int], strength: Float)] {
        var strengths: [[Int]: Float] = [:]
        var order: [[Int]] = []
        func add(_ text: String, strength: Float) {
            for surface in surfaces(of: text) {
                let tokens = encoder.encode(DictionaryText.string(surface))
                guard !tokens.isEmpty, !tokens.contains(BPEEncoder.unknownID) else { continue }
                if let existing = strengths[tokens] {
                    strengths[tokens] = max(existing, strength)
                } else {
                    strengths[tokens] = strength
                    order.append(tokens)
                }
            }
        }
        for entry in entries {
            add(entry.text, strength: entry.strength)
            for spelling in entry.soundsLike { add(spelling, strength: entry.strength) }
        }
        return order.compactMap { tokens in strengths[tokens].map { (tokens, $0) } }
    }
}
