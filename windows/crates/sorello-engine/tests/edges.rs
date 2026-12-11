//! Inputs no golden clip has: audio at each length limit and one past it, silence, a click, audio at and beyond full
//! scale, non-finite samples anywhere, the largest dictionary, and models whose tensors are well formed but hostile.
//! Each must end in a defined result or a defined error, never a panic or a hang.
//!
//! The tests on the pinned model need `SORELLO_MODEL_DIR` and say loudly when they are skipped. The hostile models are
//! small fakes, all zeros but for what a test sets, so those tests always run.

mod support;

use std::sync::Arc;
use std::sync::mpsc;
use std::time::Duration;

use sorello_chunk::{Chunk, HeardWord, Token};
use sorello_dictionary::{BiasGraph, DictionarySnapshot, Entry, PreparedDictionary, Tokenizer};
use sorello_engine::{
    Cancel, EncoderOutput, Engine, Failure, Features, MAX_CHUNK_SAMPLES, Model, NoProbe, Point,
    Precision, Recognise, RecogniseError, Tier, TranscribeError,
};
use support::fake::Fake;
use support::recorder::Recorder;

/// Invented, speech-like noise: `samples` values in bursts of varying loudness, at most 0.3 in magnitude.
fn noise(samples: usize, seed: u32) -> Vec<f32> {
    let mut state = seed.wrapping_mul(2_654_435_761).wrapping_add(1);
    (0..samples)
        .map(|i| {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let value = (state >> 8) as f32 / (1 << 24) as f32 - 0.5;
            value * (0.2 + 0.4 * ((i / 1600) % 4) as f32 / 3.0)
        })
        .collect()
}

/// How many feature frames the front end made, from what it recorded.
fn feature_frames(recorder: &Recorder) -> usize {
    recorder.f32(Point::Features).len() / Features::WIDTH
}

/// The pinned model at the app's precision, or `None` (skipped loudly).
fn model(test: &str) -> Option<&'static Model> {
    support::model(test, Tier::best(), Precision::I8x1)
}

// The pinned model: lengths.

/// `recognise` at each limit of part 1, 6.1: one sample, the front end's minimum and one under it, the padding
/// threshold and one each side of it, the longest chunk and one past it. Under 480 samples the chunk is padded with
/// zeros to 480, so it gives exactly what the padded chunk gives, from three feature frames.
#[test]
fn recognise_at_each_length_limit() {
    let test = "recognise_at_each_length_limit";
    let Some(model) = model(test) else {
        return;
    };
    let audio = noise(MAX_CHUNK_SAMPLES + 1, 1);
    for length in [1, 159, 160, 161, 479, 480, 481] {
        let samples = &audio[..length];
        let mut recorder = Recorder::default();
        let words = model.recognise(samples, 0, None, &Cancel::new(), &mut recorder);
        assert!(words.is_ok(), "{length} samples: {words:?}");
        assert_eq!(
            feature_frames(&recorder),
            length.max(480) / 160,
            "{length} samples"
        );
        if length < 480 {
            let mut padded = samples.to_vec();
            padded.resize(480, 0.0);
            assert_eq!(
                words,
                model.recognise(&padded, 0, None, &Cancel::new(), &mut NoProbe),
                "{length} samples recognise as their padding to 480"
            );
        }
    }

    let mut recorder = Recorder::default();
    let longest = model.recognise(
        &audio[..MAX_CHUNK_SAMPLES],
        0,
        None,
        &Cancel::new(),
        &mut recorder,
    );
    assert!(longest.is_ok(), "the longest chunk: {longest:?}");
    assert_eq!(feature_frames(&recorder), 1500);
    assert_eq!(
        recorder.f32(Point::EncoderOut).len(),
        188 * EncoderOutput::WIDTH
    );

    let mut recorder = Recorder::default();
    assert_eq!(
        model.recognise(&audio, 0, None, &Cancel::new(), &mut recorder),
        Err(RecogniseError::Failed(Failure::AudioTooLong)),
        "one sample past the longest chunk"
    );
    assert!(
        recorder.entries.is_empty(),
        "a refused chunk recorded points"
    );
    // Silence is tested before length (part 1, 6.1): zeros of any length are silence.
    assert_eq!(
        model.recognise(
            &vec![0.0; MAX_CHUNK_SAMPLES + 1],
            0,
            None,
            &Cancel::new(),
            &mut NoProbe
        ),
        Ok(Vec::new())
    );
}

