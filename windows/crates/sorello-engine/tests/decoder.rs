//! The decoder (part 3, sections 3 to 7) against the reference engine, bit for bit: on the specification's synthetic
//! encoder frames, on every clip's and every window's encoder output at both precisions, and biased by an invented
//! dictionary; and its cancellation (rulings E7, E11), its empty graph and its tiers and thread counts.

mod support;

use std::collections::BTreeSet;
use std::path::Path;

use sorello_chunk::Token;
use sorello_dictionary::{BiasGraph, BiasState, Entry, Phrase, phrases};
use sorello_engine::{
    Cancel, DecisionPart, EncoderOutput, Model, Point, Precision, PredictionPart, RecogniseError,
    Tier,
};
use support::golden::{Golden, Set};
use support::recorder::{Recorder, StopAt, series_name};
use support::{assert_bits_f32, assert_bits_f64, assert_same, model, model_with, synth};

/// The decoder-only sets of the golden data: `(T, seed)`.
const SYNTHETIC: [(usize, u64); 5] = [(13, 1), (40, 2), (40, 7), (40, 23), (188, 3)];

/// The five parts of the prediction network's state, in the order a step records them.
const PARTS: [PredictionPart; 5] = [
    PredictionPart::H0,
    PredictionPart::C0,
    PredictionPart::H1,
    PredictionPart::C1,
    PredictionPart::Pred,
];

/// What one decode gave: its result and everything its probe saw.
struct Decoded {
    result: Result<Vec<Token>, RecogniseError>,
    recorder: Recorder,
}

impl Decoded {
    /// The tokens; panics, naming `what`, if the decode failed.
    fn tokens(&self, what: &str) -> &[Token] {
        match &self.result {
            Ok(tokens) => tokens,
            Err(error) => panic!("{what}: the decode failed: {error}"),
        }
    }
}

/// Decodes frame-major `frames` with `model`, biased by `graph`, with a recorder.
fn decode(model: &Model, frames: Vec<f32>, graph: Option<&BiasGraph>) -> Decoded {
    let encoded = EncoderOutput::new(frames).unwrap_or_else(|error| panic!("{error}"));
    let mut recorder = Recorder::default();
    let result = model.decode(&encoded, graph, &Cancel::new(), &mut recorder);
    Decoded { result, recorder }
}

/// The tokens as the golden data's `emitted`: `(token, frame)` pairs, flat.
fn emitted(tokens: &[Token]) -> Vec<i32> {
    tokens
        .iter()
        .flat_map(|token| [token.id as i32, token.frame as i32])
        .collect()
}

/// Every series point of one kind recorded, with its index (the step or the decision), in recorded order.
fn indices(recorder: &Recorder, select: impl Fn(Point) -> Option<usize>) -> Vec<usize> {
    recorder
        .entries
        .iter()
        .filter_map(|(point, _)| select(*point))
        .collect()
}

