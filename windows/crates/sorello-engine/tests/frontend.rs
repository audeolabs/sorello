//! The front end (`Model::features`, part 1, section 4) against the reference engine, bit for bit: every stage of every
//! whole clip that fits one call, the features of every 15 s window, at every thread count and on every tier; and
//! its refusals.

mod support;

use sorello_engine::{Failure, MAX_CHUNK_SAMPLES, Model, Point, Precision, Tier};
use support::golden::{Golden, Set};
use support::recorder::{Recorded, Recorder, golden_name};
use support::{assert_bits_f32, assert_bits_f64};

/// What the front end records, in the order it computes them.
const STAGES: [Point; 6] = [
    Point::Power,
    Point::Mel,
    Point::LogMel,
    Point::NormMean,
    Point::NormInvStd,
    Point::Features,
];

/// The model the golden comparisons use. The front end does not depend on the precision.
fn model(test: &str) -> Option<&'static Model> {
    support::model(test, Tier::best(), Precision::I8x2)
}

/// The number in the index at `key`.
fn number(set: &Set, key: &str) -> usize {
    set.index()[key]
        .as_u64()
        .and_then(|value| usize::try_from(value).ok())
        .unwrap_or_else(|| panic!("the index has no number at {key}"))
}

/// The whole clips one call can take (at most `MAX_CHUNK_SAMPLES` samples; ruling E5), with their sets.
fn whole_clips(golden: &Golden) -> Vec<(String, Set)> {
    golden
        .clips(Precision::I8x2)
        .into_iter()
        .map(|clip| {
            let set = golden.clip(Precision::I8x2, &clip);
            (clip, set)
        })
        .filter(|(_, set)| number(set, "n") <= MAX_CHUNK_SAMPLES)
        .collect()
}

/// Every 15 s window of every clip the dictation path ran through the model (an all-zero window is skipped
/// there and has no tensors), named `<clip>/chunk<k>`.
fn windows(golden: &Golden) -> Vec<(String, Set)> {
    let mut windows = Vec::new();
    for clip in golden.clips(Precision::I8x2) {
        let whole = golden.clip(Precision::I8x2, &clip);
        let chunks = whole.index()["chunks"]
            .as_array()
            .unwrap_or_else(|| panic!("{clip}: the index lists no chunks"));
        for chunk in chunks {
            if chunk["skipped_digital_silence"].as_bool() == Some(true) {
                continue;
            }
            let index = chunk["index"]
                .as_u64()
                .and_then(|index| usize::try_from(index).ok())
                .unwrap_or_else(|| panic!("{clip}: a chunk has no index"));
            windows.push((
                format!("{clip}/chunk{index}"),
                golden.chunk(Precision::I8x2, &clip, index),
            ));
        }
    }
    windows
}

/// The front end's features of `samples`, with what it recorded.
fn run(model: &Model, what: &str, samples: &[f32]) -> (Vec<f32>, Recorder) {
    let mut recorder = Recorder::default();
    let features = model
        .features(samples, &mut recorder)
        .unwrap_or_else(|error| panic!("{what}: {error}"));
    assert_eq!(features.frames(), samples.len() / 160, "{what}: frames");
    (features.as_slice().to_vec(), recorder)
}

/// Asserts `features` are `set`'s `features`, bit for bit.
fn assert_features(what: &str, set: &Set, features: &[f32]) {
    let expected = set.f32("features");
    assert_bits_f32(
        &format!("{what}: features"),
        &expected.shape,
        &expected.data,
        features,
    );
}

#[test]
fn every_stage_of_every_whole_clip_is_the_reference_engines() {
    let test = "every_stage_of_every_whole_clip_is_the_reference_engines";
    let Some(golden) = Golden::open(test) else {
        return;
    };
    let Some(model) = model(test) else {
        return;
    };
    let clips = whole_clips(&golden);
    // Digital silence goes through the front end too: the whole-clip run does not skip it.
    assert!(clips.iter().any(|(clip, _)| clip == "silence"));
    assert!(
        clips.len() >= 12,
        "only {} whole clips fit one call",
        clips.len()
    );
    for (clip, set) in &clips {
        let samples = set.f32("samples_in").data;
        let (features, recorder) = run(model, clip, &samples);
        let recorded: Vec<Point> = recorder.entries.iter().map(|(point, _)| *point).collect();
        assert_eq!(recorded, STAGES, "{clip}: the points recorded, in order");
        for point in STAGES {
            let name = golden_name(point).unwrap_or_else(|| panic!("{point:?} has no golden name"));
            let what = format!("{clip}: {name}");
            match recorder.get(point) {
                Recorded::F32(got) => {
                    let expected = set.f32(&name);
                    assert_bits_f32(&what, &expected.shape, &expected.data, got);
                }
                Recorded::F64(got) => {
                    let expected = set.f64(&name);
                    assert_bits_f64(&what, &expected.shape, &expected.data, got);
                }
                other => panic!("{what}: recorded {other:?}"),
            }
        }
        assert_features(clip, set, &features);
    }
}