/// `features` at its own limits (part 1, 4.7): none and 159 samples make no frame, 160 make one (whose deviation is
/// zero, so every feature is zero), 240 000 make 1500, and 240 001 are too many.
#[test]
fn features_at_each_length_limit() {
    let test = "features_at_each_length_limit";
    let Some(model) = model(test) else {
        return;
    };
    let audio = noise(MAX_CHUNK_SAMPLES + 1, 2);
    for (length, expected) in [
        (0, Err(Failure::AudioTooShort)),
        (159, Err(Failure::AudioTooShort)),
        (160, Ok(1)),
        (319, Ok(1)),
        (320, Ok(2)),
        (MAX_CHUNK_SAMPLES, Ok(1500)),
        (MAX_CHUNK_SAMPLES + 1, Err(Failure::AudioTooLong)),
    ] {
        let features = model.features(&audio[..length], &mut NoProbe);
        assert_eq!(
            features
                .as_ref()
                .map(Features::frames)
                .map_err(|&error| error),
            expected,
            "{length} samples"
        );
        if length == 160 {
            let features = features.expect("one frame");
            assert!(features.as_slice().iter().all(|&value| value == 0.0));
        }
    }
}

/// The encoder takes at most 1504 feature frames (188 encoder frames, ruling E5) and refuses more with
/// `AudioTooLong` before computing or recording anything; the fewest it takes is one.
#[test]
fn the_encoder_refuses_more_than_188_frames() {
    let test = "the_encoder_refuses_more_than_188_frames";
    let Some(model) = model(test) else {
        return;
    };
    let ramp = |frames: usize| {
        Features::new(
            (0..frames * Features::WIDTH)
                .map(|i| ((i % 97) as f32 - 48.0) / 24.0)
                .collect(),
        )
        .expect("whole frames")
    };
    let mut recorder = Recorder::default();
    assert_eq!(
        model.encode(&ramp(1505), &Cancel::new(), &mut recorder),
        Err(RecogniseError::Failed(Failure::AudioTooLong))
    );
    assert!(
        recorder.entries.is_empty(),
        "a refused input recorded points"
    );
    for (features, frames) in [(1504, 188), (1, 1)] {
        let encoded = model
            .encode(&ramp(features), &Cancel::new(), &mut NoProbe)
            .unwrap_or_else(|error| panic!("{features} frames: {error}"));
        assert_eq!(encoded.frames(), frames, "{features} feature frames");
    }
}

/// Features made by hand are held to what the front end gives: every value finite. One that is not is refused when
/// the features are made, wherever it lies, so the encoder never meets it (ruling E25). The largest and the
/// smallest finite values are features like any other.
#[test]
fn features_made_by_hand_must_be_finite() {
    let frames = 2 * Features::WIDTH;
    for bad in [f32::NAN, -f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        for at in [0, 1, Features::WIDTH - 1, Features::WIDTH, frames - 1] {
            let mut values = vec![0.25_f32; frames];
            values[at] = bad;
            assert!(Features::new(values).is_err(), "{bad} at {at}");
        }
    }
    for finite in [f32::MAX, f32::MIN, f32::from_bits(1), -0.0] {
        assert!(Features::new(vec![finite; frames]).is_ok(), "{finite}");
    }
}

// The pinned model: what the audio holds.

