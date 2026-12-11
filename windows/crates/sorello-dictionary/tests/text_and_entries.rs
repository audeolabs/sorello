//! Text units, the tokenizer and entries (DESIGN §1.0, §1.1, §1.3; pins P4, P6, P7). Ported from the Mac's
//! `EntryTests`, through the public interface.

mod common;

use common::tokenizer;
use sorello_dictionary::{
    CAPACITY, ChangeError, DEFAULT_STRENGTH, EditRefusal, Entry, EntryError, Key, MAX_SCALARS,
    MAX_STRENGTH, MAX_WORDS, MIN_STRENGTH, STRENGTH_PRESETS, Tokenizer, TooManyPieces,
    VOCABULARY_SIZE, phrases, strength_label,
};

#[test]
fn text_units() {
    // Folding is the full lowercase mapping, seen in a key: one scalar can fold to two.
    let fold = |text: &str| Key::of(text).as_str().to_owned();
    assert_eq!(fold("İX"), "i\u{307}x");
    assert_eq!(fold("NixOS"), "nixos");
    assert_eq!(
        fold("ΟΔΟΣ"),
        "οδοσ",
        "no context: a final sigma folds like any other"
    );
    // Canonically equivalent text stays distinct.
    assert_ne!(fold("e\u{301}"), fold("é"));

    // The first scalar's full uppercase mapping, and the rest unchanged, seen in the surfaces an entry boosts.
    let german = Tokenizer::from_pieces(&["<unk>", "▁", "S", "t", "r", "a", "ß", "e"]).unwrap();
    let street = Entry::validate("ßtraße", 1.0, &german).unwrap();
    let surfaces: Vec<Vec<u32>> = phrases(&[street], &german)
        .into_iter()
        .map(|phrase| phrase.tokens)
        .collect();
    assert_eq!(
        surfaces,
        [german.encode("ßtraße"), german.encode("SStraße")],
        "upper1 maps only the first scalar, fully"
    );

    // Words are split on any White_Space, seen in an entry's normalized text.
    let letters = Tokenizer::from_pieces(&["<unk>", "▁", "a", "b", "c"]).unwrap();
    let text = |raw: &str| Entry::validate(raw, 1.0, &letters).map(|e| e.text().to_owned());
    assert_eq!(
        text(" a\tb\u{3000}c \n"),
        Ok("a b c".to_owned()),
        "words split on any White_Space"
    );
    assert_eq!(
        text("a\u{a0}b"),
        Ok("a b".to_owned()),
        "a no-break space is White_Space"
    );
    assert_eq!(text(" \u{3000}\n"), Err(EntryError::Empty));
}

#[test]
fn tokenizer_hand_cases() {
    let tokenizer = Tokenizer::from_pieces(&[
        "<unk>", "▁t", "he", "▁the", "▁", "t", "h", "e", "c", "a", "at", "▁c", "aa",
    ])
    .unwrap();
    // ▁ t h e ▁ c a t: ▁t, he, ▁the, at, ▁c — the lowest id merges first.
    assert_eq!(tokenizer.encode("the cat"), [3, 11, 10]);
    // Equal pairs merge leftmost first.
    assert_eq!(tokenizer.encode("aaa"), [4, 12, 9]);
    // A run of non-pieces is one <unk> (P4); separated runs stay separate.
    assert_eq!(tokenizer.encode("tzzh"), [1, 0, 6]);
    assert_eq!(tokenizer.encode("tzhz"), [1, 0, 6, 0]);
    // P7: the prefix applies to empty text too.
    assert_eq!(tokenizer.encode(""), [4]);
    // Only U+0020 becomes the word boundary.
    assert_eq!(tokenizer.encode("t\u{a0}h"), [1, 0, 6]);

    // Pieces are matched by exact scalars: a decomposed é is not the precomposed piece.
    let accents = Tokenizer::from_pieces(&["<unk>", "▁", "é"]).unwrap();
    assert_eq!(accents.encode("é"), [1, 2]);
    assert_eq!(accents.encode("e\u{301}"), [1, 0]);

    // A repeated piece keeps its lowest id; "<unk>" itself is never produced from text.
    let repeated =
        Tokenizer::from_pieces(&["<unk>", "▁", "x", "x", "<", "u", "n", "k", ">", "<unk>"])
            .unwrap();
    assert_eq!(repeated.encode("x"), [1, 2]);
    assert_eq!(repeated.encode("<unk>"), [1, 4, 5, 6, 7, 8]);

    // Id 0 is <unk>, whatever the vocabulary holds there.
    let odd = Tokenizer::from_pieces(&["q", "▁"]).unwrap();
    assert_eq!(odd.encode("q"), [1, 0]);

    // Empty pieces are never produced.
    let empty = Tokenizer::from_pieces(&["<unk>", "", "▁"]).unwrap();
    assert_eq!(empty.encode(""), [2]);
}

#[test]
fn a_vocabulary_has_at_most_the_graphs_rows() {
    let full: Vec<String> = (0..VOCABULARY_SIZE).map(|i| format!("p{i}")).collect();
    assert!(Tokenizer::from_pieces(&full).is_ok());
    let over: Vec<String> = (0..=VOCABULARY_SIZE).map(|i| format!("p{i}")).collect();
    assert_eq!(
        Tokenizer::from_pieces(&over).err(),
        Some(TooManyPieces {
            count: VOCABULARY_SIZE + 1
        })
    );
}

