//! The encoder (part 2) against the reference engine's dumps, bit for bit, at both precisions, on every tier and at
//! every thread count; and its refusals: cancellation between layers (ruling E7) and a non-finite activation.
//!
//! A clip's whole-clip run is compared when it fits one call (at most `MAX_CHUNK_SAMPLES`, ruling E5), and every
//! clip's 15 s windows are compared one by one, so the two long clips are covered window by window.

mod support;

use std::collections::BTreeSet;

use sorello_engine::{
    Cancel, EncoderOutput, Failure, Features, LayerStep, MAX_CHUNK_SAMPLES, Model, NoProbe, Point,
    Precision, RecogniseError, Tier,
};
use support::golden::{Golden, Set};
use support::recorder::{Recorded, Recorder, StopAt, golden_name};
use support::{assert_bits_f32, assert_same, model, model_with, precisions};

/// The names of the encoder's dumps inside a set: every layer-0 step, every layer and the output.
fn is_encoder_dump(name: &str) -> bool {
    name.starts_with("l0.") || name.starts_with("layer.") || name == "encoder_out"
}

/// The tensor names a set's index lists.
fn tensor_names(set: &Set) -> BTreeSet<String> {
    set.index()["tensors"]
        .as_array()
        .map(|tensors| {
            tensors
                .iter()
                .filter_map(|tensor| tensor["name"].as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default()
}

/// The clips whose whole-clip run fits one recognition call, sorted.
fn whole_clips(golden: &Golden) -> Vec<String> {
    golden
        .clips(Precision::I8x2)
        .into_iter()
        .filter(|clip| {
            let samples = golden.clip(Precision::I8x2, clip).index()["n"].as_u64();
            samples.is_some_and(|n| n <= MAX_CHUNK_SAMPLES as u64)
        })
        .collect()
}

/// The 15 s windows of `clip` that ran through the model (an all-zero window is skipped on the dictation path), as
/// their indices.
fn windows(golden: &Golden, clip: &str) -> Vec<usize> {
    let set = golden.clip(Precision::I8x2, clip);
    set.index()["chunks"]
        .as_array()
        .map(|chunks| {
            chunks
                .iter()
                .filter(|chunk| chunk["skipped_digital_silence"] != true)
                .filter_map(|chunk| chunk["index"].as_u64().map(|index| index as usize))
                .collect()
        })
        .unwrap_or_default()
}

/// The encoder's input stored in `set` (the front end does not read the precision, so the `I8x2` run's features
/// are every run's).
fn features(set: &Set) -> Features {
    Features::new(set.f32("features").data)
        .unwrap_or_else(|error| panic!("the golden features are not features: {error}"))
}

/// `model.encode`, which must succeed.
fn encode(
    what: &str,
    model: &Model,
    features: &Features,
    recorder: &mut Recorder,
) -> EncoderOutput {
    model
        .encode(features, &Cancel::new(), recorder)
        .unwrap_or_else(|error| panic!("{what}: the encoder failed: {error}"))
}

/// Compares every recorded point whose golden tensor `set` holds, bit for bit, and returns the names compared.
fn compare_recorded(what: &str, set: &Set, recorder: &Recorder) -> BTreeSet<String> {
    let mut compared = BTreeSet::new();
    for (point, value) in &recorder.entries {
        let Some(name) = golden_name(*point) else {
            continue;
        };
        if !set.has(&name) {
            continue;
        }
        let label = format!("{what}: {name}");
        match value {
            Recorded::F32(values) => {
                let expected = set.f32(&name);
                assert_bits_f32(&label, &expected.shape, &expected.data, values);
            }
            Recorded::I8(values) => {
                let expected = set.i8(&name);
                assert_same(&label, &expected.shape, &expected.data, values);
            }
            other => panic!("{label}: recorded {other:?}, which no encoder dump holds"),
        }
        assert!(compared.insert(name), "{label}: recorded twice");
    }
    compared
}

/// At `I8x2`, every clip that fits one call: every layer-0 step (the quantised norm included), every layer and the
/// output equal the reference engine's, and nothing the reference engine dumped for the encoder went uncompared.
#[test]
fn every_dumped_step_matches_the_reference_engine_at_i8x2() {
    let test = "every_dumped_step_matches_the_reference_engine_at_i8x2";
    let Some(golden) = Golden::open(test) else {
        return;
    };
    let Some(model) = model(test, Tier::best(), Precision::I8x2) else {
        return;
    };
    let clips = whole_clips(&golden);
    assert_eq!(clips.len(), 12, "the clips that fit one call");
    for clip in clips {
        let set = golden.clip(Precision::I8x2, &clip);
        let mut recorder = Recorder::default();
        encode(&clip, model, &features(&set), &mut recorder);
        let compared = compare_recorded(&clip, &set, &recorder);
        let dumped: BTreeSet<String> = tensor_names(&set)
            .into_iter()
            .filter(|name| is_encoder_dump(name))
            .collect();
        let missed: Vec<&String> = dumped.difference(&compared).collect();
        assert!(
            missed.is_empty(),
            "{clip}: dumped but not recorded: {missed:?}"
        );
        assert!(
            compared.contains("l0.ff1.ln.q1") && compared.contains("layer.23"),
            "{clip}: the layer-0 steps and every layer are dumped for each whole clip"
        );
    }
}

/// At `I8x2`, every 15 s window of every clip, the two long ones included: the encoder output equals the old
/// engine's.
#[test]
fn every_window_matches_the_reference_engine_at_i8x2() {
    let test = "every_window_matches_the_reference_engine_at_i8x2";
    let Some(golden) = Golden::open(test) else {
        return;
    };
    let Some(model) = model(test, Tier::best(), Precision::I8x2) else {
        return;
    };
    let mut count = 0;
    for clip in golden.clips(Precision::I8x2) {
        for index in windows(&golden, &clip) {
            let what = format!("{clip} window {index}");
            let set = golden.chunk(Precision::I8x2, &clip, index);
            let encoded = encode(&what, model, &features(&set), &mut Recorder::default());
            let expected = set.f32("encoder_out");
            assert_bits_f32(&what, &expected.shape, &expected.data, encoded.as_slice());
            count += 1;
        }
    }
    // One window per clip but silence (skipped), two for the 20 s clip and four for the long passage.
    assert_eq!(count, 17, "the windows compared");
}

/// At `I8x1`, every clip that fits one call: the encoder output equals the reference engine's. (The reference engine
/// dumped nothing inside the encoder at `I8x1`, and no windows.)
#[test]
fn every_clip_matches_the_reference_engine_at_i8x1() {
    let test = "every_clip_matches_the_reference_engine_at_i8x1";
    let Some(golden) = Golden::open(test) else {
        return;
    };
    let Some(model) = model(test, Tier::best(), Precision::I8x1) else {
        return;
    };
    for clip in whole_clips(&golden) {
        let input = features(&golden.clip(Precision::I8x2, &clip));
        let mut recorder = Recorder::default();
        let encoded = encode(&clip, model, &input, &mut recorder);
        let expected = golden.clip(Precision::I8x1, &clip).f32("encoder_out");
        assert_bits_f32(&clip, &expected.shape, &expected.data, encoded.as_slice());
        // The quantised norm has no second component at I8x1.
        assert!(
            !recorder.entries.iter().any(|(point, _)| matches!(
                point,
                Point::Layer {
                    step: LayerStep::Ff1LnQ1,
                    ..
                }
            )),
            "{clip}: a second component was recorded at I8x1"
        );
    }
}

/// Every tier this machine runs, at 1, 3 and 6 threads, gives the same encoder output at both precisions, and it
/// is the reference engine's.
#[test]
fn every_tier_and_thread_count_gives_the_same_bits() {
    let test = "every_tier_and_thread_count_gives_the_same_bits";
    let Some(golden) = Golden::open(test) else {
        return;
    };
    // Each model is loaded once and freed before the next.
    for precision in precisions() {
        for tier in Tier::available() {
            for threads in [1, 3, 6] {
                let Some(model) = model_with(test, tier, precision, threads) else {
                    return;
                };
                for clip in ["short", "dictation_commands"] {
                    let input = features(&golden.clip(Precision::I8x2, clip));
                    let expected = golden.clip(precision, clip).f32("encoder_out");
                    let what = format!("{clip}, {precision:?}, {}, {threads} threads", tier.name());
                    let encoded = model
                        .encode(&input, &Cancel::new(), &mut NoProbe)
                        .unwrap_or_else(|error| panic!("{what}: the encoder failed: {error}"));
                    assert_bits_f32(&what, &expected.shape, &expected.data, encoded.as_slice());
                }
            }
        }
    }
}

/// Deterministic features of about the size normalised log-mel features have, for the tests that need only the
/// model: `frames` frames from a 64-bit LCG, each value in `[-2, 2)`.
fn invented_features(frames: usize) -> Features {
    let mut state: u64 = 0x5eed;
    let values = (0..frames * Features::WIDTH)
        .map(|_| {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            ((state >> 40) as f32 / 16_777_216.0) * 4.0 - 2.0
        })
        .collect();
    Features::new(values).unwrap_or_else(|error| panic!("invented features: {error}"))
}

/// A flag set after layer 3 stops the encoder before layer 4 begins (ruling E7): `Cancelled`, with nothing of
/// layer 4 computed and no output.
#[test]
fn cancelling_after_a_layer_stops_before_the_next() {
    let test = "cancelling_after_a_layer_stops_before_the_next";
    for precision in precisions() {
        let Some(model) = model(test, Tier::best(), precision) else {
            return;
        };
        let mut probe = StopAt::new(Point::Layer {
            layer: 3,
            step: LayerStep::Out,
        });
        let cancel = probe.cancel.clone();
        let result = model.encode(&invented_features(120), &cancel, &mut probe);
        assert_eq!(
            result.err(),
            Some(RecogniseError::Cancelled),
            "{precision:?}"
        );
        let points: Vec<Point> = probe
            .recorder
            .entries
            .iter()
            .map(|(point, _)| *point)
            .collect();
        assert!(
            points.contains(&probe.at),
            "{precision:?}: layer 3 ran to its end"
        );
        assert!(
            !points
                .iter()
                .any(|point| matches!(point, Point::Layer { layer: 4.., .. } | Point::EncoderOut)),
            "{precision:?}: something after layer 3 was computed"
        );
    }
}

/// Features so large that the subsampling overflows reach the first 1-bit projection as non-finite values, and the
/// encoder fails with `NonFiniteActivation` (part 2, 1.2) rather than producing frames.
#[test]
fn a_non_finite_activation_fails_the_encoder() {
    let test = "a_non_finite_activation_fails_the_encoder";
    for precision in precisions() {
        let Some(model) = model(test, Tier::best(), precision) else {
            return;
        };
        let features = Features::new(vec![3e38; 80 * Features::WIDTH])
            .unwrap_or_else(|error| panic!("features: {error}"));
        let result = model.encode(&features, &Cancel::new(), &mut NoProbe);
        assert_eq!(
            result.err(),
            Some(RecogniseError::Failed(Failure::NonFiniteActivation)),
            "{precision:?}"
        );
    }
}
