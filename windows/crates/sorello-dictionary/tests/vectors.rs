//! The shared dictionary vectors (DESIGN §1.7), read where they are in the repository. Every section v0 implements
//! runs: constants, vocab, encode, validation, phrases, graph, decision, casing and keys. `candidates` and `verify`
//! belong to the correction work, which v0 leaves out.

mod common;

use serde_json::Value;
use sorello_dictionary::{
    BLANK, BiasGraph, BiasState, CasingTable, Entry, EntryError, Key, LOGIT_ROWS, Phrase,
    Tokenizer, phrases,
};

const VECTORS: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../../Tests/Vectors/dictionary-vectors.json"
);

fn vectors() -> Value {
    let text = std::fs::read_to_string(VECTORS).expect("the shared vectors are in the repository");
    serde_json::from_str(&text).expect("the shared vectors are JSON")
}

fn section<'a>(vectors: &'a Value, name: &str) -> &'a [Value] {
    vectors[name]
        .as_array()
        .unwrap_or_else(|| panic!("section {name}"))
        .as_slice()
}

fn string(value: &Value) -> &str {
    value.as_str().expect("a string")
}

fn tokens(value: &Value) -> Vec<u32> {
    value
        .as_array()
        .expect("tokens")
        .iter()
        .map(|t| t.as_u64().expect("a token") as u32)
        .collect()
}

fn vocabulary(vectors: &Value) -> Tokenizer {
    let pieces: Vec<&str> = section(vectors, "vocab").iter().map(string).collect();
    Tokenizer::from_pieces(&pieces).expect("the vector vocabulary fits")
}

fn vector_phrases(value: &Value) -> Vec<Phrase> {
    value
        .as_array()
        .expect("phrases")
        .iter()
        .map(|p| Phrase {
            tokens: tokens(&p["tokens"]),
            strength: p["strength"].as_f64().expect("strength") as f32,
        })
        .collect()
}

fn walk(graph: &BiasGraph, path: &[Value]) -> BiasState {
    let mut state = BiasState::ROOT;
    for step in path {
        let token = step.as_i64().expect("a path token");
        // -1 is the blank in the vectors.
        let token = if token < 0 { BLANK } else { token as u32 };
        state = graph.step(state, token).state;
    }
    state
}

fn error_name(error: EntryError) -> &'static str {
    match error {
        EntryError::Empty => "empty",
        EntryError::TooManyWords => "too-many-words",
        EntryError::TooLong => "too-long",
        EntryError::NoLetter => "no-letter",
        EntryError::Unencodable => "unencodable",
        EntryError::BadStrength => "bad-strength",
    }
}

#[test]
fn the_vectors_are_version_one() {
    assert_eq!(vectors()["version"], 1);
}

#[test]
fn constants() {
    let vectors = vectors();
    let constants = &vectors["constants"];
    assert_eq!(constants["blank"].as_u64(), Some(u64::from(BLANK)));
    assert_eq!(LOGIT_ROWS, BLANK as usize + 1);
    // α, C and D are visible through the bonuses: one phrase of depth 1 earns α·C, of depth 2 earns α·(C + D ln 2).
    let alpha = constants["alpha"].as_f64().unwrap();
    let context = constants["context_score"].as_f64().unwrap();
    let depth = constants["depth_scaling"].as_f64().unwrap();
    let graph = BiasGraph::new(&[Phrase {
        tokens: vec![7, 8],
        strength: 1.0,
    }])
    .unwrap();
    let first = graph.step(BiasState::ROOT, 7);
    assert_eq!(first.bonus, (alpha * context) as f32);
    assert_eq!(
        graph.step(first.state, 8).bonus,
        (alpha * (context + depth * 2f64.ln())) as f32
    );
}

#[test]
fn encode() {
    let vectors = vectors();
    let tokenizer = vocabulary(&vectors);
    let cases = section(&vectors, "encode");
    assert!(!cases.is_empty());
    for case in cases {
        let text = string(&case["text"]);
        assert_eq!(
            tokenizer.encode(text),
            tokens(&case["tokens"]),
            "encoding {text:?}"
        );
    }
}

#[test]
fn validation() {
    let vectors = vectors();
    let tokenizer = vocabulary(&vectors);
    let cases = section(&vectors, "validation");
    assert!(!cases.is_empty());
    for case in cases {
        let text = string(&case["text"]);
        let strength = case["strength"].as_f64().unwrap_or(1.0) as f32;
        match Entry::validate(text, strength, &tokenizer) {
            Ok(entry) => {
                assert_eq!(case["ok"], true, "{text:?} must be refused");
                assert_eq!(
                    entry.text(),
                    string(&case["normalized"]),
                    "normalizing {text:?}"
                );
                assert_eq!(entry.strength().to_bits(), strength.to_bits());
            }
            Err(error) => {
                assert_eq!(
                    case["ok"], false,
                    "{text:?} must be accepted, got {error:?}"
                );
                assert_eq!(
                    error_name(error),
                    string(&case["error"]),
                    "the error for {text:?}"
                );
            }
        }
    }
}