/// Asserts the decode recorded in `recorder` (whose result is `tokens`) is the reference engine's in `set`, every
/// series the set holds under `prefix`: the projection, the prediction network after every step, every decision's
/// choice, logits and (biased) score, the emissions, and the `tokens` and `token_frames` when the set lists them.
fn assert_decode_matches(
    what: &str,
    set: &Set,
    prefix: &str,
    tokens: &[Token],
    recorder: &Recorder,
) {
    let projection = set.f32(&format!("{prefix}proj"));
    assert_bits_f32(
        &format!("{what}: {prefix}proj"),
        &projection.shape,
        &projection.data,
        recorder.f32(Point::Projection),
    );

    // The series are recorded in order, one entry per step and per decision, numbered from 0.
    let steps = indices(recorder, |point| match point {
        Point::Prediction {
            step,
            part: PredictionPart::Pred,
        } => Some(step),
        _ => None,
    });
    assert_eq!(
        steps,
        (0..steps.len()).collect::<Vec<_>>(),
        "{what}: step numbers"
    );
    let decisions = indices(recorder, |point| match point {
        Point::Decision {
            index,
            part: DecisionPart::Choice,
        } => Some(index),
        _ => None,
    });
    assert_eq!(
        decisions,
        (0..decisions.len()).collect::<Vec<_>>(),
        "{what}: decision numbers"
    );

    for part in PARTS {
        let point = Point::Prediction { step: 0, part };
        let name = series_name(prefix, point).unwrap_or_else(|| panic!("{point:?} has no name"));
        let expected = set.f32(&name);
        let got =
            recorder.stacked_f32(|p| matches!(p, Point::Prediction { part: q, .. } if q == part));
        assert_bits_f32(
            &format!("{what}: {name}"),
            &expected.shape,
            &expected.data,
            &got,
        );
    }

    let choice = Point::Decision {
        index: 0,
        part: DecisionPart::Choice,
    };
    let name = series_name(prefix, choice).unwrap_or_else(|| panic!("{choice:?} has no name"));
    let expected = set.i32(&name);
    let got = recorder.stacked_i32(|p| {
        matches!(
            p,
            Point::Decision {
                part: DecisionPart::Choice,
                ..
            }
        )
    });
    assert_same(
        &format!("{what}: {name}"),
        &expected.shape,
        &expected.data,
        &got,
    );

    let logits = Point::Decision {
        index: 0,
        part: DecisionPart::Logits,
    };
    let name = series_name(prefix, logits).unwrap_or_else(|| panic!("{logits:?} has no name"));
    if set.has(&name) {
        let expected = set.f32(&name);
        let got = recorder.stacked_f32(|p| {
            matches!(
                p,
                Point::Decision {
                    part: DecisionPart::Logits,
                    ..
                }
            )
        });
        assert_bits_f32(
            &format!("{what}: {name}"),
            &expected.shape,
            &expected.data,
            &got,
        );
    }

    let score = Point::Decision {
        index: 0,
        part: DecisionPart::Score,
    };
    let name = series_name(prefix, score).unwrap_or_else(|| panic!("{score:?} has no name"));
    let got = recorder.stacked_f64(|p| {
        matches!(
            p,
            Point::Decision {
                part: DecisionPart::Score,
                ..
            }
        )
    });
    if set.has(&name) {
        let expected = set.f64(&name);
        assert_bits_f64(
            &format!("{what}: {name}"),
            &expected.shape,
            &expected.data,
            &got,
        );
    }

    let expected = set.i32(&format!("{prefix}emitted"));
    assert_same(
        &format!("{what}: {prefix}emitted"),
        &expected.shape,
        &expected.data,
        &emitted(tokens),
    );

    if set.has("tokens") {
        let ids: Vec<u32> = tokens.iter().map(|token| token.id as u32).collect();
        let frames: Vec<u32> = tokens.iter().map(|token| token.frame as u32).collect();
        let expected = set.u32("tokens");
        assert_same(
            &format!("{what}: tokens"),
            &expected.shape,
            &expected.data,
            &ids,
        );
        let expected = set.u32("token_frames");
        assert_same(
            &format!("{what}: token_frames"),
            &expected.shape,
            &expected.data,
            &frames,
        );
    }
}

/// The tokens a clip's index lists for one of its windows (`chunks[k].tokens` and `.token_frames`).
fn listed_tokens(window: &serde_json::Value) -> Vec<Token> {
    let numbers = |key: &str| -> Vec<usize> {
        window[key]
            .as_array()
            .unwrap_or_else(|| panic!("a window has no {key}"))
            .iter()
            .map(|n| n.as_u64().unwrap_or_else(|| panic!("{key}: not a number")) as usize)
            .collect()
    };
    numbers("tokens")
        .into_iter()
        .zip(numbers("token_frames"))
        .map(|(id, frame)| Token { id, frame })
        .collect()
}

/// The phrases a biased set's index gave the reference engine's graph.
fn listed_phrases(set: &Set) -> Vec<Phrase> {
    set.index()["phrases"]
        .as_array()
        .unwrap_or_else(|| panic!("the biased set lists no phrases"))
        .iter()
        .map(|phrase| Phrase {
            tokens: phrase["tokens"]
                .as_array()
                .unwrap_or_else(|| panic!("a phrase has no tokens"))
                .iter()
                .map(|t| {
                    t.as_u64()
                        .unwrap_or_else(|| panic!("a token is not a number"))
                        as u32
                })
                .collect(),
            strength: phrase["strength"]
                .as_f64()
                .unwrap_or_else(|| panic!("a phrase has no strength")) as f32,
        })
        .collect()
}