/// Quiet, sparse, loud and overloaded audio all give words: subnormal noise, a single click, full-scale square waves,
/// the 2.2 the capture can deliver after resampling, and samples as large as 1e15.
#[test]
fn quiet_sparse_and_loud_audio_give_words() {
    let test = "quiet_sparse_and_loud_audio_give_words";
    let Some(model) = model(test) else {
        return;
    };
    let mut click = vec![0.0; 16_000];
    click[8_000] = 1.0;
    let subnormal: Vec<f32> = (0..16_000)
        .map(|i| f32::from_bits(1 + (i as u32 % 7)) * if i % 2 == 0 { 1.0 } else { -1.0 })
        .collect();
    for (what, samples) in [
        ("subnormal noise", subnormal),
        ("one click", click),
        ("a full-scale square wave", square(1.0)),
        ("a square wave at 2.2", square(2.2)),
        ("a square wave at 1e15", square(1e15)),
    ] {
        let mut recorder = Recorder::default();
        let words = model.recognise(&samples, 0, None, &Cancel::new(), &mut recorder);
        assert!(words.is_ok(), "{what}: {words:?}");
        assert!(
            recorder
                .f32(Point::Features)
                .iter()
                .all(|value| value.is_finite()),
            "{what}: the features are finite"
        );
    }
}

/// A one-second square wave of `amplitude`, period 80 samples.
fn square(amplitude: f32) -> Vec<f32> {
    (0..16_000)
        .map(|i| {
            if (i / 40) % 2 == 0 {
                amplitude
            } else {
                -amplitude
            }
        })
        .collect()
}

/// Finite samples so large that the features computed from them are not finite (the power spectrum overflows
/// from about 3e18) are refused like a non-finite sample, before the encoder runs and with nothing recorded (ruling
/// E25): by `features`, by `recognise`, and so by a dictation.
#[test]
fn samples_whose_features_overflow_are_refused() {
    let test = "samples_whose_features_overflow_are_refused";
    let Some(model) = model(test) else {
        return;
    };
    for amplitude in [3e18, 1e19, 1e20, 1e30, f32::MAX] {
        let samples = square(amplitude);
        let mut recorder = Recorder::default();
        assert_eq!(
            model.features(&samples, &mut recorder).err(),
            Some(Failure::NonFiniteAudio),
            "features at {amplitude:e}"
        );
        assert_eq!(
            model.recognise(&samples, 0, None, &Cancel::new(), &mut recorder),
            Err(RecogniseError::Failed(Failure::NonFiniteAudio)),
            "recognise at {amplitude:e}"
        );
        assert!(
            recorder.entries.is_empty(),
            "{amplitude:e}: a refusal recorded points"
        );
    }
}

/// The loudest square wave tried whose features are finite (1e18) is recognised, and its features and encoder output
/// are the bits the engine gave before ruling E25 added its check: the check changes nothing where it passes.
#[test]
fn the_loudest_finite_features_keep_their_bits() {
    use sha2::Digest;
    let test = "the_loudest_finite_features_keep_their_bits";
    let Some(model) = model(test) else {
        return;
    };
    let mut recorder = Recorder::default();
    let words = model
        .recognise(&square(1e18), 0, None, &Cancel::new(), &mut recorder)
        .expect("finite features are recognised");
    assert_eq!(
        words,
        vec![HeardWord {
            text: "Yeah.".to_owned(),
            start: 11_520
        }]
    );
    let mut hash = sha2::Sha256::new();
    for value in recorder
        .f32(Point::Features)
        .iter()
        .chain(recorder.f32(Point::EncoderOut))
    {
        hash.update(value.to_le_bytes());
    }
    let hex: String = hash
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    assert_eq!(
        hex,
        "32a0c28d330077902392b90366f3a96fdd3fac3387190e8ddfaa805971bc9fbd"
    );
}

/// A NaN or an infinity anywhere in a chunk fails it before anything runs: first, last, among zeros, and past the
/// longest chunk (non-finite samples are refused before length, part 1, 6.1).
#[test]
fn a_non_finite_sample_anywhere_fails_the_chunk() {
    let test = "a_non_finite_sample_anywhere_fails_the_chunk";
    let Some(model) = model(test) else {
        return;
    };
    for bad in [f32::NAN, -f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        for (length, at, zeros) in [
            (480, 0, false),
            (MAX_CHUNK_SAMPLES, MAX_CHUNK_SAMPLES - 1, false),
            (100, 99, true),
            (MAX_CHUNK_SAMPLES + 1, MAX_CHUNK_SAMPLES, false),
        ] {
            let mut samples = if zeros {
                vec![0.0; length]
            } else {
                noise(length, 3)
            };
            samples[at] = bad;
            let mut recorder = Recorder::default();
            assert_eq!(
                model.recognise(&samples, 0, None, &Cancel::new(), &mut recorder),
                Err(RecogniseError::Failed(Failure::NonFiniteAudio)),
                "{bad} at {at} of {length}"
            );
            assert!(recorder.entries.is_empty());
            assert_eq!(
                model.features(&samples, &mut NoProbe).err(),
                Some(Failure::NonFiniteAudio),
                "features: {bad} at {at} of {length}"
            );
        }
    }
}

