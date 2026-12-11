//! The model configuration the engine is built for (part 1, 1.4) and the vocabulary's agreement with it (part 1,
//! 3.1).

use serde_json::{Value, json};

use crate::dims::VOCABULARY;
use crate::error::LoadError;

/// The strategy's pointer, checked before the table.
const STRATEGY: &str = "/decoding/strategy";

/// Checks `config` against part 1, 1.4 (`/decoding/strategy` first, then the table in order, then the optional
/// keys; a single number compared as `f64`, everything else exactly), then that `vocabulary` has 1024 pieces,
/// `<unk>` first, and equals `/joint/vocabulary` when that exists (which must then be an array; ruling E12).
pub(super) fn check(config: &serde_json::Value, vocabulary: &[String]) -> Result<(), LoadError> {
    if !matches!(
        config.pointer(STRATEGY).and_then(Value::as_str),
        Some("greedy" | "greedy_batch")
    ) {
        return Err(LoadError::Config { pointer: STRATEGY });
    }
    for (pointer, expected) in required() {
        if !config
            .pointer(pointer)
            .is_some_and(|found| same(found, &expected))
        {
            return Err(LoadError::Config { pointer });
        }
    }
    for (pointer, expected) in optional() {
        if config
            .pointer(pointer)
            .is_some_and(|found| !same(found, &expected))
        {
            return Err(LoadError::Config { pointer });
        }
    }
    let listed_agrees = match config.pointer("/joint/vocabulary") {
        None => true,
        Some(Value::Array(listed)) => {
            listed.len() == vocabulary.len()
                && listed
                    .iter()
                    .zip(vocabulary)
                    .all(|(listed, piece)| listed.as_str() == Some(piece.as_str()))
        }
        Some(_) => false,
    };
    if vocabulary.len() != VOCABULARY
        || vocabulary.first().map(String::as_str) != Some("<unk>")
        || !listed_agrees
    {
        return Err(LoadError::Vocabulary);
    }
    Ok(())
}

/// Part 1, 1.4's table: each pointer must exist and equal its value. In the table's order, which decides only
/// which failure is reported.
fn required() -> [(&'static str, Value); 38] {
    [
        ("/preprocessor/sample_rate", json!(16000)),
        ("/preprocessor/normalize", json!("per_feature")),
        ("/preprocessor/window_size", json!(0.025)),
        ("/preprocessor/window_stride", json!(0.01)),
        ("/preprocessor/window", json!("hann")),
        ("/preprocessor/features", json!(128)),
        ("/preprocessor/n_fft", json!(512)),
        ("/preprocessor/log", json!(true)),
        ("/preprocessor/frame_splicing", json!(1)),
        ("/preprocessor/pad_to", json!(0)),
        ("/encoder/feat_in", json!(128)),
        ("/encoder/n_layers", json!(24)),
        ("/encoder/d_model", json!(1024)),
        ("/encoder/use_bias", json!(false)),
        ("/encoder/subsampling", json!("dw_striding")),
        ("/encoder/subsampling_factor", json!(8)),
        ("/encoder/subsampling_conv_channels", json!(256)),
        ("/encoder/causal_downsampling", json!(false)),
        ("/encoder/ff_expansion_factor", json!(4)),
        ("/encoder/self_attention_model", json!("rel_pos")),
        ("/encoder/n_heads", json!(8)),
        ("/encoder/att_context_size", json!([-1, -1])),
        ("/encoder/xscaling", json!(false)),
        ("/encoder/untie_biases", json!(true)),
        ("/encoder/conv_kernel_size", json!(9)),
        ("/encoder/conv_norm_type", json!("batch_norm")),
        ("/encoder/conv_context_size", Value::Null),
        ("/decoder/blank_as_pad", json!(true)),
        ("/decoder/vocab_size", json!(1024)),
        ("/decoder/prednet/pred_hidden", json!(640)),
        ("/decoder/prednet/pred_rnn_layers", json!(2)),
        ("/joint/jointnet/joint_hidden", json!(640)),
        ("/joint/jointnet/activation", json!("relu")),
        ("/joint/num_extra_outputs", json!(5)),
        ("/joint/num_classes", json!(1024)),
        ("/decoding/durations", json!([0, 1, 2, 3, 4])),
        ("/decoding/model_type", json!("tdt")),
        ("/decoding/greedy/max_symbols", json!(10)),
    ]
}

/// Part 1, 1.4's optional keys: checked only when present.
fn optional() -> [(&'static str, Value); 10] {
    [
        ("/preprocessor/exact_pad", json!(false)),
        ("/preprocessor/mel_norm", json!("slaney")),
        ("/preprocessor/mag_power", json!(2.0)),
        ("/preprocessor/log_zero_guard_type", json!("add")),
        // 2^-24, as an exact quotient so no decimal literal can round it.
        (
            "/preprocessor/log_zero_guard_value",
            json!(1.0 / 16_777_216.0),
        ),
        ("/preprocessor/preemph", json!(0.97)),
        ("/preprocessor/lowfreq", json!(0)),
        ("/preprocessor/highfreq", Value::Null),
        ("/preprocessor/nb_augmentation_prob", json!(0.0)),
        ("/encoder/reduction", Value::Null),
    ]
}

/// A single number on both sides compares as `f64`, so `16000.0` equals `16000`; anything else, arrays of numbers
/// included, compares exactly, so `[0.0, 1.0]` does not equal `[0, 1]`.
fn same(found: &Value, expected: &Value) -> bool {
    match (found, expected) {
        (Value::Number(found), Value::Number(expected)) => found.as_f64() == expected.as_f64(),
        _ => found == expected,
    }
}
