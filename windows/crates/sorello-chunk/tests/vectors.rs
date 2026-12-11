//! The shared chunking vectors (`Tests/Vectors/chunking-vectors.json` at the repository root), read where they are:
//! silence compaction, chunk boundaries, words from tokens, seams and whole transcriptions. Every case runs, under
//! every read pattern the file gives, and must match the Swift reference exactly.

mod support;

use serde_json::Value;
use sorello_chunk::{
    ALIGNMENT_TOLERANCE, CHUNK_OVERLAP_SAMPLES, CHUNK_SAMPLES, COMPACTOR_FRAME_SAMPLES,
    ChunkLayout, Chunker, Compaction, HeardWord, MAX_PIECE_SAMPLES, SAMPLE_RATE,
    SAMPLES_PER_ENCODER_FRAME, SilenceCompactor, Token, TranscriptAssembler, Transcription, words,
};
use support::stepwise::transcribe_stepwise;
use support::{fake_words, noise, same, split, square, transcribe};

fn vectors() -> Value {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../Tests/Vectors/chunking-vectors.json"
    );
    let text =
        std::fs::read_to_string(path).expect("the shared vectors are at the repository root");
    serde_json::from_str(&text).expect("the vectors are JSON")
}

fn int(value: &Value) -> usize {
    value.as_u64().expect("a non-negative integer") as usize
}

fn ints(value: &Value) -> Vec<usize> {
    value
        .as_array()
        .expect("an array")
        .iter()
        .map(int)
        .collect()
}

fn list(value: &Value) -> &Vec<Value> {
    value.as_array().expect("an array")
}

fn name(case: &Value) -> &str {
    case["name"].as_str().expect("every case is named")
}

/// The file's signal descriptions, generated with the same arithmetic as the Swift reference.
fn signal(segments: &Value) -> Vec<f32> {
    let mut samples = Vec::new();
    for segment in list(segments) {
        let parts = list(segment);
        let count = int(&parts[1]);
        let value = || parts[2].as_f64().expect("a number") as f32;
        match parts[0].as_str().expect("a segment kind") {
            "zeros" => samples.extend(std::iter::repeat_n(0.0, count)),
            "nan" => samples.extend(std::iter::repeat_n(f32::NAN, count)),
            "constant" => samples.extend(std::iter::repeat_n(value(), count)),
            "square" => samples.extend(square(count, value(), int(&parts[3]))),
            "noise" => samples.extend(noise(count, value(), parts[3].as_u64().expect("a seed"))),
            kind => panic!("unknown signal segment {kind}"),
        }
    }
    samples
}

fn reads(file: &Value, key: &str) -> Vec<Vec<usize>> {
    list(&file[key]).iter().map(ints).collect()
}

fn heard(value: &Value) -> Vec<HeardWord> {
    list(value)
        .iter()
        .map(|word| HeardWord {
            text: word[0].as_str().expect("text").to_owned(),
            start: int(&word[1]),
        })
        .collect()
}

#[test]
fn constants_match_the_vectors() {
    let file = vectors();
    assert_eq!(file["version"], 1);
    let constants = &file["constants"];
    assert_eq!(int(&constants["sample_rate"]), SAMPLE_RATE);
    assert_eq!(int(&constants["chunk_samples"]), CHUNK_SAMPLES);
    assert_eq!(
        int(&constants["chunk_overlap_samples"]),
        CHUNK_OVERLAP_SAMPLES
    );
    assert_eq!(
        int(&constants["samples_per_encoder_frame"]),
        SAMPLES_PER_ENCODER_FRAME
    );
    assert_eq!(int(&constants["alignment_tolerance"]), ALIGNMENT_TOLERANCE);
    assert_eq!(
        int(&constants["compactor_margin"]),
        Compaction::DEFAULT.margin()
    );
    assert_eq!(
        int(&constants["compactor_interior_pause"]),
        Compaction::DEFAULT.interior_pause()
    );
    assert_eq!(
        int(&constants["compactor_max_piece_samples"]),
        MAX_PIECE_SAMPLES
    );
    assert_eq!(
        int(&constants["compactor_frame_samples"]),
        COMPACTOR_FRAME_SAMPLES
    );
    assert_eq!(ChunkLayout::RECORDING.size(), CHUNK_SAMPLES);
    assert_eq!(ChunkLayout::RECORDING.overlap(), CHUNK_OVERLAP_SAMPLES);
    for section in ["compactor", "chunker", "assembler", "transcription"] {
        assert!(!list(&file[section]).is_empty(), "{section} has cases");
    }
    assert!(!list(&file["words"]["cases"]).is_empty(), "words has cases");
}