#[test]
fn phrases_section() {
    let vectors = vectors();
    let tokenizer = vocabulary(&vectors);
    let cases = section(&vectors, "phrases");
    assert!(!cases.is_empty());
    for case in cases {
        let name = string(&case["name"]);
        let entries: Vec<Entry> = case["entries"]
            .as_array()
            .unwrap()
            .iter()
            .map(|e| {
                let strength = e["strength"].as_f64().unwrap() as f32;
                Entry::validate(string(&e["text"]), strength, &tokenizer)
                    .expect("the vector's entries are valid")
            })
            .collect();
        // The vectors list phrases sorted by token sequence; the order is not part of the contract.
        let mut actual: Vec<(Vec<u32>, u32)> = phrases(&entries, &tokenizer)
            .into_iter()
            .map(|p| (p.tokens, p.strength.to_bits()))
            .collect();
        actual.sort();
        let mut expected: Vec<(Vec<u32>, u32)> = vector_phrases(&case["phrases"])
            .into_iter()
            .map(|p| (p.tokens, p.strength.to_bits()))
            .collect();
        expected.sort();
        assert_eq!(actual, expected, "phrases of {name}");
    }
}

#[test]
fn graph() {
    let vectors = vectors();
    let cases = section(&vectors, "graph");
    assert!(!cases.is_empty());
    for case in cases {
        let name = string(&case["name"]);
        let graph = BiasGraph::new(&vector_phrases(&case["phrases"]))
            .expect("the vector's phrases are valid");
        for step in case["steps"].as_array().unwrap() {
            let state = walk(&graph, step["path"].as_array().unwrap());
            let token = step["token"].as_u64().unwrap() as u32;
            let expected = step["bonus"].as_f64().unwrap() as f32;
            let actual = graph.step(state, token).bonus;
            // The vectors allow 1 ULP; this crate and the Mac compute the same f64 expression, so the bits agree.
            assert_eq!(
                actual.to_bits(),
                expected.to_bits(),
                "{name}: token {token} after {}: {actual} != {expected}",
                step["path"]
            );
        }
    }
}

#[test]
fn decision() {
    let vectors = vectors();
    let cases = section(&vectors, "decision");
    assert!(!cases.is_empty());
    for case in cases {
        let name = string(&case["name"]);
        let graph = BiasGraph::new(&vector_phrases(&case["phrases"]))
            .expect("the vector's phrases are valid");
        let state = walk(&graph, case["path"].as_array().unwrap());
        let mut logits = [-100.0f32; LOGIT_ROWS];
        for (row, value) in case["logits"].as_object().unwrap() {
            logits[row.parse::<usize>().unwrap()] = value.as_f64().unwrap() as f32;
        }
        let expected = case["expected_token"].as_u64().unwrap() as u32;
        assert_eq!(graph.decide(state, &logits), expected, "{name}");
    }
}

#[test]
fn casing() {
    let vectors = vectors();
    let cases = section(&vectors, "casing");
    assert!(!cases.is_empty());
    for case in cases {
        let entries: Vec<&str> = case["entries"]
            .as_array()
            .unwrap()
            .iter()
            .map(string)
            .collect();
        let table = CasingTable::new(entries.iter().copied());
        let transcript = string(&case["transcript"]);
        assert_eq!(
            table.apply(transcript),
            string(&case["expected"]),
            "{transcript:?} with {entries:?}"
        );
    }
}

/// Pin P6, observed where it matters: an ignored key loads exactly when it is valid. With `from`, the key is the
/// fold of an entry's text, and that entry and its key must save and load unchanged.
#[test]
fn keys() {
    let vectors = vectors();
    let cases = section(&vectors, "keys");
    assert!(!cases.is_empty());
    for case in cases {
        let key = string(&case["key"]);
        let valid = case["valid"].as_bool().unwrap();
        let file = serde_json::json!({"apps": [], "entries": [], "ignore": [key], "version": 1});
        let loads = common::loads(&serde_json::to_vec(&file).unwrap());
        assert_eq!(loads, valid, "ignore key {key:?}");
        if let Some(from) = case["from"].as_str() {
            assert_eq!(Key::of(from).as_str(), key, "fold of {from:?}");
            let file = serde_json::json!({
                "apps": [], "entries": [{"strength": 1.0, "text": from}], "ignore": [key], "version": 1
            });
            assert!(
                common::loads(&serde_json::to_vec(&file).unwrap()),
                "{from:?} and its key load"
            );
        }
    }
}
