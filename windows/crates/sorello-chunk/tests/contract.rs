//! What a caller of the public API can rely on beyond the shared vectors: settings are checked when made, the
//! transcription hands each chunk to the recogniser once, in order, as soon as it is complete, and a failure ends
//! it with the caller's own error. Where the vectors leave a rule of the Mac's open, the expected values here came
//! from running the Mac's Swift on the same input.

mod support;

use std::convert::Infallible;
use std::ops::Range;

use sorello_chunk::{
    CHUNK_OVERLAP_SAMPLES, CHUNK_SAMPLES, Chunk, ChunkLayout, Chunker, Compaction, CompactionError,
    Finishing, HeardWord, LayoutError, MAX_PIECE_SAMPLES, SAMPLE_RATE, SAMPLES_PER_ENCODER_FRAME,
    SilenceCompactor, Step, Token, TranscriptAssembler, Transcription, WordsError, words,
};
use support::stepwise::transcribe_stepwise;
use support::{fake_words, noise, same, split, square, transcribe};

fn seconds(s: f64) -> usize {
    (s * SAMPLE_RATE as f64) as usize
}

fn speech(s: f64) -> Vec<f32> {
    square(seconds(s), 0.1, 64)
}

fn zeros(s: f64) -> Vec<f32> {
    vec![0.0; seconds(s)]
}

fn word(text: &str, start: usize) -> HeardWord {
    HeardWord {
        text: text.to_owned(),
        start,
    }
}

fn compact(input: &[f32], compaction: Compaction) -> Vec<f32> {
    let mut compactor = SilenceCompactor::new(compaction);
    let mut output = Vec::new();
    compactor.append(input, |piece| output.extend_from_slice(piece));
    compactor.finish(|piece| output.extend_from_slice(piece));
    output
}

// Settings.

#[test]
fn a_layout_needs_a_sample_and_at_most_half_the_chunk_shared() {
    assert_eq!(ChunkLayout::new(0, 0), Err(LayoutError::EmptyChunk));
    assert_eq!(ChunkLayout::new(10, 6), Err(LayoutError::OverlapOverHalf));
    assert_eq!(ChunkLayout::new(11, 6), Err(LayoutError::OverlapOverHalf));
    let layout = ChunkLayout::new(10, 5).expect("half is allowed");
    assert_eq!((layout.size(), layout.overlap()), (10, 5));
    assert!(ChunkLayout::new(1, 0).is_ok());
    assert!(ChunkLayout::new(usize::MAX, usize::MAX / 2).is_ok());
    assert_eq!(
        ChunkLayout::new(usize::MAX, usize::MAX / 2 + 1),
        Err(LayoutError::OverlapOverHalf)
    );
}

#[test]
fn a_kept_pause_must_hold_both_margins() {
    assert_eq!(
        Compaction::new(100, 199),
        Err(CompactionError::PauseShorterThanMargins)
    );
    let compaction = Compaction::new(100, 200).expect("exactly two margins is allowed");
    assert_eq!(
        (compaction.margin(), compaction.interior_pause()),
        (100, 200)
    );
    assert!(Compaction::new(0, 0).is_ok());
    assert_eq!(
        Compaction::new(usize::MAX, usize::MAX),
        Err(CompactionError::PauseShorterThanMargins)
    );
    assert_eq!(
        (
            Compaction::DEFAULT.margin(),
            Compaction::DEFAULT.interior_pause()
        ),
        (4800, 12_800)
    );
}

#[test]
fn errors_describe_themselves() {
    for message in [
        LayoutError::EmptyChunk.to_string(),
        LayoutError::OverlapOverHalf.to_string(),
        CompactionError::PauseShorterThanMargins.to_string(),
        WordsError::TokenOutsideVocabulary.to_string(),
        WordsError::PositionOverflow.to_string(),
    ] {
        assert!(!message.is_empty());
    }
}

// The compactor.

