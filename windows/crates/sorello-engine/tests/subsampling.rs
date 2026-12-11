//! The subsampling and the relative position embedding (part 2, 3.1 and 3.2), bit for bit against the reference engine,
//! through `Model::encode` and its probe.
//!
//! The subsampling runs before the first cancellation check, so a probe that cancels at `SubOut` lets these tests
//! compare it without the conformer layers. The position embedding is recorded after the subsampling and checked
//! after layer 0, so those tests run layer 0 too.

mod support;

use sorello_engine::{Failure, Features, Model, Point, Precision, RecogniseError, Tier};
use support::golden::{Golden, Set};
use support::recorder::{Recorder, StopAt, golden_name};
use support::{assert_bits_f32, model, model_with, precisions};

/// The subsampling's recorded stages, in order.
const STAGES: [Point; 5] = [
    Point::SubConv2,
    Point::SubConv3,
    Point::SubConv5,
    Point::SubConv6,
    Point::SubOut,
];

/// The most feature frames `encode` takes: 1504 give `L(L(L(1504))) = 188` encoder frames, 1505 give 189.
const MOST_FEATURE_FRAMES: usize = 1504;

/// The longest whole chunk: 15 s of 10 ms frames (ruling E5).
const CHUNK_FRAMES: usize = 1500;

/// `L(L(L(m)))`, the encoder frames for `m` feature frames (part 2, 1.2).
fn encoder_frames(m: usize) -> usize {
    m.div_ceil(2).div_ceil(2).div_ceil(2)
}

/// Runs `encode` on `features` (frame-major, 128 per frame) with a probe that cancels after `at`, checks that it
/// was cancelled, and returns what was recorded.
fn encode_until(model: &Model, features: &[f32], at: Point) -> Recorder {
    let features = Features::new(features.to_vec()).unwrap_or_else(|error| panic!("{error}"));
    let mut stop = StopAt::new(at);
    let cancel = stop.cancel.clone();
    let result = model.encode(&features, &cancel, &mut stop);
    assert_eq!(
        result.err(),
        Some(RecogniseError::Cancelled),
        "a probe that cancels at {at:?} ends the encode"
    );
    stop.recorder
}

/// The whole-clip set's `T`.
fn frames_of(set: &Set) -> usize {
    set.index()["T"]
        .as_u64()
        .unwrap_or_else(|| panic!("a clip's index has T")) as usize
}

/// Every clip whose whole-clip run fits one call (`T <= 188`), at both precisions: the five stages equal the old
/// engine's `I8x2` dumps, which serve both runs because the subsampling does not read the precision (part 2, 1.3).
#[test]
fn every_clip_is_subsampled_as_the_reference_engine_does() {
    let test = "every_clip_is_subsampled_as_the_reference_engine_does";
    let Some(golden) = Golden::open(test) else {
        return;
    };
    let mut compared = 0;
    for precision in precisions() {
        let Some(model) = model(test, Tier::best(), precision) else {
            return;
        };
        for clip in golden.clips(Precision::I8x2) {
            let set = golden.clip(Precision::I8x2, &clip);
            if frames_of(&set) > 188 {
                // Out of one call's reach (ruling E5); window by window below.
                continue;
            }
            let features = set.f32("features");
            let recorded = encode_until(model, &features.data, Point::SubOut);
            for point in STAGES {
                let name = golden_name(point).unwrap_or_default();
                let expected = set.f32(&name);
                assert_bits_f32(
                    &format!("{clip} {name} at {precision:?}"),
                    &expected.shape,
                    &expected.data,
                    recorded.f32(point),
                );
            }
            compared += 1;
        }
    }
    assert_eq!(compared, 24, "twelve clips at two precisions");
}

