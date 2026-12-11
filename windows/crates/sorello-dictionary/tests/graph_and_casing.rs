//! The bias graph, its decision rule, casing restoration and what a snapshot prepares (DESIGN §1.2, §1.4, §3.6).
//! Ported from the Mac's `GraphTests` and `EngineTests.graphCache`, through the public interface.

mod common;

use std::sync::Arc;

use common::{Scratch, app, entry, id, tokenizer};
use sorello_dictionary::{
    BLANK, BiasGraph, BiasState, CasingTable, DictionarySnapshot, DictionaryStore, Edit, Key,
    LOGIT_ROWS, Phrase, PreparedCache, PreparedDictionary, Tokenizer, phrases,
};

fn phrase(tokens: &[u32], strength: f32) -> Phrase {
    Phrase {
        tokens: tokens.to_vec(),
        strength,
    }
}

fn own(sigma: f64, depth: f64) -> f64 {
    sigma * (1.0 + 3.0 * depth.ln())
}

fn expected(score: f64) -> f32 {
    (1.414 * score) as f32
}

fn bonus(graph: &BiasGraph, path: &[u32], token: u32) -> f32 {
    let state = path
        .iter()
        .fold(BiasState::ROOT, |state, &t| graph.step(state, t).state);
    graph.step(state, token).bonus
}

fn logits(values: &[(usize, f32)]) -> [f32; LOGIT_ROWS] {
    let mut logits = [-100.0; LOGIT_ROWS];
    for &(row, value) in values {
        logits[row] = value;
    }
    logits
}

#[test]
fn graph_hand_cases() {
    let g1 = BiasGraph::new(&[phrase(&[1, 2, 3], 1.0)]).unwrap();
    assert_eq!(bonus(&g1, &[], 1), expected(own(1.0, 1.0)));
    assert_eq!(bonus(&g1, &[1], 2), expected(own(1.0, 2.0)));
    assert_eq!(bonus(&g1, &[1, 2], 3), expected(own(1.0, 3.0)));
    assert_eq!(bonus(&g1, &[], 9), 0.0);

    let g2 = BiasGraph::new(&[phrase(&[1, 2, 3], 0.25), phrase(&[2, 3], 4.0)]).unwrap();
    assert_eq!(
        bonus(&g2, &[1], 2),
        expected(own(0.25, 2.0).max(own(4.0, 1.0)))
    );
    assert_eq!(
        bonus(&g2, &[1, 2], 3),
        expected(own(0.25, 3.0).max(own(4.0, 2.0)))
    );
    let reversed = BiasGraph::new(&[phrase(&[2, 3], 4.0), phrase(&[1, 2, 3], 0.25)]).unwrap();
    assert_eq!(
        bonus(&reversed, &[1, 2], 3),
        bonus(&g2, &[1, 2], 3),
        "phrase order does not matter"
    );

    // The blank keeps the state and earns nothing.
    let g4 = BiasGraph::new(&[phrase(&[1, 2], 1.0)]).unwrap();
    let after_one = g4.step(BiasState::ROOT, 1).state;
    let blank = g4.step(after_one, BLANK);
    assert_eq!((blank.state, blank.bonus), (after_one, 0.0));
    assert_eq!(bonus(&g4, &[1, BLANK], 2), expected(own(1.0, 2.0)));
    assert_eq!(bonus(&g4, &[1, 7], 2), 0.0, "another token resets");
    // A token above the blank is one no phrase holds.
    let beyond = g4.step(after_one, 5000);
    assert_eq!((beyond.state, beyond.bonus), (BiasState::ROOT, 0.0));

    // Failure transitions land on the longest suffix state.
    let suffix = BiasGraph::new(&[phrase(&[1, 2, 3], 1.0), phrase(&[2, 3, 4], 1.0)]).unwrap();
    assert_eq!(bonus(&suffix, &[1, 2, 3], 4), expected(own(1.0, 3.0)));

    for invalid in [
        vec![phrase(&[1024], 1.0)],
        vec![phrase(&[], 1.0)],
        vec![phrase(&[1], f32::NAN)],
        vec![phrase(&[1], f32::INFINITY)],
        vec![phrase(&[1], 0.0)],
        vec![phrase(&[1], -1.0)],
    ] {
        assert!(BiasGraph::new(&invalid).is_err(), "{invalid:?} is refused");
    }
    let refused = BiasGraph::new(&[phrase(&[1], 1.0), phrase(&[1, 9999], 1.0)]).unwrap_err();
    assert_eq!(refused.index, 1, "the error names the phrase");

    let empty = BiasGraph::new(&[]).unwrap();
    assert_eq!(empty.step(BiasState::ROOT, 3).bonus, 0.0);
}

