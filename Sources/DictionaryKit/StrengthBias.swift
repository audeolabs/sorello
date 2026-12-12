import Foundation

/// The strongest matching suffix wins. Splitting phrases into two graphs therefore gives the same score
/// as a combined graph: max(base bonus, candidate bonus). The winner must win in one of the two graphs.
/// This keeps even a large dictionary shared and builds only the candidate's few surfaces per strength.
package struct StrengthBias {
    package static let strengths = VerifyDecision.strengths

    package struct State {
        fileprivate var base = BiasGraph.root
        fileprivate var candidate = BiasGraph.root
        package init() {}
    }

    private let base: BiasGraph?
    private let candidates: [BiasGraph]

    package init(base: BiasGraph?, surfaces: [[Int]]) throws {
        guard base == nil || base?.tokens == BPEEncoder.vocabularySize, !surfaces.isEmpty else {
            throw BiasGraphError()
        }
        self.base = base
        candidates = try Self.strengths.map { strength in
            try BiasGraph(phrases: surfaces.map { ($0, strength) }, tokens: BPEEncoder.vocabularySize)
        }
    }

    package func advance(_ state: inout State, token: Int) {
        if let base { state.base = base.step(state.base, token).state }
        // All candidate graphs have exactly the same paths, inserted in the same order.
        state.candidate = candidates[0].step(state.candidate, token).state
    }

    /// Score the fixed graph once per joint step, even with a full dictionary. Only slots
    /// still following this path need a candidate decision.
    package func decisions(_ state: State, logits: UnsafePointer<Float>, unbiased: Int,
                           active: (Int) -> Bool) -> SIMD8<Int32> {
        precondition(Self.strengths.count <= 8 && (0...BPEEncoder.vocabularySize).contains(unbiased))
        let fixed = base?.biasedArgmax(state: state.base, logits: logits, unbiasedBest: unbiased) ?? unbiased
        let score = Double(logits[fixed]) + Double(base?.step(state.base, fixed).bonus ?? 0)
        var tokens = SIMD8<Int32>(repeating: -1)
        for slot in candidates.indices where active(slot) {
            tokens[slot] = Int32(candidates[slot].bestTransition(state: state.candidate, logits: logits,
                                                                 best: fixed, value: score))
        }
        return tokens
    }
}