#[test]
fn the_features_of_every_window_are_the_reference_engines() {
    let test = "the_features_of_every_window_are_the_reference_engines";
    let Some(golden) = Golden::open(test) else {
        return;
    };
    let Some(model) = model(test) else {
        return;
    };
    let windows = windows(&golden);
    // The clips longer than one call are covered window by window, full 15 s windows among them.
    assert!(
        windows
            .iter()
            .any(|(_, set)| number(set, "len") == MAX_CHUNK_SAMPLES)
    );
    for (window, set) in &windows {
        let samples = set.f32("samples_in").data;
        let (features, _) = run(model, window, &samples);
        assert_features(window, set, &features);
    }
}

#[test]
fn every_tier_and_thread_count_gives_the_same_features() {
    let test = "every_tier_and_thread_count_gives_the_same_features";
    let Some(golden) = Golden::open(test) else {
        return;
    };
    // A short clip, and a full 15 s window, which divides into many parts.
    let sets = [
        ("short", golden.clip(Precision::I8x2, "short")),
        (
            "long_passage/chunk1",
            golden.chunk(Precision::I8x2, "long_passage", 1),
        ),
    ];
    for tier in Tier::available() {
        for threads in [1, 3, 6] {
            let Some(model) = support::model_with(test, tier, Precision::I8x2, threads) else {
                return;
            };
            for (name, set) in &sets {
                let what = format!("{name}, {}, {threads} threads", tier.name());
                let (features, _) = run(&model, &what, &set.f32("samples_in").data);
                assert_features(&what, set, &features);
            }
        }
    }
}

/// Samples that are not silence, invented.
fn tone(n: usize) -> Vec<f32> {
    (0..n)
        .map(|i| if i % 7 < 3 { 0.25 } else { -0.125 } + (i % 13) as f32 / 64.0)
        .collect()
}

#[test]
fn the_front_end_refuses_what_it_cannot_take_before_any_work() {
    let test = "the_front_end_refuses_what_it_cannot_take_before_any_work";
    let Some(model) = model(test) else {
        return;
    };
    let with = |mut samples: Vec<f32>, at: usize, value: f32| {
        samples[at] = value;
        samples
    };
    let cases = [
        ("no samples", Vec::new(), Failure::AudioTooShort),
        ("159 samples", tone(159), Failure::AudioTooShort),
        (
            "240 001 samples",
            tone(MAX_CHUNK_SAMPLES + 1),
            Failure::AudioTooLong,
        ),
        (
            "a NaN",
            with(tone(16_000), 100, f32::NAN),
            Failure::NonFiniteAudio,
        ),
        (
            "an infinity",
            with(tone(16_000), 15_999, f32::INFINITY),
            Failure::NonFiniteAudio,
        ),
        (
            "a negative infinity",
            with(tone(16_000), 0, f32::NEG_INFINITY),
            Failure::NonFiniteAudio,
        ),
        // A non-finite sample is refused first, whatever the length.
        (
            "a NaN in 159 samples",
            with(tone(159), 3, f32::NAN),
            Failure::NonFiniteAudio,
        ),
        (
            "an infinity in 240 001 samples",
            with(
                tone(MAX_CHUNK_SAMPLES + 1),
                MAX_CHUNK_SAMPLES,
                f32::INFINITY,
            ),
            Failure::NonFiniteAudio,
        ),
    ];
    for (what, samples, failure) in cases {
        let mut recorder = Recorder::default();
        assert_eq!(
            model.features(&samples, &mut recorder).err(),
            Some(failure),
            "{what}"
        );
        assert!(
            recorder.entries.is_empty(),
            "{what}: something was recorded"
        );
    }
}

#[test]
fn one_frame_of_audio_gives_one_frame_of_zeros() {
    let test = "one_frame_of_audio_gives_one_frame_of_zeros";
    let Some(model) = model(test) else {
        return;
    };
    let epsilon = f64::from(1e-5f32);
    for n in [160, 161, 250, 319] {
        let (features, recorder) = run(model, &format!("{n} samples"), &tone(n));
        assert_eq!(features.len(), 128, "{n} samples");
        assert!(
            features.iter().all(|value| value.to_bits() == 0),
            "{n} samples: a feature is not +0"
        );
        // With one frame the deviation is 0 (NeMo's 0/0), so each band's scale is 1 / eps.
        match recorder.get(Point::NormInvStd) {
            Recorded::F64(inverse) => assert!(
                inverse.iter().all(|&value| value == 1.0 / epsilon),
                "{n} samples: the scale is not 1 / eps"
            ),
            other => panic!("NormInvStd holds {other:?}"),
        }
    }
    let (features, _) = run(model, "320 samples", &tone(320));
    assert_eq!(features.len(), 2 * 128);
}