#[test]
fn decision_hand_cases() {
    let d1 = BiasGraph::new(&[phrase(&[1], 1.0)]).unwrap();
    let d2 = BiasGraph::new(&[phrase(&[1], 2.0)]).unwrap();
    let empty = BiasGraph::new(&[]).unwrap();
    let values = logits(&[(1024, 5.0), (1, 3.0)]);
    assert_eq!(d1.decide(BiasState::ROOT, &values), 1024);
    assert_eq!(d2.decide(BiasState::ROOT, &values), 1);
    assert_eq!(empty.decide(BiasState::ROOT, &values), 1024);
    // The first maximum wins.
    assert_eq!(
        empty.decide(BiasState::ROOT, &logits(&[(1, 1.0), (2, 1.0)])),
        1
    );
    assert_eq!(empty.decide(BiasState::ROOT, &[0.0; LOGIT_ROWS]), 0);
}

/// Ruling E8: a phrase has at most 256 tokens, and ln(d) comes from a fixed table (decoder spec, Appendix A), never
/// from the platform's `log`. The spot values are the appendix's bit patterns.
#[test]
fn bonuses_use_the_fixed_ln_table_up_to_256_tokens() {
    let longest: Vec<u32> = (0..256).collect();
    let mut too_long = longest.clone();
    too_long.push(256);
    let refused = BiasGraph::new(&[phrase(&[1], 1.0), phrase(&too_long, 1.0)]).unwrap_err();
    assert_eq!(refused.index, 1, "a phrase of 257 tokens is refused");

    let table = [
        (1, 0x0000000000000000u64),
        (2, 0x3fe62e42fefa39ef),
        (3, 0x3ff193ea7aad030b),
        (7, 0x3fff2272ae325a57),
        (64, 0x4010a2b23f3bab73),
        (100, 0x40126bb1bbb55516),
        (201, 0x401536958fd351f0),
        (255, 0x40162a40fda3e3cc),
        (256, 0x40162e42fefa39ef),
    ];
    for strength in [1.0f32, 0.25, 8.0] {
        let graph = BiasGraph::new(&[phrase(&longest, strength)]).unwrap();
        let mut state = BiasState::ROOT;
        let mut earned = Vec::with_capacity(longest.len());
        for &token in &longest {
            let step = graph.step(state, token);
            earned.push(step.bonus);
            state = step.state;
        }
        for (depth, bits) in table {
            let ln = f64::from_bits(bits);
            let score = f64::from(strength) * (1.0 + 3.0 * ln);
            assert_eq!(
                earned[depth - 1].to_bits(),
                expected(score).to_bits(),
                "depth {depth} at strength {strength}"
            );
        }
    }
}

/// The decoder spec's rule (part 3, sections 5 and 7.4): strict `>` from −∞ with row 0 as the start, so a NaN never
/// wins, not even in row 0.
#[test]
fn a_nan_logit_never_wins() {
    let graph = BiasGraph::new(&[phrase(&[9], 1.0)]).unwrap();
    let empty = BiasGraph::new(&[]).unwrap();
    let mut values = logits(&[(5, 1.0)]);
    values[0] = f32::NAN;
    assert_eq!(empty.decide(BiasState::ROOT, &values), 5);
    assert_eq!(graph.decide(BiasState::ROOT, &values), 5);
    values[9] = 0.5;
    assert_eq!(
        graph.decide(BiasState::ROOT, &values),
        9,
        "0.5 + 1.414 beats 1"
    );
    values[9] = f32::NAN;
    assert_eq!(
        graph.decide(BiasState::ROOT, &values),
        5,
        "a biased NaN loses too"
    );
    assert_eq!(
        graph.decide(BiasState::ROOT, &[f32::NAN; LOGIT_ROWS]),
        0,
        "nothing beats −∞"
    );
    assert_eq!(
        graph.decide(BiasState::ROOT, &[f32::NEG_INFINITY; LOGIT_ROWS]),
        0
    );
}

