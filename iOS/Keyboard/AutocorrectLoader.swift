import Foundation

/// Builds the word corrector from the swipe bundle (ARCHITECTURE.md, "Word autocorrect", Bundle): the
/// lexicon and the chosen word model, mapped from their files, the spelling tables when the manifest names
/// them (without them the refinements' built-in spelling channel scores long words outside the lexicon, and with
/// `AutocorrectRefinements.none` the corrector is motor-only), the touch model the bundle names (else the standard one),
/// and Sorello's guards and refinements (`AutocorrectGuards.standard` and `AutocorrectRefinements.standard` unless told
/// otherwise; "Word autocorrect", False-positive guards and Refinements). The keyboard depends only on `WordCorrecting`; this is the one
/// place that knows the concrete types. Each file is checked as `validation` says: `.trustedBundle` only for the keyboard extension's own
/// bundle (`SwipeBundle.validation`). Slow: call it off the main thread.
enum AutocorrectLoader {
    /// The corrector for `model` (a name the manifest has), or nil when a file it needs (the spelling tables
    /// included, when named) is missing or invalid.
    static func load(manifest: AutocorrectManifest, bundleURL: URL, model: String,
                     validation: LFBinaryFile.Validation = .full, guards: AutocorrectGuards = .standard,
                     refinements: AutocorrectRefinements = .standard) -> WordCorrecting? {
        guard let entry = manifest.models[model],
              let lexicon = try? WordLexicon.load(from: bundleURL.appendingPathComponent(manifest.lexicon),
                                                  validation: validation) else { return nil }
        let wordModel: WordModel
        switch entry.kind {
        case .unigram:
            wordModel = UnigramWordModel(lexicon: lexicon)
        case .ngram:
            guard let path = entry.path,
                  let loaded = try? NGramWordModel.load(from: bundleURL.appendingPathComponent(path), lexicon: lexicon,
                                                            validation: validation) else { return nil }
            wordModel = loaded
        case .lstm:
            guard let path = entry.path,
                  let loaded = try? LSTMWordModel.load(from: bundleURL.appendingPathComponent(path), lexicon: lexicon,
                                                           validation: validation) else { return nil }
            wordModel = loaded
        }
        var spelling: SpellingTables?
        if let path = manifest.spelling {
            guard let loaded = try? SpellingTables.load(from: bundleURL.appendingPathComponent(path)) else { return nil }
            spelling = loaded
        }
        let touch = manifest.touch.map(TapDecoder.TouchModel.init) ?? .standard
        return Autocorrector(lexicon: lexicon, model: wordModel, touch: touch, spelling: spelling, guards: guards,
                             refinements: refinements)
    }
}