/// Part 3, 10.6, computed from the specification alone and confirmed by the reference engine (ruling E16): the start
/// step, the projections (the lone frame of `synth(13, 1)` among them), and the decisions and emissions of the
/// synthetic frames. Needs the model only.
#[test]
fn the_specifications_worked_values_come_out() {
    let test = "the_specifications_worked_values_come_out";
    let Some(model) = model(test, Tier::best(), Precision::I8x2) else {
        return;
    };
    let bits = |values: &[f32], count: usize| -> Vec<u32> {
        values[..count]
            .iter()
            .map(|value| value.to_bits())
            .collect()
    };
    let choices = |recorder: &Recorder| -> Vec<[i32; 4]> {
        recorder
            .stacked_i32(|p| {
                matches!(
                    p,
                    Point::Decision {
                        part: DecisionPart::Choice,
                        ..
                    }
                )
            })
            .as_chunks::<4>()
            .0
            .to_vec()
    };
    let start =
        |recorder: &Recorder, part| recorder.f32(Point::Prediction { step: 0, part }).to_vec();

    let run = decode(model, synth(13, 1), None);
    assert_eq!(run.tokens("synth(13, 1)"), []);
    let r = &run.recorder;
    assert_eq!(
        bits(&start(r, PredictionPart::Pred), 4),
        [0xbd63_1fd0, 0x3e78_ded3, 0xbd33_f02c, 0x3d4b_52e6]
    );
    assert_eq!(
        bits(&start(r, PredictionPart::H0), 2),
        [0x3cd3_20a2, 0xbcd7_db88]
    );
    assert_eq!(
        bits(&start(r, PredictionPart::C0), 2),
        [0x3d2f_94bb, 0xbd31_82f4]
    );
    assert_eq!(
        bits(&start(r, PredictionPart::H1), 2),
        [0xbd7a_56be, 0xbca6_2efa]
    );
    assert_eq!(
        bits(&start(r, PredictionPart::C1), 2),
        [0xbe69_79c4, 0xbd39_0a08]
    );
    let projection = r.f32(Point::Projection);
    assert_eq!(bits(projection, 2), [0x4069_f093, 0x40af_9a95]);
    assert_eq!(
        projection[12 * 640].to_bits(),
        0xbf1b_6ecc,
        "the lone frame takes two chains"
    );
    let decided = choices(r);
    assert_eq!(decided.len(), 13);
    for (index, (choice, blank_logit)) in decided
        .iter()
        .zip([0x43ed_52fa_u32, 0x43dc_391c, 0x43cb_1970])
        .enumerate()
    {
        assert_eq!(choice[1..], [1024, 1, 1], "decision {index}");
        let logits = r.f32(Point::Decision {
            index,
            part: DecisionPart::Logits,
        });
        assert_eq!(
            logits[1024].to_bits(),
            blank_logit,
            "decision {index}'s blank logit"
        );
    }

    let run = decode(model, synth(40, 7), None);
    assert_eq!(run.tokens("synth(40, 7)"), []);
    let projection = run.recorder.f32(Point::Projection);
    assert_eq!(bits(projection, 2), [0xbff6_d24d, 0x40d2_c033]);
    assert_eq!(projection[39 * 640].to_bits(), 0x40d7_3490);
    let decided = choices(&run.recorder);
    assert_eq!(decided.len(), 31);
    assert_eq!(
        decided[..3],
        [[0, 1024, 2, 2], [2, 1024, 0, 0], [3, 1024, 2, 2]]
    );

    let run = decode(model, synth(188, 3), None);
    let projection = run.recorder.f32(Point::Projection);
    assert_eq!(bits(projection, 2), [0xbd49_62d8, 0x40b2_c145]);
    assert_eq!(projection[187 * 640].to_bits(), 0xc043_a009);
    assert_eq!(choices(&run.recorder).len(), 181);
    let mut expected = Vec::new();
    for (id, frame, times) in [
        (819, 103, 1),
        (857, 111, 10),
        (833, 117, 10),
        (857, 128, 1),
        (821, 140, 1),
        (857, 140, 1),
        (826, 165, 5),
        (819, 178, 10),
        (841, 181, 2),
        (841, 185, 1),
        (819, 185, 1),
        (841, 185, 1),
    ] {
        expected.extend(std::iter::repeat_n(Token { id, frame }, times));
    }
    assert_eq!(run.tokens("synth(188, 3)"), expected);
}