#[test]
fn validation() {
    let tokenizer = tokenizer();
    let validate = |text: &str, strength: f32| Entry::validate(text, strength, &tokenizer);
    let valid = validate("  New\t\u{3000}York  ", 1.0).unwrap();
    assert_eq!(valid.text(), "New York");
    assert_eq!(valid.key(), &Key::of("new york"));
    assert_eq!(validate("", 1.0), Err(EntryError::Empty));
    assert_eq!(validate(" \n ", 1.0), Err(EntryError::Empty));
    assert!(validate("a b c d e f g h", 1.0).is_ok(), "eight words");
    assert_eq!(
        validate("a b c d e f g h i", 1.0),
        Err(EntryError::TooManyWords)
    );
    assert!(validate(&"a".repeat(100), 1.0).is_ok(), "100 scalars");
    assert_eq!(validate(&"a".repeat(101), 1.0), Err(EntryError::TooLong));
    // Scalars, not characters: 51 graphemes of two scalars each.
    assert_eq!(
        validate(&"e\u{301}".repeat(51), 1.0),
        Err(EntryError::TooLong)
    );
    assert_eq!(validate("12 34", 1.0), Err(EntryError::NoLetter));
    assert_eq!(validate("naïve—x", 1.0), Err(EntryError::Unencodable));
    assert_eq!(
        validate("a\u{7}b", 1.0),
        Err(EntryError::Unencodable),
        "a control character never encodes"
    );
    assert!(
        validate("C#", 0.25).is_ok() && validate("C#", 8.0).is_ok(),
        "strength bounds are inclusive"
    );
    for bad in [
        0.24,
        8.01,
        f32::NAN,
        f32::INFINITY,
        f32::NEG_INFINITY,
        -1.0,
        0.0,
    ] {
        assert_eq!(
            validate("C#", bad),
            Err(EntryError::BadStrength),
            "strength {bad}"
        );
    }
    // The first failing step wins.
    assert_eq!(validate("naïve—x", 9.0), Err(EntryError::Unencodable));
    assert_eq!(
        validate("1 2 3 4 5 6 7 8 9", f32::NAN),
        Err(EntryError::TooManyWords)
    );
}

#[test]
fn entries_compare_by_scalars_and_strength_bits() {
    let tokenizer = Tokenizer::from_pieces(&["<unk>", "▁", "e", "\u{301}", "é"]).unwrap();
    let decomposed = Entry::validate("e\u{301}", 1.0, &tokenizer).unwrap();
    let composed = Entry::validate("é", 1.0, &tokenizer).unwrap();
    assert_ne!(decomposed, composed);
    assert_ne!(decomposed.key(), composed.key());
    assert_eq!(
        decomposed,
        Entry::validate(" e\u{301} ", 1.0, &tokenizer).unwrap()
    );
    assert_ne!(
        decomposed,
        Entry::validate("e\u{301}", 1.41, &tokenizer).unwrap()
    );
}

#[test]
fn keys_are_folds() {
    assert_eq!(Key::of("NixOS"), Key::of("nixos"));
    assert_eq!(Key::of("NixOS").as_str(), "nixos");
    assert_ne!(
        Key::of("nixos "),
        Key::of("nixos"),
        "keys compare exact scalars"
    );
    assert_eq!(Key::of("İ").as_str(), "i\u{307}");
}

#[test]
fn limits_and_labels() {
    assert_eq!((MAX_WORDS, MAX_SCALARS, CAPACITY), (8, 100, 1000));
    assert_eq!(
        (MIN_STRENGTH, MAX_STRENGTH, DEFAULT_STRENGTH),
        (0.25, 8.0, 1.0)
    );
    assert_eq!(
        STRENGTH_PRESETS,
        [0.5, 1.0, 1.41, 2.0, 2.83, 4.0, 5.66, 8.0]
    );
    assert_eq!(strength_label(1.41), "×1.41");
    assert_eq!(strength_label(2.0), "×2");
    assert_eq!(strength_label(0.5), "×0.5");
    assert_eq!(strength_label(0.25), "×0.25");
    assert_eq!(strength_label(5.66), "×5.66");
}

#[test]
fn messages_never_quote_the_entry() {
    let tokenizer = tokenizer();
    let errors = [
        "",
        "a b c d e f g h Zorblax",
        &"Zorblax".repeat(20),
        "1234",
        "Zorblax—",
        "Zorblax",
    ]
    .iter()
    .map(|text| {
        Entry::validate(text, if *text == "Zorblax" { 9.0 } else { 1.0 }, &tokenizer).unwrap_err()
    })
    .collect::<Vec<_>>();
    assert_eq!(
        errors,
        [
            EntryError::Empty,
            EntryError::TooManyWords,
            EntryError::TooLong,
            EntryError::NoLetter,
            EntryError::Unencodable,
            EntryError::BadStrength
        ]
    );
    for error in errors {
        assert!(!error.message().is_empty() && !error.message().contains("Zorblax"));
        assert_eq!(EditRefusal::Invalid(error).message(), error.message());
    }
    for refusal in [
        EditRefusal::NoVocabulary,
        EditRefusal::Full,
        EditRefusal::InvalidKey,
        EditRefusal::AppsFull,
        EditRefusal::UnknownApp,
    ] {
        assert!(!refusal.message().is_empty() && !refusal.message().contains("example"));
        assert_eq!(ChangeError::Refused(refusal).message(), refusal.message());
    }
    let not_saved = ChangeError::NotSaved.message();
    assert!(!not_saved.is_empty() && !not_saved.contains("example"));
}