#[test]
fn a_whole_recording_appended_at_once_is_handed_on_in_bounded_pieces() {
    for (input, expected) in [
        (speech(60.0), speech(60.0)),
        (
            [zeros(3.0), speech(60.0), zeros(3.0)].concat(),
            [zeros(0.3), speech(60.0), zeros(0.3)].concat(),
        ),
        (zeros(60.0), zeros(60.0)),
    ] {
        let mut compactor = SilenceCompactor::new(Compaction::DEFAULT);
        let mut pieces: Vec<Vec<f32>> = Vec::new();
        compactor.append(&input, |piece| pieces.push(piece.to_vec()));
        compactor.finish(|piece| pieces.push(piece.to_vec()));
        assert!(pieces.len() >= expected.len() / MAX_PIECE_SAMPLES);
        assert!(
            pieces
                .iter()
                .all(|piece| !piece.is_empty() && piece.len() <= MAX_PIECE_SAMPLES)
        );
        assert!(same(&pieces.concat(), &expected));
    }
}

#[test]
fn speech_and_short_pauses_pass_through_and_long_pauses_are_cut_to_the_kept_pause() {
    let compaction = Compaction::new(seconds(0.2), seconds(1.0)).expect("valid");
    let (first, second) = (speech(1.0), square(seconds(1.0), 0.1, 32));
    // Silence-level noise shows which part of a pause is kept.
    for length in [
        seconds(0.1),
        seconds(1.0) - 160,
        seconds(1.0),
        seconds(1.0) + 160,
        seconds(8.0),
    ] {
        let gap = noise(length, 0.0001, 13);
        let kept = if length <= seconds(1.0) {
            gap.clone()
        } else {
            [&gap[..seconds(0.5)], &gap[length - seconds(0.5)..]].concat()
        };
        let input = [zeros(4.0), first.clone(), gap, second.clone(), zeros(4.0)].concat();
        let expected = [zeros(0.2), first.clone(), kept, second.clone(), zeros(0.2)].concat();
        assert!(
            same(&compact(&input, compaction), &expected),
            "pause of {length} samples"
        );
    }
}

#[test]
fn a_recording_without_speech_reaches_the_model_unchanged() {
    for input in [
        vec![],
        zeros(5.0),
        noise(seconds(5.0), 0.001, 9),
        vec![0.5],
        zeros(0.077),
    ] {
        assert!(same(&compact(&input, Compaction::DEFAULT), &input));
    }
}

#[test]
fn samples_that_are_not_finite_reach_the_model() {
    let mut gap = zeros(3.0);
    gap[seconds(1.5)] = f32::NAN;
    gap[seconds(2.0)] = f32::INFINITY;
    let output = compact(
        &[speech(1.0), gap, speech(1.0)].concat(),
        Compaction::DEFAULT,
    );
    assert_eq!(output.iter().filter(|s| s.is_nan()).count(), 1);
    assert_eq!(output.iter().filter(|s| s.is_infinite()).count(), 1);
}

/// `frames` frames whose level is `db` dB: samples alternating `±a` with `a² = 10^(db / 10)`, so every frame has the
/// same energy.
fn level(db: f64, frames: usize) -> Vec<f32> {
    let a = 10f64.powf(db / 20.0) as f32;
    (0..frames * 160)
        .map(|i| if i % 2 == 0 { a } else { -a })
        .collect()
}

/// Whether the compactor heard speech in `input`. A recording without speech reaches the model unchanged, and every
/// input here ends in a second of digital silence, which speech would cut to the margin.
fn heard_speech(input: &[f32]) -> bool {
    !same(&compact(input, Compaction::DEFAULT), input)
}

fn then_silence(parts: &[Vec<f32>]) -> Vec<f32> {
    [parts.concat(), zeros(1.0)].concat()
}

#[test]
fn speech_starts_more_than_10_db_over_a_floor_that_starts_at_minus_40() {
    assert!(heard_speech(&then_silence(&[level(-29.9, 1)])));
    assert!(!heard_speech(&then_silence(&[level(-30.1, 1)])));
}