/// The decoder alone on the specification's synthetic frames (part 3, 13A), on every tier this machine runs: the
/// projection, the state after every step, every decision's choice and logits, and the emissions, bit for bit.
#[test]
fn decoder_only_sets_match_the_reference_engine_on_every_tier() {
    let test = "decoder_only_sets_match_the_reference_engine_on_every_tier";
    let Some(golden) = Golden::open(test) else {
        return;
    };
    for tier in Tier::available() {
        let Some(model) = model(test, tier, Precision::I8x2) else {
            return;
        };
        for (frames, seed) in SYNTHETIC {
            let what = format!("synth({frames}, {seed}) on {}", tier.name());
            let set = golden.decoder_synth(frames, seed);
            let enc = set.f32("enc");
            assert_bits_f32(
                &format!("{what}: enc"),
                &enc.shape,
                &enc.data,
                &synth(frames, seed),
            );
            let run = decode(model, enc.data, None);
            assert_decode_matches(&what, &set, "", run.tokens(&what), &run.recorder);
        }
    }
}

/// Every clip's whole encoder output, at both precisions, decodes as the reference engine decoded it; and so does every
/// 15 s window of the dictation path that has its own dumps. The decoder has no length limit, so the two clips
/// longer than 15 s are decoded whole too.
#[test]
fn every_clip_and_window_matches_the_reference_engine() {
    let test = "every_clip_and_window_matches_the_reference_engine";
    let Some(golden) = Golden::open(test) else {
        return;
    };
    let mut windows = 0;
    for precision in support::precisions() {
        let Some(model) = model(test, Tier::best(), precision) else {
            return;
        };
        let clips = golden.clips(precision);
        assert!(!clips.is_empty(), "no clips at {precision:?}");
        for clip in clips {
            let what = format!("{clip} at {precision:?}");
            let set = golden.clip(precision, &clip);
            let run = decode(model, set.f32("encoder_out").data, None);
            assert_decode_matches(&what, &set, "dec.", run.tokens(&what), &run.recorder);

            let listed = set.index()["chunks"]
                .as_array()
                .unwrap_or_else(|| panic!("{what}: no chunks"))
                .clone();
            for window in listed {
                let index = window["index"]
                    .as_u64()
                    .unwrap_or_else(|| panic!("{what}: a window has no index"))
                    as usize;
                let directory = golden
                    .run(precision)
                    .join("clips")
                    .join(&clip)
                    .join(format!("chunk{index}"));
                if !Path::new(&directory).join("index.json").is_file() {
                    // Digital silence is skipped by the dictation path, and the I8x1 run dumps no windows.
                    continue;
                }
                let what = format!("{what}, window {index}");
                let set = golden.chunk(precision, &clip, index);
                let run = decode(model, set.f32("encoder_out").data, None);
                let tokens = run.tokens(&what);
                assert_decode_matches(&what, &set, "dec.", tokens, &run.recorder);
                assert_eq!(
                    tokens,
                    listed_tokens(&window),
                    "{what}: the tokens the clip lists"
                );
                windows += 1;
            }
        }
    }
    assert!(windows > 0, "no window of any clip was compared");
}