/// The two clips longer than one call (`medium_20s`, `long_passage`) in windows of the whole clip's features, each
/// at most 15 s and starting on a multiple of 8 frames: every row of the reference engine's whole-clip `sub.out` is
/// compared in a window where it does not depend on the window's edges. A row `t` of a window starting at feature
/// frame `8a` reads frames `8t - 7` to `8t + 7` of it, so it equals row `a + t` of the whole clip when those frames
/// are all in the window, or when the window's edge is the clip's own. Each window is a full `T = 188` run but the
/// last.
#[test]
fn the_long_clips_are_subsampled_as_the_reference_engine_does_window_by_window() {
    let test = "the_long_clips_are_subsampled_as_the_reference_engine_does_window_by_window";
    let Some(golden) = Golden::open(test) else {
        return;
    };
    let Some(model) = model(test, Tier::best(), Precision::I8x2) else {
        return;
    };
    let mut long = 0;
    for clip in golden.clips(Precision::I8x2) {
        let set = golden.clip(Precision::I8x2, &clip);
        let frames = frames_of(&set);
        if frames <= 188 {
            continue;
        }
        long += 1;
        let features = set.f32("features");
        let expected = set.f32("sub.out");
        let total = features.rows();
        assert_eq!(expected.rows(), frames, "{clip}: sub.out has T rows");
        // The first whole-clip row not yet compared.
        let mut next = 0;
        while next < frames {
            // Row `next` is the window's row 1 (or row 0 of the first window), which its top edge does not reach.
            let start = next.saturating_sub(1);
            let first = start * 8;
            let last_window = total - first <= MOST_FEATURE_FRAMES;
            let end = if last_window {
                total
            } else {
                first + CHUNK_FRAMES
            };
            let recorded =
                encode_until(model, &features.data[first * 128..end * 128], Point::SubOut);
            let out = recorded.f32(Point::SubOut);
            let rows = encoder_frames(end - first);
            assert_eq!(out.len(), rows * 1024, "{clip}: frames {first}..{end}");
            let exact =
                |t: usize| (start == 0 || t >= 1) && (last_window || 8 * t + 7 < end - first);
            let through = (0..rows).filter(|&t| exact(t)).max().unwrap_or(0);
            for t in (next - start)..=through {
                assert_bits_f32(
                    &format!(
                        "{clip} sub.out row {} (window from frame {first})",
                        start + t
                    ),
                    &[1024],
                    expected.row(start + t),
                    &out[t * 1024..(t + 1) * 1024],
                );
            }
            next = start + through + 1;
        }
    }
    assert_eq!(long, 2, "medium_20s and long_passage");
}

/// Every tier at 1, 3 and 6 threads gives the scalar reference's five stages, bit for bit, on two clips: the
/// shortest (`tiny_20ms`, 3 feature frames, `T = 1`) and a full 15 s window of `long_passage` (`T = 188`), and on
/// prefixes of the latter that give the lengths in between an odd number of rows, so the rows are cut unevenly.
/// `tiny_20ms`'s are also the reference engine's.
#[test]
fn every_tier_and_thread_count_subsamples_alike() {
    let test = "every_tier_and_thread_count_subsamples_alike";
    let Some(golden) = Golden::open(test) else {
        return;
    };
    let Some(reference) = model_with(test, Tier::SCALAR, Precision::I8x1, 1) else {
        return;
    };
    let tiny = golden.clip(Precision::I8x2, "tiny_20ms");
    let long = golden.clip(Precision::I8x2, "long_passage").f32("features");
    let mut inputs = vec![("tiny_20ms".to_owned(), tiny.f32("features").data)];
    for frames in [4, 9, 17, 61, 203, CHUNK_FRAMES] {
        inputs.push((
            format!("long_passage's first {frames} frames"),
            long.data[..frames * 128].to_vec(),
        ));
    }
    let expected: Vec<Recorder> = inputs
        .iter()
        .map(|(_, features)| encode_until(&reference, features, Point::SubOut))
        .collect();
    assert_eq!(
        expected[0].f32(Point::SubOut).len(),
        1024,
        "tiny_20ms is one frame"
    );
    for point in STAGES {
        let name = golden_name(point).unwrap_or_default();
        let dump = tiny.f32(&name);
        assert_bits_f32(
            &format!("tiny_20ms {name}, scalar, 1 thread"),
            &dump.shape,
            &dump.data,
            expected[0].f32(point),
        );
    }
    for tier in Tier::available() {
        for threads in [1, 3, 6] {
            if tier == Tier::SCALAR && threads == 1 {
                continue;
            }
            let Some(model) = model_with(test, tier, Precision::I8x1, threads) else {
                return;
            };
            for ((what, features), expected) in inputs.iter().zip(&expected) {
                let recorded = encode_until(&model, features, Point::SubOut);
                for point in STAGES {
                    let reference = expected.f32(point);
                    assert_bits_f32(
                        &format!("{what}, {point:?}, {} with {threads} threads", tier.name()),
                        &[reference.len()],
                        reference,
                        recorded.f32(point),
                    );
                }
            }
        }
    }
}

