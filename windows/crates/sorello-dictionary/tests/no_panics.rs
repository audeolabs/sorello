//! Every function that takes text, tokens, logits or file bytes returns rather than panics, whatever it is given.
//! A deterministic generator mixes the scalars the rules care about (spaces of every kind, combining marks, scalars
//! that fold to several, controls, edge punctuation, surrogates' neighbours, the last scalar) with arbitrary ones.

mod common;

use std::sync::Arc;

use common::{Scratch, tokenizer};
use sorello_dictionary::{
    AppId, BLANK, BiasGraph, BiasState, CasingTable, DictionaryStore, Edit, Entry, Key, LOGIT_ROWS,
    Phrase, PreparedDictionary, Tokenizer, phrases, strength_label,
};

struct Generator(u64);

impl Generator {
    fn next(&mut self) -> u64 {
        // xorshift64*
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    fn below(&mut self, bound: u64) -> u64 {
        self.next() % bound
    }

    fn char(&mut self) -> char {
        const INTERESTING: &[char] = &[
            ' ',
            '\t',
            '\n',
            '\u{a0}',
            '\u{3000}',
            '\u{2028}',
            '\u{301}',
            '\u{307}',
            'İ',
            'ß',
            'Σ',
            'ŉ',
            'ﬃ',
            'ǅ',
            '\u{0}',
            '\u{7}',
            '\u{80}',
            '.',
            '"',
            '«',
            '—',
            '…',
            '#',
            '_',
            '@',
            'a',
            'Z',
            '1',
            '▁',
            '\u{d7ff}',
            '\u{e000}',
            '\u{fffd}',
            '\u{10ffff}',
            '\u{1f600}',
            '\u{20000}',
        ];
        match self.below(3) {
            0 => INTERESTING[self.below(INTERESTING.len() as u64) as usize],
            1 => char::from_u32(0x20 + self.below(0x60) as u32).unwrap_or('a'),
            _ => char::from_u32(self.below(0x11_0000) as u32).unwrap_or('\u{fffd}'),
        }
    }

    fn text(&mut self, longest: u64) -> String {
        let length = self.below(longest + 1);
        (0..length).map(|_| self.char()).collect()
    }
}

#[test]
fn text_functions_never_panic() {
    let mut generator = Generator(0x5EED_0001);
    let tokenizer = tokenizer();
    for round in 0..4000 {
        let text = generator.text(if round % 10 == 0 { 400 } else { 40 });
        let _ = Key::of(&text);
        let _ = AppId::new(&text);
        let encoded = tokenizer.encode(&text);
        assert!(
            !encoded.is_empty(),
            "every text encodes to at least the word boundary"
        );
        let strength = f32::from_bits(generator.next() as u32);
        if let Ok(entry) = Entry::validate(&text, strength, &tokenizer) {
            let _ = phrases(&[entry], &tokenizer);
        }
        let _ = strength_label(strength);
    }
}

#[test]
fn casing_never_panics_and_keeps_text_it_cannot_match() {
    let mut generator = Generator(0x5EED_0002);
    for _ in 0..500 {
        let entries: Vec<String> = (0..generator.below(6))
            .map(|_| generator.text(12))
            .collect();
        let table = CasingTable::new(entries.iter().map(String::as_str));
        for _ in 0..8 {
            let transcript = generator.text(80);
            let restored = table.apply(&transcript);
            // Restoring replaces runs by entries with the same fold, so the fold never changes.
            assert_eq!(
                Key::of(&restored),
                Key::of(&transcript),
                "{transcript:?} with {entries:?}"
            );
        }
    }
}

#[test]
fn the_graph_never_panics() {
    let mut generator = Generator(0x5EED_0003);
    for _ in 0..300 {
        let list: Vec<Phrase> = (0..generator.below(8))
            .map(|_| Phrase {
                tokens: (0..generator.below(6))
                    .map(|_| generator.below(1100) as u32)
                    .collect(),
                strength: [0.25, 1.0, 8.0, 0.0, -1.0, f32::NAN, 1e30][generator.below(7) as usize],
            })
            .collect();
        let Ok(graph) = BiasGraph::new(&list) else {
            continue;
        };
        let mut state = BiasState::ROOT;
        for _ in 0..50 {
            let mut logits = [0.0f32; LOGIT_ROWS];
            for value in logits.iter_mut() {
                *value = f32::from_bits(generator.next() as u32);
            }
            let token = graph.decide(state, &logits);
            assert!(token <= BLANK);
            state = graph.step(state, generator.below(1100) as u32).state;
        }
    }
    // A state from another graph does not panic either.
    let big = BiasGraph::new(&[Phrase {
        tokens: (1..40).collect(),
        strength: 1.0,
    }])
    .unwrap();
    let deep = (1..40).fold(BiasState::ROOT, |s, t| big.step(s, t).state);
    let small = BiasGraph::new(&[]).unwrap();
    let _ = small.step(deep, 3);
    let _ = small.decide(deep, &[0.0; LOGIT_ROWS]);
}

#[test]
fn odd_vocabularies_never_panic() {
    let mut generator = Generator(0x5EED_0004);
    for _ in 0..200 {
        let pieces: Vec<String> = (0..generator.below(40))
            .map(|_| generator.text(4))
            .collect();
        let tokenizer = Tokenizer::from_pieces(&pieces).unwrap();
        for _ in 0..10 {
            let text = generator.text(30);
            let encoded = tokenizer.encode(&text);
            assert!(
                encoded
                    .iter()
                    .all(|&id| (id as usize) < pieces.len().max(1))
            );
            if let Ok(entry) = Entry::validate(&text, 1.0, &tokenizer) {
                let _ = PreparedDictionary::new(&[entry], &tokenizer);
            }
        }
    }
}

#[test]
fn loading_never_panics() {
    let mut generator = Generator(0x5EED_0005);
    let scratch = Scratch::new();
    let templates = [
        r#"{"apps":[],"entries":[{"strength":1,"text":"X"}],"ignore":[],"version":1}"#,
        r#"{"apps":[{"id":"X","name":"X"}],"entries":[{"apps":["X"],"strength":1,"text":"a"}],"ignore":["X"],"version":1}"#,
    ];
    for round in 0..300 {
        let bytes: Vec<u8> = if round % 3 == 0 {
            (0..generator.below(200))
                .map(|_| generator.next() as u8)
                .collect()
        } else {
            let text = serde_json::to_string(&generator.text(20)).unwrap();
            let template = templates[round % 2];
            template.replace("\"X\"", &text).into_bytes()
        };
        let file = scratch.file();
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, &bytes).unwrap();
        let (store, _) = DictionaryStore::open(&file, Some(Arc::new(tokenizer())));
        let _ = store.apply(Edit::Remove(Key::of("a")));
        let _ = store.snapshot(None);
        for entry in std::fs::read_dir(file.parent().unwrap()).unwrap() {
            std::fs::remove_file(entry.unwrap().path()).unwrap();
        }
    }
}