/// The decode of `bias_names` with an invented dictionary (part 3, 13C): the graph built from the phrases the old
/// engine was given, the bonuses at the root, and every decision's choice, logits and biased score, the state after
/// every step and the emissions, bit for bit; and the bias changed what was heard.
#[test]
fn the_biased_decode_matches_the_reference_engine() {
    let test = "the_biased_decode_matches_the_reference_engine";
    let Some(golden) = Golden::open(test) else {
        return;
    };
    let Some(model) = model(test, Tier::best(), Precision::I8x2) else {
        return;
    };
    let biased = golden.biased();
    let graph = BiasGraph::new(&listed_phrases(&biased)).unwrap_or_else(|error| panic!("{error}"));
    let root = biased.f32("bonus_root");
    let bonuses: Vec<f32> = (0..1024)
        .map(|token| graph.step(BiasState::ROOT, token).bonus)
        .collect();
    assert_bits_f32("bonus_root", &root.shape, &root.data, &bonuses);

    let clip = golden.clip(Precision::I8x2, "bias_names");
    let run = decode(model, clip.f32("encoder_out").data, Some(&graph));
    let tokens = run.tokens("bias_names, biased");
    assert_decode_matches("bias_names, biased", &biased, "dec.", tokens, &run.recorder);
    let decisions = run
        .recorder
        .stacked_i32(|p| {
            matches!(
                p,
                Point::Decision {
                    part: DecisionPart::Choice,
                    ..
                }
            )
        })
        .len()
        / 4;
    let scores = run.recorder.stacked_f64(|p| {
        matches!(
            p,
            Point::Decision {
                part: DecisionPart::Score,
                ..
            }
        )
    });
    assert_eq!(scores.len(), decisions, "one score per biased decision");
    let unbiased = clip.i32("dec.emitted");
    assert_ne!(emitted(tokens), unbiased.data, "the bias changed nothing");
}

/// The dictionary turns the biased set's entries into the phrases the reference engine was given (validated with the
/// model's own tokenizer). A failure here is the dictionary's difference from the reference engine, not the decoder's.
#[test]
fn the_dictionary_gives_the_reference_engines_phrases() {
    let test = "the_dictionary_gives_the_reference_engines_phrases";
    let Some(golden) = Golden::open(test) else {
        return;
    };
    let Some(model) = model(test, Tier::best(), Precision::I8x2) else {
        return;
    };
    let biased = golden.biased();
    let entries: Vec<Entry> = biased.index()["entries"]
        .as_array()
        .unwrap_or_else(|| panic!("the biased set lists no entries"))
        .iter()
        .map(|entry| {
            let text = entry[0]
                .as_str()
                .unwrap_or_else(|| panic!("an entry has no text"));
            let strength = entry[1]
                .as_f64()
                .unwrap_or_else(|| panic!("an entry has no strength"))
                as f32;
            Entry::validate(text, strength, model.tokenizer())
                .unwrap_or_else(|error| panic!("entry {text:?}: {error}"))
        })
        .collect();
    let set = |phrases: Vec<Phrase>| -> BTreeSet<(Vec<u32>, u32)> {
        phrases
            .into_iter()
            .map(|phrase| (phrase.tokens, phrase.strength.to_bits()))
            .collect()
    };
    assert_eq!(
        set(phrases(&entries, model.tokenizer())),
        set(listed_phrases(&biased))
    );
}

/// A graph with no phrases decides exactly as no graph: the same choices, logits and tokens (part 3, 7.1), and
/// its scores are the chosen logits.
#[test]
fn an_empty_graph_decides_as_no_graph() {
    let test = "an_empty_graph_decides_as_no_graph";
    let Some(golden) = Golden::open(test) else {
        return;
    };
    let Some(model) = model(test, Tier::best(), Precision::I8x2) else {
        return;
    };
    let empty = BiasGraph::new(&[]).unwrap_or_else(|error| panic!("{error}"));
    for clip in ["names", "bias_names"] {
        let frames = golden.clip(Precision::I8x2, clip).f32("encoder_out").data;
        let plain = decode(model, frames.clone(), None);
        let biased = decode(model, frames, Some(&empty));
        assert_eq!(biased.tokens(clip), plain.tokens(clip), "{clip}: tokens");
        let choices = |run: &Decoded| {
            run.recorder.stacked_i32(|p| {
                matches!(
                    p,
                    Point::Decision {
                        part: DecisionPart::Choice,
                        ..
                    }
                )
            })
        };
        assert_eq!(choices(&biased), choices(&plain), "{clip}: choices");
        let logits = |run: &Decoded| {
            run.recorder.stacked_f32(|p| {
                matches!(
                    p,
                    Point::Decision {
                        part: DecisionPart::Logits,
                        ..
                    }
                )
            })
        };
        let plain_logits = logits(&plain);
        assert_bits_f32(clip, &[plain_logits.len()], &plain_logits, &logits(&biased));
        let chosen: Vec<f64> = plain_logits
            .as_chunks::<1030>()
            .0
            .iter()
            .zip(choices(&plain).as_chunks::<4>().0)
            .map(|(row, choice)| f64::from(row[choice[1] as usize]))
            .collect();
        let scores = biased.recorder.stacked_f64(|p| {
            matches!(
                p,
                Point::Decision {
                    part: DecisionPart::Score,
                    ..
                }
            )
        });
        assert_bits_f64(clip, &[chosen.len()], &chosen, &scores);
        assert!(
            !plain.recorder.entries.iter().any(|(p, _)| matches!(
                p,
                Point::Decision {
                    part: DecisionPart::Score,
                    ..
                }
            )),
            "{clip}: an unbiased decode records no score"
        );
    }
}