/// Features that would give more than 188 frames are refused before anything is computed (ruling E5); 1504 frames,
/// the most that give 188, are subsampled.
#[test]
fn more_than_188_frames_are_refused_before_any_work() {
    let test = "more_than_188_frames_are_refused_before_any_work";
    let Some(model) = model(test, Tier::best(), Precision::I8x1) else {
        return;
    };
    let too_long = Features::new(vec![0.0; (MOST_FEATURE_FRAMES + 1) * 128])
        .unwrap_or_else(|error| panic!("{error}"));
    let mut stop = StopAt::new(Point::SubOut);
    let cancel = stop.cancel.clone();
    assert_eq!(
        model.encode(&too_long, &cancel, &mut stop).err(),
        Some(RecogniseError::Failed(Failure::AudioTooLong))
    );
    assert!(stop.recorder.entries.is_empty(), "nothing was computed");
    let longest = encode_until(model, &vec![0.0; MOST_FEATURE_FRAMES * 128], Point::SubOut);
    assert_eq!(longest.f32(Point::SubOut).len(), 188 * 1024);
}

/// The embedding for 188 frames is the reference engine's `pos_emb_188` (whose SHA-256 part 2, 6.4 gives; the unit
/// tests check the table against it without golden data), recorded at `PositionEmbedding` for a full 15 s window.
#[test]
fn the_position_embedding_for_15_s_is_the_reference_engine_s() {
    let test = "the_position_embedding_for_15_s_is_the_reference_engine_s";
    let Some(golden) = Golden::open(test) else {
        return;
    };
    let Some(model) = model(test, Tier::best(), Precision::I8x1) else {
        return;
    };
    let window = golden
        .chunk(Precision::I8x2, "long_passage", 0)
        .f32("features");
    assert_eq!(window.shape, [CHUNK_FRAMES, 128]);
    let recorded = encode_until(model, &window.data, Point::PositionEmbedding);
    let expected = golden.tables().f32("pos_emb_188");
    assert_bits_f32(
        "pos_emb_188",
        &expected.shape,
        &expected.data,
        recorded.f32(Point::PositionEmbedding),
    );
}

/// Clip `short`'s embedding (`T = 23`) is its `pos_emb`: the centre 45 rows of the table.
#[test]
fn a_short_clip_s_position_embedding_is_the_reference_engine_s() {
    let test = "a_short_clip_s_position_embedding_is_the_reference_engine_s";
    let Some(golden) = Golden::open(test) else {
        return;
    };
    let Some(model) = model(test, Tier::best(), Precision::I8x1) else {
        return;
    };
    let set = golden.clip(Precision::I8x2, "short");
    let recorded = encode_until(model, &set.f32("features").data, Point::PositionEmbedding);
    let expected = set.f32("pos_emb");
    assert_eq!(expected.shape, [45, 1024]);
    assert_bits_f32(
        "short pos_emb",
        &expected.shape,
        &expected.data,
        recorded.f32(Point::PositionEmbedding),
    );
}