/// `decide` equals the plain rule — every row's f64 logit plus its step bonus, the first maximum winning — across
/// failure chains, overlapping bonuses and exact ties.
#[test]
fn decide_is_the_plain_argmax() {
    let graph = BiasGraph::new(&[
        phrase(&[1, 2, 3], 1.0),
        phrase(&[2, 3, 4], 2.0),
        phrase(&[3, 4], 0.5),
        phrase(&[2], 1.41),
        phrase(&[10, 20, 30], 4.0),
        phrase(&[20, 30], 2.83),
    ])
    .unwrap();
    let reference = |state: BiasState, logits: &[f32; LOGIT_ROWS]| {
        let value = |row: usize| {
            let bonus = if row as u32 == BLANK {
                0.0
            } else {
                graph.step(state, row as u32).bonus
            };
            f64::from(logits[row]) + f64::from(bonus)
        };
        let mut best = 0;
        for row in 1..LOGIT_ROWS {
            if value(row) > value(best) {
                best = row;
            }
        }
        best as u32
    };
    let walk = |path: &[u32]| {
        path.iter()
            .fold(BiasState::ROOT, |s, &t| graph.step(s, t).state)
    };
    let states = [
        walk(&[]),
        walk(&[1]),
        walk(&[1, 2]),
        walk(&[1, 2, 3]),
        walk(&[10, 20]),
    ];
    let for_two = graph.step(BiasState::ROOT, 2).bonus;
    let ties = [
        logits(&[(5, 10.0), (2, 10.0 - for_two)]),
        logits(&[(0, 10.0), (2, 10.0 - for_two)]),
        logits(&[(2, 10.0), (1, 10.0)]),
        logits(&[(1024, 10.0), (2, 10.0 - for_two)]),
    ];
    for values in &ties {
        for &state in &states {
            assert_eq!(graph.decide(state, values), reference(state, values));
        }
    }
    let mut seed: u64 = 0xCAFE_BABE_1234_5678;
    for _ in 0..25 {
        let mut values = [0.0f32; LOGIT_ROWS];
        for value in &mut values {
            seed = seed
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            *value = ((seed >> 42) % 400) as f32 / 10.0 - 20.0;
        }
        for &state in &states {
            assert_eq!(graph.decide(state, &values), reference(state, &values));
        }
    }
}

#[test]
fn surfaces_and_phrases() {
    let tokenizer = tokenizer();
    let encoded = |texts: &[&str]| {
        texts
            .iter()
            .map(|t| tokenizer.encode(t))
            .collect::<Vec<_>>()
    };
    let tokens = |entries: &[sorello_dictionary::Entry]| {
        phrases(entries, &tokenizer)
            .into_iter()
            .map(|p| p.tokens)
            .collect::<Vec<_>>()
    };
    // The text, its fold, upper1, and each word through upper1, without repeats, in that order.
    assert_eq!(
        tokens(&[entry("new York city", 1.0)]),
        encoded(&[
            "new York city",
            "new york city",
            "New York city",
            "New York City"
        ])
    );
    assert_eq!(
        tokens(&[entry("kubernetes", 1.0)]),
        encoded(&["kubernetes", "Kubernetes"])
    );
    // The same sequence from two entries keeps the larger strength, in first-seen order.
    let shared = phrases(
        &[
            entry("Plexa", 1.0),
            entry("plexa x", 2.0),
            entry("PLEXA", 4.0),
        ],
        &tokenizer,
    );
    let strength = |text: &str| {
        shared
            .iter()
            .find(|p| p.tokens == tokenizer.encode(text))
            .unwrap()
            .strength
    };
    assert_eq!(strength("Plexa"), 1.0);
    assert_eq!(
        strength("plexa"),
        4.0,
        "the fold of PLEXA is the fold of Plexa"
    );
    assert_eq!(strength("Plexa X"), 2.0);
    assert_eq!(shared[0].tokens, tokenizer.encode("Plexa"));
    assert_eq!(
        shared.len(),
        6,
        "Plexa, plexa, plexa x, Plexa x, Plexa X, PLEXA"
    );
    assert!(phrases(&[], &tokenizer).is_empty());

    // An unencodable surface is skipped, never the whole entry.
    let lower_only = Tokenizer::from_pieces(&["<unk>", "▁", "k", "u", "b", "e"]).unwrap();
    let kube = sorello_dictionary::Entry::validate("kube", 1.0, &lower_only).unwrap();
    assert_eq!(phrases(&[kube], &lower_only).len(), 1);
}