#[test]
fn compactor() {
    let file = vectors();
    let patterns = reads(&file, "compactor_reads");
    for case in list(&file["compactor"]) {
        let input = signal(&case["signal"]);
        let expected: Vec<f32> = list(&case["kept"])
            .iter()
            .map(ints)
            .flat_map(|range| input[range[0]..range[1]].to_vec())
            .collect();
        assert_eq!(
            expected.len(),
            int(&case["output_samples"]),
            "compactor {}: kept ranges",
            name(case)
        );
        let defaults = Compaction::DEFAULT;
        let compaction = Compaction::new(
            case.get("margin").map_or(defaults.margin(), int),
            case.get("interior_pause")
                .map_or(defaults.interior_pause(), int),
        )
        .expect("the vectors' settings are valid");
        for pattern in &patterns {
            let mut compactor = SilenceCompactor::new(compaction);
            let mut output = Vec::new();
            let mut bounded = true;
            let mut emit = |piece: &[f32]| {
                bounded &= !piece.is_empty() && piece.len() <= MAX_PIECE_SAMPLES;
                output.extend_from_slice(piece);
            };
            for part in split(&input, pattern) {
                compactor.append(part, &mut emit);
            }
            compactor.finish(&mut emit);
            assert!(
                bounded,
                "compactor {}: a piece was empty or too long",
                name(case)
            );
            assert!(
                same(&output, &expected),
                "compactor {} reads {pattern:?}",
                name(case)
            );
        }
    }
}

#[test]
fn chunker() {
    let file = vectors();
    let patterns = reads(&file, "chunker_reads");
    for case in list(&file["chunker"]) {
        let input: Vec<f32> = (0..int(&case["total"])).map(|i| i as f32).collect();
        let layout =
            ChunkLayout::new(int(&case["size"]), int(&case["overlap"])).expect("a valid layout");
        let expected: Vec<Vec<usize>> = list(&case["chunks"]).iter().map(ints).collect();
        for pattern in &patterns {
            let mut chunker = Chunker::new(layout);
            let mut chunks = Vec::new();
            let mut emit = |chunk: sorello_chunk::Chunk| {
                assert!(
                    same(chunk.samples(), &input[chunk.range()]),
                    "chunker {}: samples",
                    name(case)
                );
                assert_eq!(chunk.range().len(), chunk.samples().len());
                chunks.push(vec![chunk.start(), chunk.samples().len()]);
            };
            for part in split(&input, pattern) {
                chunker.append(part, &mut emit);
            }
            chunker.finish(&mut emit);
            assert_eq!(chunks, expected, "chunker {} reads {pattern:?}", name(case));
        }
    }
}

#[test]
fn words_from_tokens() {
    let file = vectors();
    let vocabulary: Vec<String> = list(&file["words"]["vocab"])
        .iter()
        .map(|piece| piece.as_str().expect("a piece").to_owned())
        .collect();
    for case in list(&file["words"]["cases"]) {
        let tokens: Vec<Token> = list(&case["tokens"])
            .iter()
            .map(|token| Token {
                id: int(&token[0]),
                frame: int(&token[1]),
            })
            .collect();
        let result = words(&tokens, &vocabulary, int(&case["offset"]));
        if case.get("error") == Some(&Value::Bool(true)) {
            assert!(result.is_err(), "words {} must fail", name(case));
        } else {
            assert_eq!(result, Ok(heard(&case["words"])), "words {}", name(case));
        }
    }
}

#[test]
fn assembler() {
    let file = vectors();
    for case in list(&file["assembler"]) {
        let mut assembler = TranscriptAssembler::new();
        for append in list(&case["appends"]) {
            let range = ints(&append["range"]);
            assembler.append(heard(&append["words"]), range[0]..range[1]);
        }
        // Compared scalar by scalar, as the Swift reference does: canonically equivalent text is not enough.
        assert_eq!(
            assembler.text(),
            case["text"].as_str().expect("text"),
            "assembler {}",
            name(case)
        );
    }
}

#[test]
fn transcription() {
    let file = vectors();
    let patterns = reads(&file, "transcription_reads");
    for case in list(&file["transcription"]) {
        let input = signal(&case["signal"]);
        let every = int(&case["every"]);
        let expected: Vec<[usize; 2]> = list(&case["chunks"])
            .iter()
            .map(|chunk| {
                let chunk = ints(chunk);
                [chunk[0], chunk[1]]
            })
            .collect();
        let make = || {
            if case["compact"] == Value::Bool(true) {
                Transcription::recording()
            } else {
                let layout = ChunkLayout::new(
                    case.get("size").map_or(CHUNK_SAMPLES, int),
                    case.get("overlap").map_or(CHUNK_OVERLAP_SAMPLES, int),
                )
                .expect("a valid layout");
                Transcription::new(layout, None)
            }
        };
        for pattern in &patterns {
            // Ended a chunk at a time, as the engine does, the chunks and the text are the same.
            let stepped =
                transcribe_stepwise(make(), &input, pattern, |chunk| fake_words(chunk, every));
            assert_eq!(
                stepped.chunks,
                expected,
                "transcription {} reads {pattern:?}: chunks, stepwise",
                name(case)
            );
            assert_eq!(
                stepped.text,
                case["text"].as_str().expect("text"),
                "transcription {} reads {pattern:?}, stepwise",
                name(case)
            );
            let (chunks, text) =
                transcribe(make(), &input, pattern, |chunk| fake_words(chunk, every));
            assert_eq!(
                chunks,
                expected,
                "transcription {} reads {pattern:?}: chunks",
                name(case)
            );
            assert_eq!(
                text,
                case["text"].as_str().expect("text"),
                "transcription {} reads {pattern:?}",
                name(case)
            );
        }
    }
}
