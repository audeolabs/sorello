//! Nothing panics on any input: arbitrary Unicode in vocabulary pieces and words, absurd positions and ranges,
//! samples of every bit pattern, and every valid setting. A deterministic generator makes the inputs, so a failure
//! is reproducible from its round number.

mod support;

use sorello_chunk::{
    Chunk, ChunkLayout, Chunker, Compaction, HeardWord, MAX_PIECE_SAMPLES, SilenceCompactor, Step,
    Token, TranscriptAssembler, Transcription, words,
};
use support::{XorShift, split};

/// Scalars that stress Swift's string semantics: word-boundary pieces, white space of every kind, combining marks,
/// case mappings that change length or depend on context, clusters built from several scalars, and numbers and
/// symbols on either side of the alphanumeric line.
const AWKWARD: &[char] = &[
    '▁',
    ' ',
    '\u{a0}',
    '\u{3000}',
    '\t',
    '\n',
    '\r',
    '\u{2028}',
    '\u{2029}',
    '\u{85}',
    '\u{301}',
    '\u{307}',
    '\u{20dd}',
    '\u{200d}',
    '\u{fe0f}',
    'Σ',
    'σ',
    'ς',
    'İ',
    'ı',
    'ß',
    'ẞ',
    'ﬁ',
    'ŉ',
    '²',
    'Ⅻ',
    'ⅻ',
    'Ⓐ',
    'ⓐ',
    '½',
    '٣',
    '\u{600}',
    '\u{903}',
    'ᄀ',
    'ᅡ',
    'ᆨ',
    '가',
    '🇫',
    '🇷',
    '👍',
    '🏽',
    '\u{e0001}',
    '\u{10ffff}',
    '\u{fffd}',
    '\u{0}',
    '.',
    ',',
    '?',
    '!',
    '\'',
    '-',
    'a',
    'Z',
    '7',
];

fn text(random: &mut XorShift, longest: usize) -> String {
    (0..random.below(longest + 1))
        .map(|_| {
            if random.below(3) == 0 {
                // Any scalar at all, surrogates skipped.
                char::from_u32(random.below(0x11_0000) as u32).unwrap_or('\u{fffd}')
            } else {
                AWKWARD[random.below(AWKWARD.len())]
            }
        })
        .collect()
}

fn position(random: &mut XorShift) -> usize {
    match random.below(4) {
        0 => usize::MAX - random.below(1000),
        1 => random.next() as usize,
        _ => random.below(500_000),
    }
}

#[test]
fn words_never_panic() {
    let mut random = XorShift(0x5eed_0001);
    for round in 0..2000 {
        let vocabulary: Vec<String> = (0..random.below(20) + 1)
            .map(|_| text(&mut random, 6))
            .collect();
        let tokens: Vec<Token> = (0..random.below(30))
            .map(|_| Token {
                id: if random.below(50) == 0 {
                    random.below(100)
                } else {
                    random.below(vocabulary.len())
                },
                frame: if random.below(50) == 0 {
                    usize::MAX - random.below(10)
                } else {
                    random.below(200)
                },
            })
            .collect();
        let offset = if random.below(10) == 0 {
            position(&mut random)
        } else {
            random.below(1_000_000)
        };
        if let Ok(heard) = words(&tokens, &vocabulary, offset) {
            assert!(
                heard.iter().all(|word| !word.text.is_empty()),
                "round {round}: an empty word"
            );
        }
    }
}

#[test]
fn joining_never_panics() {
    let mut random = XorShift(0x5eed_0002);
    for _ in 0..1000 {
        let mut assembler = TranscriptAssembler::new();
        for _ in 0..random.below(5) {
            let near = random.below(3) == 0;
            let start = if near {
                usize::MAX - random.below(300_000)
            } else {
                random.below(700_000)
            };
            let end = if random.below(8) == 0 {
                position(&mut random)
            } else {
                start.saturating_add(random.below(300_000))
            };
            let chunk: Vec<HeardWord> = (0..random.below(12))
                .map(|_| {
                    let start = match random.below(3) {
                        0 => position(&mut random),
                        _ => start
                            .saturating_add(random.below(300_000))
                            .saturating_sub(random.below(10_000)),
                    };
                    HeardWord {
                        text: text(&mut random, 5),
                        start,
                    }
                })
                .collect();
            assembler.append(chunk, start..end);
        }
        let _ = assembler.text();
    }
}