#[test]
fn casing_hand_cases() {
    let cases: &[(&[&str], &str, &str)] = &[
        (
            &["NixOS"],
            "i installed nixos on my laptop.",
            "i installed NixOS on my laptop.",
        ),
        (
            &["iPhone"],
            "Iphone is new. my iphone works",
            "iPhone is new. my iPhone works",
        ),
        (&["kubectl"], "Kubectl get pods", "Kubectl get pods"),
        (
            &["New York", "New York City"],
            "i live in new york city now",
            "i live in New York City now",
        ),
        (
            &["Rust"],
            "trusty rust_lang rust.",
            "trusty rust_lang Rust.",
        ),
        // Multi-word entries match single ASCII spaces only.
        (
            &["New York"],
            "new  york and new\tyork",
            "new  york and new\tyork",
        ),
        // A combining mark after the match is a word character.
        (&["Rust"], "rust\u{301} rust", "rust\u{301} Rust"),
        // Replaced text is never rescanned; ties at equal length go by scalar order.
        (&["AB", "Ab"], "ab", "AB"),
        // "İ" folds to two scalars; a transcript scalar's fold is taken whole or not at all.
        (&["İzmir"], "i\u{307}zmir and İZMIR", "İzmir and İzmir"),
        (&["İ"], "i\u{307}x i\u{307}", "i\u{307}x İ"),
        (&["Xi"], "xİ xi", "xİ Xi"),
        // Longest first by the scalars of the entry text, not of its fold.
        (&["Xİ", "xI\u{307}"], "xi\u{307}", "xI\u{307}"),
        // Entries that start with a character that is not a word character.
        (
            &[".NET"],
            ".net and asp.net, (.Net)",
            ".NET and asp.net, (.NET)",
        ),
        (
            &["@MainActor", "C#"],
            "@mainactor func; c# and c#x",
            "@MainActor func; C# and c#x",
        ),
        (&[".NET", "NET"], ".net net", ".NET NET"),
        // Entries sharing their first words: the longest that matches wins, and a match ends at a word's end.
        (
            &["New York", "New York City", "New Yorker", "Newark"],
            "new yorker, new york city, new york. newark new yorkers",
            "New Yorker, New York City, New York. Newark new yorkers",
        ),
        (&["NixOS"], "", ""),
        (&[], "nixos", "nixos"),
        (&[""], "nixos", "nixos"),
    ];
    for (entries, input, output) in cases {
        let table = CasingTable::new(entries.iter().copied());
        assert_eq!(table.apply(input), *output, "{input:?} with {entries:?}");
        assert_eq!(
            table.apply(input),
            *output,
            "a table restores any number of transcripts"
        );
    }
}

