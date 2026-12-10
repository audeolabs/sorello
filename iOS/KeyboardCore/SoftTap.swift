import Foundation

/// The key a soft tap types, as the keyboard decides it (ARCHITECTURE.md, "Soft key edges"): `TapDecoder` under the
/// bundle's rule (the opt-in `Predictive` rule only for a decoder made with one, which the keyboard's is not), with the
/// tap prior read on the editor's context and, where autocorrect's word model is loaded, mixed
/// with the next letters of the lexicon forms that continue the word being typed (Word-aware prior). Pure but for the
/// prior's cache; main thread only. `KeyboardInput.softTapKey` calls it.
enum SoftTap {
    /// The word-aware prior's share: the prior is log(w · P_word + (1 − w) · P_character) for each of a–z and space.
    /// Chosen on the benchmark's dev split.
    static let wordWeight = 0.1

    /// What a letter tap recorded as `action` (its nearest key at touch-down) types: `decoder.resolve`, with `context` (the
    /// text a tapped letter would follow, `KeyboardEditor.tapPriorContext`) read only for a tap outside the centre box, the
    /// prior from `prior` (its cache bound to the field by the caller) mixed with `words`' next letters (`fused`), and the
    /// recent surprise from `prior` alone. Without `words`, or where no lexicon form continues the word, the prior is the
    /// character model's. `shift` is the shift a letter tapped now types with: a capital typed with a one-time shift inside
    /// a word ("MyS", "APIs"; `typesCapitalInsideWord`) is typed as aimed, the nearest key, as the priors know lowercase
    /// text only; a capital at a word's start and Caps Lock's are decided as any letter.
    static func resolve(_ action: KeyAction, x: Double, y: Double, keys: [PlacedKey], pitch: Double?, decoder: TapDecoder,
                        prior: inout TapPrior, context: () -> String, words: () -> WordCorrecting?, shift: ShiftMode = .off,
                        wordWeight: Double = SoftTap.wordWeight) -> KeyAction {
        var prepared: TapPrior.PreparedContext?
        return decoder.resolve(
            action, x: x, y: y, keys: keys, pitch: pitch,
            logPrior: {
                let text = context()
                // No prior: the decoder keeps the nearest key.
                guard !typesCapitalInsideWord(shift: shift, before: text) else { return nil }
                let p = TapPrior.prepare(context: text)
                prepared = p
                let characters = prior.logProbs(for: p)
                guard wordWeight > 0, let words = words(), let split = wordPrefix(before: text),
                      let letters = words.nextLetterLogProbs(context: split.context, prefix: split.prefix) else { return characters }
                return fused(characters, letters, weight: wordWeight)
            },
            surprise: { prepared.map { prior.surprise(for: $0) } ?? 0 }
        )
    }

    /// Whether a letter tapped now, after `text`, is a capital typed inside a word: a one-time shift (not Caps Lock), and a
    /// letter in the word before the caret.
    static func typesCapitalInsideWord(shift: ShiftMode, before text: String) -> Bool {
        guard shift == .once else { return false }
        return text.reversed().prefix { WordTapRecord.isWordCharacter($0) }.contains(where: \.isLetter)
    }

    /// The mixture of the character prior and the word prior, column by column, in log space:
    /// log(w · exp(words) + (1 − w) · exp(characters)). The characters' alone for a weight of 0 or prior of another size.
    static func fused(_ characters: [Double], _ words: [Double], weight: Double) -> [Double] {
        guard weight > 0, words.count == characters.count else { return characters }
        guard weight < 1 else { return words }
        let logWord = log(weight), logCharacter = log1p(-weight)
        return zip(characters, words).map { TapDecoder.logAddExp(logCharacter + $0, logWord + $1) }
    }

    /// The word being typed at the end of `text` (the run of letters and apostrophes before the caret, without leading
    /// apostrophes), as the corrector sees it (`WordAutocorrect.correctorWord`), empty at a word's start, and the
    /// normalized text before it (`TapPrior.normalizeContext`). Nil for a word with other letters (an accent, another
    /// script).
    static func wordPrefix(before text: String) -> (context: String, prefix: String)? {
        let run = String(text.reversed().prefix { WordTapRecord.isWordCharacter($0) }.reversed())
        let before = String(text.dropLast(run.count))
        let word = String(run.drop { WordTapRecord.apostrophes.contains($0) })
        guard word.isEmpty || WordAutocorrect.isCorrectable(word) else { return nil }
        return (TapPrior.normalizeContext(before), WordAutocorrect.correctorWord(word))
    }
}