#[test]
fn joining_words_heard_twice_never_panics() {
    // Overlapping chunks that share most of their words, so pairing and seams run on awkward text every round.
    let mut random = XorShift(0x5eed_0003);
    for _ in 0..1000 {
        let shared: Vec<String> = (0..random.below(8) + 1)
            .map(|_| text(&mut random, 4))
            .collect();
        let left: Vec<HeardWord> = shared
            .iter()
            .enumerate()
            .map(|(i, t)| HeardWord {
                text: t.clone(),
                start: 205_000 + 4000 * i,
            })
            .collect();
        let mut right = Vec::new();
        for (i, t) in shared.iter().enumerate() {
            if random.below(4) == 0 {
                continue;
            }
            let t = if random.below(3) == 0 {
                t.to_uppercase() + &text(&mut random, 2)
            } else {
                t.clone()
            };
            right.push(HeardWord {
                text: t,
                start: 205_000 + 4000 * i + random.below(8000),
            });
        }
        let mut assembler = TranscriptAssembler::new();
        assembler.append(left, 0..240_000);
        assembler.append(right, 208_000..448_000);
        let _ = assembler.text();
    }
}

fn samples(random: &mut XorShift, count: usize) -> Vec<f32> {
    (0..count)
        .map(|_| match random.below(6) {
            0 => f32::from_bits(random.next() as u32),
            1 => 0.0,
            2 => [
                f32::NAN,
                f32::INFINITY,
                f32::NEG_INFINITY,
                f32::MIN_POSITIVE / 4.0,
                f32::MAX,
            ][random.below(5)],
            _ => {
                (random.below(2001) as f32 - 1000.0) / 1000.0 * [1.0, 0.01, 0.0001][random.below(3)]
            }
        })
        .collect()
}

fn runs(random: &mut XorShift, count: usize) -> Vec<f32> {
    // Long runs of one kind, so speech, pauses and edges all occur.
    let mut out = Vec::new();
    while out.len() < count {
        let length = random.below(20_000) + 1;
        let block = match random.below(3) {
            0 => vec![0.0; length],
            1 => support::square(length, 0.1, 64),
            _ => samples(random, length.min(2000)),
        };
        out.extend(block);
    }
    out.truncate(count);
    out
}

#[test]
fn compaction_never_panics_and_never_adds_samples() {
    let mut random = XorShift(0x5eed_0004);
    for round in 0..300 {
        let margin = random.below(3000);
        let compaction = Compaction::new(margin, 2 * margin + random.below(3000)).expect("valid");
        let length = random.below(200_000);
        let input = runs(&mut random, length);
        let pattern: Vec<usize> = (0..random.below(4))
            .map(|_| random.below(5000) + 1)
            .collect();
        let mut compactor = SilenceCompactor::new(compaction);
        let mut output = 0;
        let mut emit = |piece: &[f32]| {
            assert!(
                !piece.is_empty() && piece.len() <= MAX_PIECE_SAMPLES,
                "round {round}: piece"
            );
            output += piece.len();
        };
        for part in split(&input, &pattern) {
            compactor.append(part, &mut emit);
        }
        compactor.finish(&mut emit);
        assert!(
            output <= input.len(),
            "round {round}: compaction added samples"
        );
    }
}

#[test]
fn chunking_and_transcription_never_panic() {
    let mut random = XorShift(0x5eed_0005);
    for round in 0..300 {
        let size = random.below(50_000) + 1;
        let layout = ChunkLayout::new(size, random.below(size / 2 + 1)).expect("valid");
        let length = random.below(150_000);
        let input = runs(&mut random, length);
        let pattern: Vec<usize> = (0..random.below(4))
            .map(|_| random.below(7000) + 1)
            .collect();

        let mut chunker = Chunker::new(layout);
        let mut emit = |chunk: Chunk| {
            assert!(
                !chunk.samples().is_empty() && chunk.samples().len() <= size,
                "round {round}: chunk size"
            );
        };
        for part in split(&input, &pattern) {
            chunker.append(part, &mut emit);
        }
        chunker.finish(&mut emit);

        let compaction = (random.below(2) == 0).then_some(Compaction::DEFAULT);
        // Ended at once, or a chunk at a time as the engine does.
        let stepwise = random.below(2) == 0;
        // Random words for every chunk, and now and then a failure, which ends the round's transcription.
        let mut recognise = |chunk: &Chunk| {
            if random.below(50) == 0 {
                return Err(());
            }
            Ok((0..random.below(6))
                .map(|_| HeardWord {
                    text: text(&mut random, 4),
                    start: chunk.start() + random.below(size),
                })
                .collect::<Vec<_>>())
        };
        let mut transcription = Some(Transcription::new(layout, compaction));
        for part in split(&input, &pattern) {
            transcription = transcription.and_then(|t| t.append(part, &mut recognise).ok());
        }
        match transcription {
            Some(transcription) if !stepwise => {
                let _ = transcription.finish(&mut recognise);
            }
            Some(transcription) => {
                let mut step = transcription.end();
                while let Step::More(finishing) = step {
                    match finishing.step(&mut recognise) {
                        Ok(next) => step = next,
                        Err(()) => break,
                    }
                }
            }
            None => {}
        }
    }
}