/// The model lent to an engine.
struct Lent(&'static Model);

impl Recognise for Lent {
    fn chunk_words(
        &self,
        chunk: &Chunk,
        graph: Option<&BiasGraph>,
        cancel: &Cancel,
    ) -> Result<Vec<HeardWord>, RecogniseError> {
        self.0.chunk_words(chunk, graph, cancel)
    }

    fn tokenizer(&self) -> &Arc<Tokenizer> {
        self.0.tokenizer()
    }
}

/// A dictation whose audio holds a NaN, or samples whose features overflow, fails with `NonFiniteAudio` (the silence
/// compaction keeps non-finite samples so that the model refuses them), and the engine goes on: the next dictation
/// is recognised.
#[test]
fn a_dictation_holding_a_nan_or_overflowing_samples_fails_and_the_next_one_is_recognised() {
    let test =
        "a_dictation_holding_a_nan_or_overflowing_samples_fails_and_the_next_one_is_recognised";
    let Some(model) = model(test) else {
        return;
    };
    let engine = Engine::start(
        move || Ok(Box::new(Lent(model)) as Box<dyn Recognise>),
        |_| {},
        || {},
    )
    .expect("the model thread starts");
    let dictate = |samples: &[f32]| {
        let (reply, answer) = mpsc::channel();
        let mut stream = engine.open(DictionarySnapshot::empty(), move |result| {
            let _ = reply.send(result);
        });
        stream.append(samples);
        stream.finish();
        let result = answer
            .recv_timeout(Duration::from_secs(600))
            .expect("the stream was answered");
        drop(stream);
        result
    };
    let mut audio = noise(3 * 16_000, 4);
    audio[24_000] = f32::NAN;
    assert_eq!(
        dictate(&audio),
        Err(TranscribeError::Failed(Failure::NonFiniteAudio))
    );
    assert!(dictate(&noise(3 * 16_000, 5)).is_ok());
    // Finite samples whose features overflow fail the same way (ruling E25), and the engine goes on.
    let mut loud = noise(3 * 16_000, 6);
    loud[16_000..32_000].copy_from_slice(&square(1e20));
    assert_eq!(
        dictate(&loud),
        Err(TranscribeError::Failed(Failure::NonFiniteAudio))
    );
    assert!(dictate(&noise(3 * 16_000, 7)).is_ok());
}

/// The largest dictionary the contract allows (1000 entries, each of 8 words and 100 characters, at the greatest
/// strength) biases a whole chunk's decode, which ends with at most ten tokens a frame.
#[test]
fn the_largest_dictionary_biases_a_whole_chunk() {
    let test = "the_largest_dictionary_biases_a_whole_chunk";
    let Some(model) = model(test) else {
        return;
    };
    let mut state = 7_u32;
    let mut letter = || {
        state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        char::from(b'a' + (state >> 24) as u8 % 26)
    };
    let entries: Vec<Entry> = (0..sorello_dictionary::CAPACITY)
        .map(|_| {
            // Eight words of 11 or 12 letters and the seven spaces between them: 100 characters.
            let words: Vec<String> = (0..sorello_dictionary::MAX_WORDS)
                .map(|w| (0..if w < 5 { 12 } else { 11 }).map(|_| letter()).collect())
                .collect();
            let text = words.join(" ");
            assert_eq!(text.chars().count(), sorello_dictionary::MAX_SCALARS);
            Entry::validate(&text, sorello_dictionary::MAX_STRENGTH, model.tokenizer())
                .unwrap_or_else(|error| panic!("{text}: {error:?}"))
        })
        .collect();
    let prepared = PreparedDictionary::new(&entries, model.tokenizer());
    let graph = prepared
        .graph()
        .expect("a dictionary with words has a graph");
    let encoded = EncoderOutput::new(support::synth(188, 3)).expect("finite frames");
    let tokens: Vec<Token> = model
        .decode(&encoded, Some(graph), &Cancel::new(), &mut NoProbe)
        .expect("the decode ends");
    assert!(tokens.len() <= 188 * 10);
    for frame in 0..188 {
        assert!(tokens.iter().filter(|token| token.frame == frame).count() <= 10);
    }
}

// Hostile models: well-formed tensors with values no trained model has.

/// The F16 bits of 1.0.
const ONE: u32 = 0x3c00;
/// The F16 bits of a quiet NaN.
const NAN16: u32 = 0x7e00;

/// The joint network's bias rows: 1024 tokens, the blank, then the five durations.
const BLANK_ROW: usize = 1024;
const DURATION_0: usize = 1025;

/// `fake`, loaded.
fn loaded(fake: &Fake) -> Model {
    fake.load()
        .unwrap_or_else(|error| panic!("the fake export was refused: {error}"))
}

/// A fake whose joint network always answers token `token` (or the blank) with duration index 0: its weights are
/// zero, so the logits are its bias.
fn always(token: usize) -> Fake {
    let mut fake = Fake::whole();
    fake.fill("joint.joint_net.2.bias", |row| {
        if row == token || row == DURATION_0 {
            ONE
        } else {
            0
        }
    });
    fake
}

/// A token that never advances the frame is emitted ten times on each frame and no more (part 3, 6): a decoder
/// that hits the cap at every frame still ends, with exactly ten tokens a frame.
#[test]
fn a_decoder_that_always_emits_stops_at_ten_tokens_a_frame() {
    let model = loaded(&always(7));
    let encoded = EncoderOutput::new(vec![0.0; 188 * EncoderOutput::WIDTH]).expect("finite");
    let tokens = model
        .decode(&encoded, None, &Cancel::new(), &mut NoProbe)
        .expect("the decode ends");
    let expected: Vec<Token> = (0..188)
        .flat_map(|frame| std::iter::repeat_n(Token { id: 7, frame }, 10))
        .collect();
    assert_eq!(tokens, expected);
    // Through the whole chunk: 13 encoder frames from a second of audio, ten words on each.
    let words = model
        .recognise(&noise(16_000, 6), 0, None, &Cancel::new(), &mut NoProbe)
        .expect("the chunk is recognised");
    assert_eq!(words.len(), 130);
}

/// A blank with duration 0 still advances one frame (part 3, 6), so a decoder that only ever answers the blank
/// ends with no tokens, and the chunk with no words.
#[test]
fn a_decoder_that_never_emits_gives_no_words() {
    let model = loaded(&always(BLANK_ROW));
    let encoded = EncoderOutput::new(vec![0.0; 188 * EncoderOutput::WIDTH]).expect("finite");
    assert_eq!(
        model.decode(&encoded, None, &Cancel::new(), &mut NoProbe),
        Ok(Vec::new())
    );
    assert_eq!(
        model.recognise(&noise(32_000, 7), 0, None, &Cancel::new(), &mut NoProbe),
        Ok(Vec::new())
    );
}

/// NaN weights give a defined result: in a layer norm, the encoder refuses the activation; in the front end's
/// window, the features are not finite and the audio is refused; in the joint network, every logit is NaN, which never wins, so the decoder
/// answers token 0 with duration 0 and stops at the cap.
#[test]
fn nan_weights_give_a_defined_result() {
    let audio = noise(16_000, 8);
    let mut fake = Fake::whole();
    fake.fill("encoder.layers.0.norm_feed_forward1.weight", |_| NAN16);
    assert_eq!(
        loaded(&fake).recognise(&audio, 0, None, &Cancel::new(), &mut NoProbe),
        Err(RecogniseError::Failed(Failure::NonFiniteActivation))
    );

    // A NaN window makes every feature NaN, which is refused as audio whose features are not finite (ruling E25).
    let mut fake = Fake::whole();
    fake.fill("preprocessor.featurizer.window", |_| f32::NAN.to_bits());
    assert_eq!(
        loaded(&fake).recognise(&audio, 0, None, &Cancel::new(), &mut NoProbe),
        Err(RecogniseError::Failed(Failure::NonFiniteAudio))
    );

    let mut fake = Fake::whole();
    fake.fill("joint.joint_net.2.weight", |_| NAN16);
    fake.fill("joint.joint_net.2.bias", |_| ONE);
    let model = loaded(&fake);
    let encoded = EncoderOutput::new(vec![0.0; 3 * EncoderOutput::WIDTH]).expect("finite");
    let expected: Vec<Token> = (0..3)
        .flat_map(|frame| std::iter::repeat_n(Token { id: 0, frame }, 10))
        .collect();
    assert_eq!(
        model.decode(&encoded, None, &Cancel::new(), &mut NoProbe),
        Ok(expected)
    );
}

/// Enormous 1-bit scales overflow the first projection that sees a nonzero activation; the encoder refuses the
/// infinity at the next quantisation instead of carrying it on.
#[test]
fn enormous_scales_are_refused_as_non_finite_activations() {
    let mut fake = Fake::whole();
    // A varied subsampling output, so that every layer norm has something to normalise, and gains of one.
    fake.fill("encoder.pre_encode.out.bias", |i| {
        [ONE, 0xbc00, 0x3800, 0x4000][i % 4]
    });
    let norms = [
        "norm_feed_forward1",
        "norm_self_att",
        "norm_conv",
        "norm_feed_forward2",
        "norm_out",
    ];
    for layer in 0..24 {
        for norm in norms {
            fake.fill(&format!("encoder.layers.{layer}.{norm}.weight"), |_| ONE);
        }
        for module in [
            "feed_forward1.linear1",
            "feed_forward1.linear2",
            "self_attn.linear_q",
            "self_attn.linear_k",
            "self_attn.linear_v",
            "self_attn.linear_pos",
            "self_attn.linear_out",
            "conv.pointwise_conv1",
            "conv.pointwise_conv2",
            "feed_forward2.linear1",
            "feed_forward2.linear2",
        ] {
            fake.fill(&format!("encoder.layers.{layer}.{module}.scale"), |_| {
                f32::MAX.to_bits()
            });
        }
    }
    assert_eq!(
        loaded(&fake).recognise(&noise(16_000, 9), 0, None, &Cancel::new(), &mut NoProbe),
        Err(RecogniseError::Failed(Failure::NonFiniteActivation))
    );
}

/// A blank embedding row of negative zeros is zero (part 3, 2.1), and the decoder computes exactly what it computes
/// from positive zeros: the start step's state and every value after it are the same bits, even where the biases
/// are negative zeros too.
#[test]
fn a_blank_row_of_negative_zeros_decodes_as_positive_zeros() {
    let run = |blank: u32| {
        let mut fake = always(7);
        fake.fill("decoder.prediction.embed.weight", |i| {
            if i >= 1024 * 640 { blank } else { ONE }
        });
        fake.fill("decoder.prediction.dec_rnn.lstm.weight_ih_l0", |_| ONE);
        fake.fill("decoder.prediction.dec_rnn.lstm.bias_ih_l0", |_| 0x8000);
        fake.fill("decoder.prediction.dec_rnn.lstm.bias_hh_l0", |_| 0x8000);
        let mut recorder = Recorder::default();
        let encoded = EncoderOutput::new(vec![0.0; 2 * EncoderOutput::WIDTH]).expect("finite");
        let tokens = loaded(&fake)
            .decode(&encoded, None, &Cancel::new(), &mut recorder)
            .expect("the decode ends");
        let state = recorder.stacked_f32(|point| matches!(point, Point::Prediction { .. }));
        (
            tokens,
            state
                .iter()
                .map(|value| value.to_bits())
                .collect::<Vec<_>>(),
        )
    };
    assert_eq!(run(0x8000), run(0));
}