#[test]
fn a_frame_exactly_at_the_onset_level_is_not_speech() {
    // Two frames on either side of -30 dB, the first onset level, found by search and checked against the Mac's
    // Swift: the first's mean square is 0.0010000000000000002 and its level exactly -30.0; the second's is
    // 0.0010000000000000007, level -29.999999999999996. Only a log10 that rounds correctly at 0.001 tells them
    // apart, so on Windows this is the test that the C runtime's log10 decides as the Mac's does.
    let frame = |third: u32| {
        let mut frame = vec![0.0; 160];
        frame[..3].copy_from_slice(&[
            f32::from_bits(0x3ecc_cccc),
            f32::from_bits(0x3910_d0c1),
            f32::from_bits(third),
        ]);
        frame
    };
    let at = then_silence(&[zeros(1.0), frame(0x33a2_c6a1)]);
    let over = then_silence(&[zeros(1.0), frame(0x33a3_f381)]);
    assert!(!heard_speech(&at));
    assert!(heard_speech(&over));
    assert_eq!(compact(&over, Compaction::DEFAULT).len(), 4800 + 160 + 4800);
}

#[test]
fn digital_silence_leaves_the_noise_floor_alone() {
    // Had the silence lowered the floor to -70 dB, the quiet tone after it would be speech.
    assert!(!heard_speech(&then_silence(&[
        zeros(1.0),
        level(-55.0, 100)
    ])));
}

#[test]
fn the_noise_floor_never_falls_below_minus_70() {
    let quiet = level(-90.0, 50);
    assert!(heard_speech(&then_silence(&[
        quiet.clone(),
        level(-59.9, 1)
    ])));
    assert!(!heard_speech(&then_silence(&[quiet, level(-60.1, 1)])));
}

#[test]
fn outside_speech_the_noise_floor_rises_3_db_a_second() {
    // From -70 dB, 100 frames of a -65 dB tone raise the floor to -67 dB, so onset is then -57 dB.
    let rising = [level(-90.0, 50), level(-65.0, 100)].concat();
    assert!(heard_speech(&then_silence(&[
        rising.clone(),
        level(-56.95, 1)
    ])));
    assert!(!heard_speech(&then_silence(&[rising, level(-57.05, 1)])));
}

#[test]
fn a_frame_level_with_the_floor_lets_it_rise() {
    // Under a steady tone the floor reaches the tone's level, then alternates: a frame level with the floor is not
    // lower than it, so the floor rises 0.03 dB, and the next frame brings it back. So exactly one of two
    // consecutive probes 10.015 dB over the tone is speech.
    let probe = |frames| {
        heard_speech(&then_silence(&[
            level(-90.0, 50),
            level(-65.0, frames),
            level(-54.985, 1),
        ]))
    };
    assert_eq!((probe(300), probe(301)), (true, false));
}

#[test]
fn an_odd_kept_pause_keeps_its_shorter_half_first() {
    let compaction = Compaction::new(100, 1001).expect("valid");
    let speech = speech(1.0);
    // A silent gap whose samples say where they came from.
    let gap: Vec<f32> = (1..=8000).map(|i| i as f32 * 1e-9).collect();
    let output = compact(
        &[speech.clone(), gap.clone(), speech.clone()].concat(),
        compaction,
    );
    let kept = [&gap[..500], &gap[8000 - 501..]].concat();
    assert!(same(&output, &[speech.clone(), kept, speech].concat()));
}

// The chunker.

#[test]
fn a_chunk_is_handed_on_as_soon_as_its_last_sample_arrives() {
    let mut chunker = Chunker::new(ChunkLayout::new(10, 3).expect("valid"));
    let mut chunks: Vec<[usize; 2]> = Vec::new();
    let mut take = |chunker: &mut Chunker, count: usize| {
        chunker.append(&vec![0.5; count], |chunk| {
            chunks.push([chunk.start(), chunk.samples().len()]);
        });
        chunks.clone()
    };
    assert!(take(&mut chunker, 9).is_empty());
    assert_eq!(take(&mut chunker, 1), [[0, 10]]);
    assert_eq!(take(&mut chunker, 6), [[0, 10]]);
    assert_eq!(take(&mut chunker, 1), [[0, 10], [7, 10]]);
}

// Words.