#[test]
fn prepared_dictionary() {
    let tokenizer = tokenizer();
    let none = PreparedDictionary::new(&[], &tokenizer);
    assert!(
        none.graph().is_none(),
        "no entries, no graph: decoding takes the unbiased path"
    );
    assert_eq!(none.restore_casing("nixos"), "nixos");

    let prepared =
        PreparedDictionary::new(&[entry("NixOS", 2.0), entry("kubectl", 1.0)], &tokenizer);
    let graph = prepared.graph().expect("encodable entries make a graph");
    let direct = BiasGraph::new(&phrases(
        &[entry("NixOS", 2.0), entry("kubectl", 1.0)],
        &tokenizer,
    ))
    .unwrap();
    for probe in ["NixOS", "nixos", "Kubectl", "plexa"] {
        let (mut a, mut b) = (BiasState::ROOT, BiasState::ROOT);
        for token in tokenizer.encode(probe) {
            let (x, y) = (graph.step(a, token), direct.step(b, token));
            assert_eq!(x.bonus.to_bits(), y.bonus.to_bits(), "{probe}");
            (a, b) = (x.state, y.state);
        }
    }
    assert_eq!(
        prepared.restore_casing("i run nixos and kubectl"),
        "i run NixOS and kubectl"
    );

    // Entries none of whose surfaces encode make no graph either.
    let latin = Tokenizer::from_pieces(&["<unk>", "▁", "a"]).unwrap();
    assert!(
        PreparedDictionary::new(&[entry("b", 1.0)], &latin)
            .graph()
            .is_none()
    );
}

#[test]
fn prepared_cache() {
    // Snapshots from one store: each app limited to its own word, so each has a snapshot of its own.
    let tokenizer = tokenizer();
    let scratch = Scratch::new();
    let (store, _) = DictionaryStore::open(scratch.file(), Some(Arc::new(tokenizer.clone())));
    for name in ["chat.exe", "a.exe", "b.exe", "c.exe"] {
        store.apply(Edit::RegisterApp(app(name, name))).unwrap();
        let word = format!("Zx{}", name.trim_end_matches(".exe"));
        store
            .apply(Edit::Save {
                text: word,
                strength: 1.0,
                apps: [id(name)].into(),
                replacing: None,
            })
            .unwrap();
    }
    store
        .apply(Edit::Save {
            text: "NixOS".into(),
            strength: 1.0,
            apps: Default::default(),
            replacing: None,
        })
        .unwrap();
    let first = store.revision();
    let snapshot = |revision: u64, app: Option<&str>| {
        assert_eq!(store.revision(), revision);
        store.snapshot(app.map(id).as_ref())
    };
    let mut cache = PreparedCache::new();

    let global = cache.prepare(&snapshot(first, None), &tokenizer);
    assert!(
        Arc::ptr_eq(&global, &cache.prepare(&snapshot(first, None), &tokenizer)),
        "made once per revision and app"
    );
    let chat = cache.prepare(&snapshot(first, Some("chat.exe")), &tokenizer);
    assert!(!Arc::ptr_eq(&global, &chat), "each app has its own");

    // Four are kept, the least recently used dropped first.
    for app in ["a.exe", "b.exe"] {
        cache.prepare(&snapshot(first, Some(app)), &tokenizer);
    }
    assert!(
        Arc::ptr_eq(&global, &cache.prepare(&snapshot(first, None), &tokenizer)),
        "global is used again"
    );
    cache.prepare(&snapshot(first, Some("c.exe")), &tokenizer);
    assert!(
        !Arc::ptr_eq(
            &chat,
            &cache.prepare(&snapshot(first, Some("chat.exe")), &tokenizer)
        ),
        "chat was dropped"
    );
    assert!(Arc::ptr_eq(
        &global,
        &cache.prepare(&snapshot(first, None), &tokenizer)
    ));

    // A new revision drops everything made for the old one.
    store.apply(Edit::Remove(Key::of("zxa"))).unwrap();
    let newer = cache.prepare(&snapshot(first + 1, None), &tokenizer);
    assert!(!Arc::ptr_eq(&global, &newer));

    // An empty snapshot has no graph.
    assert!(
        cache
            .prepare(&DictionarySnapshot::empty(), &tokenizer)
            .graph()
            .is_none()
    );
    assert!(
        cache
            .prepare(&DictionarySnapshot::new(3, Vec::new(), None), &tokenizer)
            .graph()
            .is_none()
    );
}
