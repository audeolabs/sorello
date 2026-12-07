import Foundation

// DESIGN refers to docs/dictionary/DESIGN.md; pins to docs/dictionary/DESIGN-pins.md.

/// The speech model's vocabulary file could not be read as one.
public struct VocabularyError: Error, Equatable, Sendable {}

/// SentencePiece BPE encoding over Unicode scalars (DESIGN §1.3, pin P4): how a dictionary word is spelled in the
/// model's tokens, and whether the model can spell it at all. A piece's id is its merge rank: lower ids merge first.
/// Pieces are keyed by exact scalar sequence, never by `String`, so canonically equivalent text does not collapse
/// onto one piece. Immutable, so one encoder serves every thread.
public final class BPEEncoder: Sendable {
    static let unknownID = 0
    static let wordBoundary: Unicode.Scalar = "\u{2581}"
    /// The model's vocabulary size, without the blank.
    public static let vocabularySize = 1024

    private struct Node: Sendable {
        let id: Int?
        let edgeStart: Int
        let edgeEnd: Int
    }

    private struct Edge: Sendable {
        let scalar: UInt32
        let child: Int
    }

    private let nodes: [Node]
    private let edges: [Edge]

    /// Pieces in id order. `<unk>` and empty pieces are never produced from text; a repeated piece keeps its lowest
    /// id.
    public init(pieces: [String]) {
        var tempChildren: [[UInt32: Int]] = [[:]]
        var tempIDs: [Int?] = [nil]
        for (id, piece) in pieces.enumerated() {
            guard !piece.isEmpty, !piece.unicodeScalars.elementsEqual("<unk>".unicodeScalars) else { continue }
            var node = 0
            for scalar in piece.unicodeScalars {
                let value = scalar.value
                if let next = tempChildren[node][value] {
                    node = next
                } else {
                    let next = tempChildren.count
                    tempChildren[node][value] = next
                    tempChildren.append([:])
                    tempIDs.append(nil)
                    node = next
                }
            }
            if tempIDs[node] == nil { tempIDs[node] = id }
        }
        var nodes: [Node] = []
        nodes.reserveCapacity(tempChildren.count)
        var edges: [Edge] = []
        edges.reserveCapacity(tempChildren.count)
        for i in 0..<tempChildren.count {
            let start = edges.count
            let sorted = tempChildren[i].sorted { $0.key < $1.key }
            for (scalar, child) in sorted {
                edges.append(Edge(scalar: scalar, child: child))
            }
            nodes.append(Node(id: tempIDs[i], edgeStart: start, edgeEnd: edges.count))
        }
        self.nodes = nodes
        self.edges = edges
    }

    /// The model bundle's `vocabulary.json`, shaped `{"0": piece, …, "1023": piece}`: at most 1 MiB with exactly
    /// 1024 keys. The numeric order is the rank.
    public convenience init(vocabularyFile url: URL) throws(VocabularyError) {
        let data: Data
        do { data = try Data(contentsOf: url) } catch { throw VocabularyError() }
        try self.init(pieces: Self.vocabularyPieces(from: data))
    }

    /// The pieces of a `vocabulary.json` in id order, for the decoder that turns token ids back into text.
    public static func vocabularyPieces(from data: Data) throws(VocabularyError) -> [String] {
        guard data.count <= 1 << 20,
              let object = try? JSONSerialization.jsonObject(with: data) as? [String: String],
              object.count == vocabularySize else {
            throw VocabularyError()
        }
        var pieces: [String] = []
        for id in 0..<vocabularySize {
            guard let piece = object[String(id)] else { throw VocabularyError() }
            pieces.append(piece)
        }
        return pieces
    }

    /// The token ids of `text`.
    public func encode(_ text: String) -> [Int] {
        // Empty text still gets the dummy prefix (pin P7), as SentencePiece does.
        var scalars: [UInt32] = []
        scalars.reserveCapacity(text.utf8.count + 1)
        scalars.append(Self.wordBoundary.value)
        for scalar in text.unicodeScalars {
            scalars.append(scalar == " " ? Self.wordBoundary.value : scalar.value)
        }
        var symbols: [(start: Int, end: Int, node: Int)] = []
        symbols.reserveCapacity(scalars.count)
        for i in 0..<scalars.count {
            symbols.append((i, i + 1, child(of: 0, for: scalars[i])))
        }
        // Inputs are at most a few hundred scalars, so a quadratic scan over contiguous spans is cheap, allocates
        // nothing inside the loop, and keeps the tie rule (lowest id, then leftmost) exact.
        while symbols.count > 1 {
            var bestIndex = -1
            var bestID = Int.max
            var bestNode = -1
            for index in 0..<(symbols.count - 1) {
                var node = symbols[index].node
                guard node >= 0 else { continue }
                let next = symbols[index + 1]
                var i = next.start
                while i < next.end {
                    node = child(of: node, for: scalars[i])
                    if node < 0 { break }
                    i += 1
                }
                guard node >= 0, let id = nodes[node].id, id < bestID else { continue }
                bestIndex = index
                bestID = id
                bestNode = node
            }
            guard bestIndex >= 0 else { break }
            symbols[bestIndex].end = symbols[bestIndex + 1].end
            symbols[bestIndex].node = bestNode
            symbols.remove(at: bestIndex + 1)
        }
        var tokens: [Int] = []
        tokens.reserveCapacity(symbols.count)
        var previousUnknown = false
        for symbol in symbols {
            if symbol.node >= 0, let id = nodes[symbol.node].id {
                tokens.append(id)
                previousUnknown = false
            } else {
                // A run of non-pieces is one <unk>.
                if !previousUnknown { tokens.append(Self.unknownID) }
                previousUnknown = true
            }
        }
        return tokens
    }

    @inline(__always)
    private func child(of node: Int, for scalar: UInt32) -> Int {
        let start = nodes[node].edgeStart
        let end = nodes[node].edgeEnd
        if end - start <= 8 {
            var i = start
            while i < end {
                if edges[i].scalar == scalar { return edges[i].child }
                i += 1
            }
            return -1
        }
        var lo = start
        var hi = end
        while lo < hi {
            let mid = lo + (hi - lo) / 2
            let current = edges[mid].scalar
            if current == scalar { return edges[mid].child }
            if current < scalar { lo = mid + 1 } else { hi = mid }
        }
        return -1
    }

    /// Whether the model can spell `text`: it encodes to at least one token and none is `<unk>`.
    public func encodesWithoutUnknown(_ text: String) -> Bool {
        let tokens = encode(text)
        return !tokens.isEmpty && !tokens.contains(Self.unknownID)
    }
}