#[test]
fn every_kind_of_white_space_ends_a_word() {
    let vocabulary: Vec<String> = [
        "▁one",
        "\ttwo",
        "\u{3000}three",
        "\r\nfour",
        "\u{2029}five",
        "▁",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    let tokens: Vec<Token> = (0..6).map(|id| Token { id, frame: id }).collect();
    let heard = words(&tokens, &vocabulary, 0).expect("valid tokens");
    let frame = SAMPLES_PER_ENCODER_FRAME;
    assert_eq!(
        heard,
        vec![
            word("one", 0),
            word("two", frame),
            word("three", 2 * frame),
            word("four", 3 * frame),
            word("five", 4 * frame)
        ]
    );
}

#[test]
fn a_boundary_mark_is_a_space_unless_the_next_scalar_extends_it() {
    // Before a joiner or a spacing mark, and after a prepended mark, `▁` is a space although it makes one grapheme
    // cluster with them; before a variation selector or an emoji modifier, as before an accent, it stays.
    let frame = 2 * SAMPLES_PER_ENCODER_FRAME;
    for (piece, expected) in [
        ("\u{600}\u{2581}a", vec!["\u{600} a"]),
        ("a\u{2581}\u{200D}b", vec!["a", "b"]),
        ("a\u{2581}\u{903}b", vec!["a", "b"]),
        ("a\u{2581}\u{FE0F}b", vec!["a\u{2581}\u{FE0F}b"]),
        ("\u{2581}\u{1F3FD}z", vec!["\u{2581}\u{1F3FD}z"]),
        // A cluster that starts with white space is white space, and its accent goes with it.
        ("x\u{a0}\u{301}y", vec!["x", "y"]),
    ] {
        let heard = words(&[Token { id: 0, frame: 2 }], &[piece.to_owned()], 0).expect("valid");
        let expected: Vec<HeardWord> = expected.into_iter().map(|text| word(text, frame)).collect();
        assert_eq!(heard, expected, "piece {piece:?}");
    }
}

#[test]
fn a_position_that_overflows_fails_the_whole_chunk() {
    let vocabulary = vec!["▁a".to_owned()];
    let tokens = [
        Token { id: 0, frame: 0 },
        Token {
            id: 0,
            frame: usize::MAX / SAMPLES_PER_ENCODER_FRAME + 1,
        },
    ];
    assert_eq!(
        words(&tokens, &vocabulary, 0),
        Err(WordsError::PositionOverflow)
    );
    assert_eq!(
        words(&tokens[..1], &vocabulary, usize::MAX),
        Ok(vec![word("a", usize::MAX)])
    );
    assert_eq!(
        words(&[Token { id: 0, frame: 1 }], &vocabulary, usize::MAX),
        Err(WordsError::PositionOverflow)
    );
    assert_eq!(
        words(
            &[Token { id: 0, frame: 0 }, Token { id: 1, frame: 0 }],
            &vocabulary,
            0
        ),
        Err(WordsError::TokenOutsideVocabulary)
    );
}

// Joining.

#[test]
fn without_a_shared_word_a_word_at_the_very_middle_comes_from_the_later_chunk() {
    // The overlap is 208 000..240 000, so its middle is 224 000.
    let mut assembler = TranscriptAssembler::new();
    assembler.append(
        vec![word("early", 200_000), word("left", 224_000)],
        0..240_000,
    );
    assembler.append(
        vec![word("right", 224_000), word("late", 250_000)],
        208_000..448_000,
    );
    assert_eq!(assembler.text(), "early right late");
}

fn joined(chunks: Vec<(Vec<HeardWord>, Range<usize>)>) -> String {
    let mut assembler = TranscriptAssembler::new();
    for (words, covering) in chunks {
        assembler.append(words, covering);
    }
    assembler.text()
}

#[test]
fn candidates_reach_the_alignment_tolerance_beyond_the_overlap_and_no_further() {
    // The overlap is 208 000..240 000. A pair puts the later chunk's punctuation on the seam word; without one, each
    // chunk keeps its own side of the middle.
    let (earlier, later) = (0..240_000, 208_000..448_000);
    let left = |start| {
        joined(vec![
            (vec![word("alpha", start)], earlier.clone()),
            (vec![word("Alpha,", 208_000)], later.clone()),
        ])
    };
    assert_eq!(left(208_000 - 6400), "alpha,");
    assert_eq!(left(208_000 - 6401), "alpha");
    let right = |start| {
        joined(vec![
            (vec![word("beta", 239_999)], earlier.clone()),
            (vec![word("Beta.", start)], later.clone()),
        ])
    };
    assert_eq!(right(240_000 + 6399), "beta.");
    assert_eq!(right(240_000 + 6400), "Beta.");
}

#[test]
fn the_seam_word_starts_where_the_earlier_chunk_heard_it() {
    // The first seam joins "w" (15 000) and "W." (19 000). The third chunk's "W!" (22 000) is within the tolerance
    // of the later hearing but not of the earlier one, so it pairs only if the seam word took the later start.
    let text = joined(vec![
        (vec![word("w", 15_000)], 0..20_000),
        (vec![word("W.", 19_000)], 10_000..30_000),
        (vec![word("W!", 22_000)], 19_000..39_000),
    ]);
    assert_eq!(text, "w.");
}

#[test]
fn among_as_many_pairs_the_closest_in_time_win() {
    // Either "go" can pair with "Go."; the second is 1000 samples from it, the first 5000.
    let text = joined(vec![
        (vec![word("go", 220_000), word("go", 226_000)], 0..240_000),
        (vec![word("Go.", 225_000)], 208_000..448_000),
    ]);
    assert_eq!(text, "go go.");
}

#[test]
fn chunks_that_do_not_overlap_are_appended_and_an_empty_transcript_is_empty() {
    let mut assembler = TranscriptAssembler::new();
    assert_eq!(assembler.text(), "");
    assembler.append(vec![], 0..10);
    assembler.append(vec![word("one", 10)], 10..20);
    assembler.append(vec![word("two", 25)], 25..30);
    assert_eq!(assembler.text(), "one two");
}

// The transcription.

fn small() -> Transcription {
    Transcription::new(ChunkLayout::new(10, 3).expect("valid"), None)
}

/// A recogniser that hears nothing and cannot fail, for tests that only watch which chunks it is given.
fn silent(_: &Chunk) -> Result<Vec<HeardWord>, Infallible> {
    Ok(vec![])
}

#[test]
fn each_chunk_is_recognised_once_in_order_as_soon_as_it_is_complete() {
    // Chunks of 10 sharing 3 are complete once 10, 17, 24, 31 and 38 samples have arrived.
    let input: Vec<f32> = (1..=40).map(|i| i as f32).collect();
    let mut ranges: Vec<Range<usize>> = Vec::new();
    let mut recognised_by_each_append = Vec::new();
    let mut transcription = small();
    for part in split(&input, &[4, 6, 1, 9, 3]) {
        let recognise = |chunk: &Chunk| -> Result<Vec<HeardWord>, Infallible> {
            assert!(same(chunk.samples(), &input[chunk.range()]));
            ranges.push(chunk.range());
            Ok(vec![])
        };
        let Ok(next) = transcription.append(part, recognise);
        transcription = next;
        recognised_by_each_append.push(ranges.len());
    }
    // After 4, 10, 11, 20, 23, 27, 33, 34 and 40 samples.
    assert_eq!(recognised_by_each_append, [0, 1, 1, 2, 2, 3, 4, 4, 5]);
    let Ok(text) = transcription.finish(|chunk: &Chunk| {
        ranges.push(chunk.range());
        silent(chunk)
    });
    assert_eq!(text, "");
    assert_eq!(ranges, [0..10, 7..17, 14..24, 21..31, 28..38, 35..40]);
}

#[test]
fn finishing_recognises_the_short_last_chunk_only_when_it_holds_new_audio() {
    for (total, expected) in [
        (0, vec![]),
        (4, vec![[0, 4]]),
        (10, vec![[0, 10]]),
        (11, vec![[0, 10], [7, 4]]),
        (17, vec![[0, 10], [7, 10]]),
        (18, vec![[0, 10], [7, 10], [14, 4]]),
    ] {
        let (chunks, text) = transcribe(small(), &vec![0.5; total], &[], |_| vec![]);
        assert_eq!(chunks, expected, "{total} samples");
        assert_eq!(text, "");
        let stepped = transcribe_stepwise(small(), &vec![0.5; total], &[], |_| vec![]);
        assert_eq!(stepped.chunks, expected, "{total} samples, stepwise");
        assert_eq!(stepped.text, "");
    }
    let Ok(text) = Transcription::recording()
        .finish(|_: &Chunk| -> Result<_, Infallible> { panic!("an empty recording has no chunk") });
    assert_eq!(text, "");
}

#[test]
fn finishing_recognises_the_chunks_that_what_compaction_held_completes() {
    // Compacted: 0.3 s, 2 s of speech, 0.8 s, 1.5 s of speech, then 0.3 s of the trailing silence, which the
    // compactor holds until the end. Chunks of 1 s sharing 0.25 s: five are complete before the end; the held
    // silence completes a sixth, and the last, shorter one follows.
    let input = [
        zeros(1.0),
        speech(2.0),
        zeros(4.0),
        square(seconds(1.5), 0.1, 32),
        zeros(2.0),
    ]
    .concat();
    let compacted = compact(&input, Compaction::DEFAULT);
    let layout = ChunkLayout::new(seconds(1.0), seconds(0.25)).expect("valid");
    let mut ranges = Vec::new();
    let mut recognise = |chunk: &Chunk| -> Result<Vec<HeardWord>, Infallible> {
        assert!(same(chunk.samples(), &compacted[chunk.range()]));
        ranges.push(chunk.range());
        Ok(vec![])
    };
    let Ok(transcription) =
        Transcription::new(layout, Some(Compaction::DEFAULT)).append(&input, &mut recognise);
    let Ok(_) = transcription.finish(&mut recognise);
    assert_eq!(
        ranges,
        [
            0..16_000,
            12_000..28_000,
            24_000..40_000,
            36_000..52_000,
            48_000..64_000,
            60_000..76_000,
            72_000..78_400,
        ]
    );
    assert_eq!(compacted.len(), 78_400);
}

#[derive(Debug, PartialEq)]
enum Stopped {
    At(usize),
}

#[test]
fn a_failed_recognition_ends_the_transcription_with_the_callers_own_error() {
    // Five chunks are complete in these 40 samples; the second fails, and nothing after it is recognised.
    let mut starts = Vec::new();
    let result = small().append(&[0.5; 40], |chunk| {
        starts.push(chunk.start());
        if chunk.start() == 7 {
            Err(Stopped::At(7))
        } else {
            Ok(vec![])
        }
    });
    assert_eq!(result.err(), Some(Stopped::At(7)));
    assert_eq!(starts, [0, 7]);
}

#[test]
fn a_failure_while_finishing_stops_before_the_last_chunk() {
    // As in the compaction test above: finishing has two chunks to recognise, and the first fails.
    let input = [
        zeros(1.0),
        speech(2.0),
        zeros(4.0),
        square(seconds(1.5), 0.1, 32),
        zeros(2.0),
    ]
    .concat();
    let layout = ChunkLayout::new(seconds(1.0), seconds(0.25)).expect("valid");
    let Ok(transcription) =
        Transcription::new(layout, Some(Compaction::DEFAULT)).append(&input, silent);
    let mut starts = Vec::new();
    let result = transcription.finish(|chunk| {
        starts.push(chunk.start());
        Err::<Vec<HeardWord>, _>(Stopped::At(chunk.start()))
    });
    assert_eq!(result, Err(Stopped::At(60_000)));
    assert_eq!(starts, [60_000]);
}

#[test]
fn one_append_or_many_give_the_same_chunks_and_text() {
    let input = [
        zeros(1.0),
        speech(20.0),
        zeros(3.0),
        speech(18.0),
        zeros(1.0),
    ]
    .concat();
    let recognise = |chunk: &Chunk| fake_words(chunk, 8000);
    let whole = transcribe(Transcription::recording(), &input, &[], recognise);
    let pieces = transcribe(Transcription::recording(), &input, &[4096], recognise);
    assert!(whole.0.len() >= 3);
    assert!(!whole.1.is_empty());
    assert_eq!(whole, pieces);
}

// Ending a chunk at a time.

/// The chunk ranges a layout of `size` sharing `overlap` cuts from `length` samples of model input, worked out
/// from the layout rule alone: full windows `size - overlap` apart while they fit, then the rest if any is new.
fn layout_ranges(length: usize, size: usize, overlap: usize) -> Vec<[usize; 2]> {
    let stride = size - overlap;
    let mut ranges = Vec::new();
    let mut start = 0;
    while start + size <= length {
        ranges.push([start, size]);
        start += stride;
    }
    let covered = ranges.last().map_or(0, |[start, size]| start + size);
    if length > covered {
        ranges.push([start, length - start]);
    }
    ranges
}

fn layout(compaction: Option<Compaction>) -> Transcription {
    Transcription::new(ChunkLayout::RECORDING, compaction)
}

#[test]
fn ending_cuts_what_remains_and_each_step_recognises_exactly_one_chunk_of_it() {
    let every = 8000;
    // Each case: its input, and the length of the model input with and without compaction.
    let cases: [(&str, Vec<f32>, usize); 6] = [
        ("empty", vec![], 0),
        ("shorter than a chunk", speech(5.0), seconds(5.0)),
        ("exactly a chunk", speech(15.0), CHUNK_SAMPLES),
        // Digital silence is never speech, so compaction holds all of it until the end.
        ("no speech, many chunks", zeros(70.0), seconds(70.0)),
        (
            "ending in silence",
            [speech(20.0), zeros(10.0)].concat(),
            seconds(20.0) + Compaction::DEFAULT.margin(),
        ),
        (
            "a pause, then silence",
            [speech(14.0), zeros(5.0), speech(3.0), zeros(4.0)].concat(),
            seconds(17.0) + Compaction::DEFAULT.interior_pause() + Compaction::DEFAULT.margin(),
        ),
    ];
    for (name, input, compacted) in cases {
        for (compaction, length) in [(Some(Compaction::DEFAULT), compacted), (None, input.len())] {
            let what = format!("{name}, compaction {}", compaction.is_some());
            let expected = layout_ranges(length, CHUNK_SAMPLES, CHUNK_OVERLAP_SAMPLES);
            let stepped = transcribe_stepwise(layout(compaction), &input, &[], |chunk| {
                fake_words(chunk, every)
            });
            assert_eq!(stepped.chunks, expected, "{what}: chunks");
            let (chunks, text) = transcribe(layout(compaction), &input, &[], |chunk| {
                fake_words(chunk, every)
            });
            assert_eq!(chunks, expected, "{what}: chunks by finish");
            assert_eq!(stepped.text, text, "{what}: text");
            assert_eq!(
                text.is_empty(),
                input.iter().all(|&s| s == 0.0),
                "{what}: the fake hears every chunk that is not all zero"
            );
            // Without compaction a chunk is recognised as soon as it is complete, so only the short last one is
            // left to the steps; compaction holds a recording without speech whole until the end.
            let stepped_count = expected.len() - stepped.appended;
            match (name, compaction.is_some()) {
                ("empty" | "exactly a chunk", _) => assert_eq!(stepped_count, 0, "{what}"),
                ("no speech, many chunks", true) => {
                    assert_eq!((stepped.appended, stepped_count), (0, 6), "{what}")
                }
                _ => assert_eq!(stepped_count, 1, "{what}"),
            }
        }
    }
}

#[test]
fn ending_an_empty_recording_is_done_at_once() {
    for compaction in [Some(Compaction::DEFAULT), None] {
        assert!(matches!(layout(compaction).end(), Step::Done(text) if text.is_empty()));
    }
}

#[test]
fn the_last_step_gives_the_text_of_the_whole_recording() {
    // Three chunks: the first two recognised while appending, without compaction; the steps add the last.
    let input = speech(30.0);
    let recognise = |chunk: &Chunk| -> Result<_, Infallible> { Ok(fake_words(chunk, 8000)) };
    let Ok(transcription) = layout(None).append(&input, recognise);
    let Step::More(finishing) = transcription.end() else {
        panic!("the short last chunk remains");
    };
    let Ok(Step::Done(text)) = finishing.step(recognise) else {
        panic!("one step finishes it");
    };
    let (_, whole) = transcribe(layout(None), &input, &[], |chunk| fake_words(chunk, 8000));
    assert_eq!(text, whole);
    assert!(text.starts_with("W0 ") && text.ends_with("w59."), "{text}");
}

#[test]
fn a_failed_step_ends_the_recording_with_the_callers_own_error() {
    // Seventy seconds without speech: six chunks, all left to the steps. The second fails.
    let Ok(transcription) = layout(Some(Compaction::DEFAULT)).append(&zeros(70.0), silent);
    let Step::More(finishing) = transcription.end() else {
        panic!("compaction held the whole recording");
    };
    let Ok(Step::More(finishing)) = finishing.step(silent) else {
        panic!("five chunks remain");
    };
    let mut calls = 0;
    let result = finishing.step(|chunk: &Chunk| {
        calls += 1;
        Err::<Vec<HeardWord>, _>(Stopped::At(chunk.start()))
    });
    assert_eq!(
        result.err(),
        Some(Stopped::At(CHUNK_SAMPLES - CHUNK_OVERLAP_SAMPLES))
    );
    assert_eq!(calls, 1);
}

#[test]
fn a_finishing_recording_can_move_to_another_thread() {
    fn sendable<T: Send + 'static>() {}
    sendable::<Step>();
    sendable::<Finishing>();
}

#[test]
fn no_debug_output_of_a_finishing_recording_shows_the_audio_or_the_words() {
    let sample = 1.234_567_9e-5_f32;
    let digits = "2345679";
    let audio = vec![sample; 300_000];
    let Ok(transcription) = layout(Some(Compaction::DEFAULT)).append(&audio, silent);
    let Step::More(finishing) = transcription.end() else {
        panic!("compaction held the quiet recording");
    };
    let more = format!("{finishing:?}");
    let word = "zorvekian";
    let Ok(Step::More(finishing)) = finishing.step(|chunk: &Chunk| -> Result<_, Infallible> {
        Ok(vec![HeardWord {
            text: word.to_owned(),
            start: chunk.start() + 1000,
        }])
    }) else {
        panic!("a second chunk remains");
    };
    let Ok(done) = finishing.step(silent);
    assert!(matches!(&done, Step::Done(text) if text == word));
    let done = format!("{done:?}");
    for text in [&more, &done] {
        assert!(!text.contains(digits), "{text}");
        assert!(!text.contains(word), "{text}");
        assert!(text.len() < 300, "{text}");
    }
    assert!(
        more.contains("240000"),
        "the next chunk's range is shown: {more}"
    );
    assert!(
        done.contains(&word.len().to_string()),
        "the text's length is shown: {done}"
    );
}

#[test]
fn a_transcription_and_its_chunks_can_move_to_another_thread() {
    // The engine owns the transcription on its worker, which recognises the chunks.
    fn sendable<T: Send + 'static>() {}
    sendable::<Transcription>();
    sendable::<Chunk>();
    sendable::<HeardWord>();
}

#[test]
fn no_debug_output_shows_the_audio() {
    // A quiet sample, so the compactor holds it; its digits must appear in no debug output.
    let sample = 1.234_567_9e-5_f32;
    let digits = "2345679";
    assert!(format!("{sample:?}").contains(digits));
    let audio = vec![sample; 1000];
    let mut shown = Vec::new();

    let mut compactor = SilenceCompactor::new(Compaction::DEFAULT);
    compactor.append(&audio, |_| {});
    shown.push(format!("{compactor:?}"));

    let mut chunker = Chunker::new(ChunkLayout::new(600, 100).expect("valid"));
    chunker.append(&audio, |chunk| shown.push(format!("{chunk:?}")));
    shown.push(format!("{chunker:?}"));

    let Ok(transcription) = small().append(&audio, silent);
    shown.push(format!("{transcription:?}"));

    assert_eq!(shown.len(), 4);
    for text in shown {
        assert!(!text.contains(digits), "{text}");
        assert!(text.len() < 300, "{text}");
    }
}