/// The flag is read before every decision (rulings E7, E11): set after decision 5's choice, the decode fails with
/// `Cancelled` and decides nothing more; set before the decode, it decides nothing at all. Needs the model only.
#[test]
fn a_cancelled_decode_stops_before_the_next_decision() {
    let test = "a_cancelled_decode_stops_before_the_next_decision";
    let Some(model) = model(test, Tier::best(), Precision::I8x2) else {
        return;
    };
    let encoded = EncoderOutput::new(synth(40, 7)).unwrap_or_else(|error| panic!("{error}"));
    let at = Point::Decision {
        index: 5,
        part: DecisionPart::Choice,
    };
    let mut probe = StopAt::new(at);
    let cancel = probe.cancel.clone();
    let result = model.decode(&encoded, None, &cancel, &mut probe);
    assert_eq!(result, Err(RecogniseError::Cancelled));
    let decided = indices(&probe.recorder, |point| match point {
        Point::Decision { index, .. } => Some(index),
        _ => None,
    });
    assert_eq!(
        decided.iter().max(),
        Some(&5),
        "decision 5 was made and nothing after it"
    );

    let cancel = Cancel::new();
    cancel.cancel();
    let mut recorder = Recorder::default();
    let result = model.decode(&encoded, None, &cancel, &mut recorder);
    assert_eq!(result, Err(RecogniseError::Cancelled));
    assert!(
        !recorder
            .entries
            .iter()
            .any(|(p, _)| matches!(p, Point::Decision { .. })),
        "a decode cancelled before it began decided something"
    );
}

/// Every tier, and thread counts 1, 3 and 4, give the same projection, logits and tokens (part 3, 8.4): on
/// `synth(188, 3)`, where every frame takes one chain, and on `synth(13, 1)`, whose last frame takes two. Needs the
/// model only.
#[test]
fn tiers_and_thread_counts_give_identical_decodes() {
    let test = "tiers_and_thread_counts_give_identical_decodes";
    let mut models = Vec::new();
    for tier in Tier::available() {
        for threads in [1, 3, support::THREADS] {
            let Some(model) = model_with(test, tier, Precision::I8x2, threads) else {
                return;
            };
            models.push((format!("{} with {threads} threads", tier.name()), model));
        }
    }
    for (frames, seed) in [(188, 3), (13, 1)] {
        let runs: Vec<(String, Decoded)> = models
            .iter()
            .map(|(name, model)| (name.clone(), decode(model, synth(frames, seed), None)))
            .collect();
        let (first_name, first) = &runs[0];
        let first_logits = first.recorder.stacked_f32(|p| {
            matches!(
                p,
                Point::Decision {
                    part: DecisionPart::Logits,
                    ..
                }
            )
        });
        for (name, run) in &runs[1..] {
            let what = format!("synth({frames}, {seed}): {name} against {first_name}");
            assert_eq!(run.tokens(&what), first.tokens(&what), "{what}: tokens");
            let projection = first.recorder.f32(Point::Projection);
            assert_bits_f32(
                &what,
                &[frames, 640],
                projection,
                run.recorder.f32(Point::Projection),
            );
            let logits = run.recorder.stacked_f32(|p| {
                matches!(
                    p,
                    Point::Decision {
                        part: DecisionPart::Logits,
                        ..
                    }
                )
            });
            assert_bits_f32(
                &what,
                &[first_logits.len() / 1030, 1030],
                &first_logits,
                &logits,
            );
        }
    }
}
