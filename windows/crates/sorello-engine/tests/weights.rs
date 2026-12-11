//! `Model::load`'s refusals (part 1, 1.4, 2.3, 2.4 and 3.1; part 3, 2.1) with small fake exports, and the pinned
//! export loading at both precisions.
//!
//! A fake starts as a whole export of zeros with every tensor the engine reads, at the dtype and shape of part 1,
//! 2.3, and the configuration and vocabulary of the pinned model; each test breaks one thing. The loader reads in a
//! fixed order and stops at the first failure, so every test here fails before the decoder's tables are built.

mod support;

use std::collections::BTreeMap;
use std::num::NonZeroUsize;
use std::time::Instant;

use serde_json::{Value, json};
use sorello_engine::{Dtype, LoadError, ModelOptions, Precision, TensorProblem, Tier};
use support::fake::{Fake, good_config, good_vocabulary, optional, remove, required, set};

/// A [`LoadError::Tensor`].
fn tensor_error(name: &str, problem: TensorProblem) -> LoadError {
    LoadError::Tensor {
        name: name.to_owned(),
        problem,
    }
}

/// What a fake whose configuration and vocabulary pass, but which has no tensors, gives: the first tensor read is
/// missing. Seeing it proves the configuration and vocabulary were accepted.
fn passes_config(config: Value, vocabulary: Vec<String>) -> bool {
    let fake = Fake {
        config,
        vocabulary,
        tensors: BTreeMap::new(),
        zeros: Vec::new(),
    };
    fake.refusal() == tensor_error("preprocessor.featurizer.fb", TensorProblem::Missing)
}

/// The configuration and vocabulary check's result for `config` and the good vocabulary.
fn config_refusal(config: Value) -> LoadError {
    Fake {
        config,
        vocabulary: good_vocabulary(),
        tensors: BTreeMap::new(),
        zeros: Vec::new(),
    }
    .refusal()
}

#[test]
fn a_good_configuration_and_vocabulary_pass() {
    assert!(passes_config(good_config(), good_vocabulary()));
}

#[test]
fn a_missing_configuration_fails_the_strategy_first() {
    // A configuration that is not an object has no pointers, so it fails the same first check.
    for config in [Value::Null, json!([]), json!("greedy_batch"), json!(16000)] {
        assert_eq!(
            config_refusal(config.clone()),
            LoadError::Config {
                pointer: "/decoding/strategy"
            },
            "{config}"
        );
    }
}

#[test]
fn the_strategy_is_greedy_or_greedy_batch() {
    for strategy in ["greedy", "greedy_batch"] {
        let mut config = good_config();
        set(&mut config, "/decoding/strategy", json!(strategy));
        assert!(passes_config(config, good_vocabulary()), "{strategy}");
    }
    let refused = |strategy: Option<Value>| {
        let mut config = good_config();
        match strategy {
            Some(value) => set(&mut config, "/decoding/strategy", value),
            None => remove(&mut config, "/decoding/strategy"),
        }
        config_refusal(config)
    };
    for strategy in [None, Some(json!("beam")), Some(json!(1)), Some(Value::Null)] {
        assert_eq!(
            refused(strategy.clone()),
            LoadError::Config {
                pointer: "/decoding/strategy"
            },
            "{strategy:?}"
        );
    }
}

/// A value of another kind than `value`, which never equals it.
fn different(value: &Value) -> Value {
    match value {
        Value::Number(number) => json!(number.as_f64().unwrap_or(0.0) + 1.0),
        Value::String(_) => json!("something else"),
        Value::Bool(flag) => json!(!flag),
        Value::Null => json!(0),
        Value::Array(_) => json!([]),
        Value::Object(_) => json!({}),
    }
}

#[test]
fn every_required_key_missing_or_different_is_refused_by_its_pointer() {
    for (pointer, value) in required() {
        let mut missing = good_config();
        remove(&mut missing, pointer);
        assert_eq!(
            config_refusal(missing),
            LoadError::Config { pointer },
            "{pointer} missing"
        );
        let mut wrong = good_config();
        set(&mut wrong, pointer, different(&value));
        assert_eq!(
            config_refusal(wrong),
            LoadError::Config { pointer },
            "{pointer} different"
        );
    }
}

#[test]
fn the_first_failing_key_in_the_tables_order_is_reported() {
    let mut config = good_config();
    set(&mut config, "/decoding/model_type", json!("rnnt"));
    set(&mut config, "/encoder/n_layers", json!(17));
    assert_eq!(
        config_refusal(config),
        LoadError::Config {
            pointer: "/encoder/n_layers"
        }
    );
}

#[test]
fn every_optional_key_is_accepted_absent_or_equal_and_refused_different() {
    let mut all = good_config();
    for (pointer, value) in optional() {
        set(&mut all, pointer, value);
    }
    assert!(passes_config(all, good_vocabulary()));
    for (pointer, value) in optional() {
        let mut wrong = good_config();
        set(&mut wrong, pointer, different(&value));
        assert_eq!(
            config_refusal(wrong),
            LoadError::Config { pointer },
            "{pointer} different"
        );
    }
}

#[test]
fn a_single_number_compares_as_f64() {
    let mut config = good_config();
    set(&mut config, "/preprocessor/sample_rate", json!(16000.0));
    set(&mut config, "/encoder/n_layers", json!(24.0));
    set(&mut config, "/preprocessor/mag_power", json!(2));
    assert!(passes_config(config, good_vocabulary()));
}

#[test]
fn an_array_of_floats_is_not_an_array_of_integers() {
    let mut config = good_config();
    set(
        &mut config,
        "/decoding/durations",
        json!([0.0, 1.0, 2.0, 3.0, 4.0]),
    );
    assert_eq!(
        config_refusal(config),
        LoadError::Config {
            pointer: "/decoding/durations"
        }
    );
    let mut config = good_config();
    set(
        &mut config,
        "/encoder/att_context_size",
        json!([-1.0, -1.0]),
    );
    assert_eq!(
        config_refusal(config),
        LoadError::Config {
            pointer: "/encoder/att_context_size"
        }
    );
}

#[test]
fn a_null_value_must_be_present() {
    let mut config = good_config();
    remove(&mut config, "/encoder/conv_context_size");
    assert_eq!(
        config_refusal(config),
        LoadError::Config {
            pointer: "/encoder/conv_context_size"
        }
    );
}

#[test]
fn the_vocabulary_has_exactly_1024_pieces() {
    let mut short = good_vocabulary();
    short.pop();
    assert_eq!(
        Fake {
            config: good_config(),
            vocabulary: short,
            tensors: BTreeMap::new(),
            zeros: Vec::new(),
        }
        .refusal(),
        LoadError::Vocabulary
    );
    let mut long = good_vocabulary();
    long.push("▁extra".to_owned());
    assert_eq!(
        Fake {
            config: good_config(),
            vocabulary: long,
            tensors: BTreeMap::new(),
            zeros: Vec::new(),
        }
        .refusal(),
        LoadError::Vocabulary
    );
}

#[test]
fn the_vocabulary_starts_with_unk() {
    let mut vocabulary = good_vocabulary();
    vocabulary.swap(0, 1);
    assert_eq!(
        Fake {
            config: good_config(),
            vocabulary,
            tensors: BTreeMap::new(),
            zeros: Vec::new(),
        }
        .refusal(),
        LoadError::Vocabulary
    );
}

#[test]
fn the_configurations_vocabulary_must_be_the_same_list() {
    let mut same = good_config();
    set(&mut same, "/joint/vocabulary", json!(good_vocabulary()));
    assert!(passes_config(same, good_vocabulary()));

    let mut changed = good_vocabulary();
    changed[500] = "▁other".to_owned();
    let mut differs = good_config();
    set(&mut differs, "/joint/vocabulary", json!(changed));
    assert_eq!(config_refusal(differs), LoadError::Vocabulary);

    let mut shorter = good_vocabulary();
    shorter.pop();
    let mut short = good_config();
    set(&mut short, "/joint/vocabulary", json!(shorter));
    assert_eq!(config_refusal(short), LoadError::Vocabulary);

    // Each element must be the piece's own string: a number in its place differs.
    let mut listed = json!(good_vocabulary());
    listed[1] = json!(1);
    let mut not_strings = good_config();
    set(&mut not_strings, "/joint/vocabulary", listed);
    assert_eq!(config_refusal(not_strings), LoadError::Vocabulary);
}

#[test]
fn the_configurations_vocabulary_must_be_an_array() {
    for listed in [json!("▁piece"), json!({}), Value::Null, json!(1024)] {
        let mut config = good_config();
        set(&mut config, "/joint/vocabulary", listed.clone());
        assert_eq!(config_refusal(config), LoadError::Vocabulary, "{listed}");
    }
}

#[test]
fn a_missing_tensor_is_refused_by_name() {
    for name in [
        "preprocessor.featurizer.fb",
        "encoder.pre_encode.out.bias",
        "encoder.layers.23.norm_out.bias",
        "encoder.layers.5.self_attn.linear_pos.scale",
    ] {
        let mut fake = Fake::whole();
        fake.tensors.remove(name);
        assert_eq!(
            fake.refusal(),
            tensor_error(name, TensorProblem::Missing),
            "{name}"
        );
    }
}

#[test]
fn a_float_tensor_of_another_dtype_is_refused() {
    for dtype in [Dtype::U8, Dtype::I64] {
        let mut fake = Fake::whole();
        fake.put("preprocessor.featurizer.window", dtype, &[400]);
        assert_eq!(
            fake.refusal(),
            tensor_error("preprocessor.featurizer.window", TensorProblem::Dtype),
            "{dtype:?}"
        );
    }
}

#[test]
fn a_float_tensor_may_be_f16_or_f32() {
    // Floats of either dtype pass, so the first refusal is the first tensor of another kind: codes given as F16.
    let mut fake = Fake::whole();
    fake.put("preprocessor.featurizer.fb", Dtype::F16, &[1, 128, 257]);
    fake.put(
        "encoder.pre_encode.conv.0.weight",
        Dtype::F32,
        &[256, 1, 3, 3],
    );
    fake.put("encoder.layers.0.norm_out.weight", Dtype::F32, &[1024]);
    fake.put(
        "encoder.layers.0.feed_forward1.linear1.codes",
        Dtype::F16,
        &[4096, 128],
    );
    assert_eq!(
        fake.refusal(),
        tensor_error(
            "encoder.layers.0.feed_forward1.linear1.codes",
            TensorProblem::Dtype
        )
    );
}

#[test]
fn a_tensor_of_another_shape_is_refused() {
    let cases: [(&str, Dtype, &[usize]); 5] = [
        ("preprocessor.featurizer.fb", Dtype::F32, &[128, 257]),
        ("preprocessor.featurizer.window", Dtype::F32, &[401]),
        ("encoder.pre_encode.out.weight", Dtype::F16, &[4096, 1024]),
        ("encoder.layers.3.self_attn.pos_bias_u", Dtype::F16, &[1024]),
        (
            "encoder.layers.0.conv.pointwise_conv1.codes",
            Dtype::U8,
            &[2048, 256],
        ),
    ];
    for (name, dtype, shape) in cases {
        let mut fake = Fake::whole();
        fake.put(name, dtype, shape);
        assert_eq!(
            fake.refusal(),
            tensor_error(name, TensorProblem::Shape),
            "{name} {shape:?}"
        );
    }
}

#[test]
fn bytes_that_do_not_match_the_shape_are_refused() {
    let mut fake = Fake::whole();
    fake.entry("preprocessor.featurizer.window").bytes = Some(vec![0; 400 * 4 - 4]);
    assert_eq!(
        fake.refusal(),
        tensor_error("preprocessor.featurizer.window", TensorProblem::Shape)
    );
}

#[test]
fn a_scale_must_be_f32_never_f16() {
    let name = "encoder.layers.0.feed_forward1.linear1.scale";
    let mut fake = Fake::whole();
    fake.put(name, Dtype::F16, &[4096]);
    assert_eq!(fake.refusal(), tensor_error(name, TensorProblem::Dtype));
}

#[test]
fn a_scale_has_one_value_per_row() {
    let name = "encoder.layers.2.self_attn.linear_v.scale";
    let mut fake = Fake::whole();
    fake.put(name, Dtype::F32, &[1024, 1]);
    assert_eq!(fake.refusal(), tensor_error(name, TensorProblem::Shape));
}

#[test]
fn codes_must_be_bytes() {
    let name = "encoder.layers.0.self_attn.linear_q.codes";
    let mut fake = Fake::whole();
    fake.put(name, Dtype::F32, &[1024, 128]);
    assert_eq!(fake.refusal(), tensor_error(name, TensorProblem::Dtype));
}

#[test]
fn a_bias_beside_codes_is_refused_before_the_codes_are_read() {
    let module = "encoder.layers.0.feed_forward1.linear1";
    let mut fake = Fake::whole();
    fake.put(&format!("{module}.bias"), Dtype::F16, &[4096]);
    fake.tensors.remove(&format!("{module}.codes"));
    assert_eq!(
        fake.refusal(),
        tensor_error(&format!("{module}.bias"), TensorProblem::Unexpected)
    );
}

#[test]
fn a_blank_embedding_row_that_is_not_zero_is_refused() {
    let name = "decoder.prediction.embed.weight";
    let mut fake = Fake::whole();
    let mut bytes = vec![0; 1025 * 640 * 2];
    // Half-precision 1.0 in the blank row's last value.
    let last = (1025 * 640 - 1) * 2;
    bytes[last..last + 2].copy_from_slice(&0x3c00_u16.to_le_bytes());
    fake.entry(name).bytes = Some(bytes);
    assert_eq!(
        fake.refusal(),
        tensor_error(name, TensorProblem::BlankRowNotZero)
    );
}

#[test]
fn a_blank_embedding_row_of_nan_is_not_zero() {
    let name = "decoder.prediction.embed.weight";
    let mut fake = Fake::whole();
    let mut bytes = vec![0; 1025 * 640 * 2];
    // A half-precision quiet NaN in the blank row's first value: not equal to zero.
    let first = 1024 * 640 * 2;
    bytes[first..first + 2].copy_from_slice(&0x7e00_u16.to_le_bytes());
    fake.entry(name).bytes = Some(bytes);
    assert_eq!(
        fake.refusal(),
        tensor_error(name, TensorProblem::BlankRowNotZero)
    );
}

#[test]
fn a_blank_embedding_row_of_negative_zeros_is_zero() {
    // Part 3, 2.1 asks for zero values, and `-0` is zero: an export of zeros whose blank row is all `-0` loads.
    let mut fake = Fake::whole();
    let mut bytes = vec![0; 1025 * 640 * 2];
    for value in bytes[1024 * 640 * 2..].as_chunks_mut::<2>().0 {
        *value = 0x8000_u16.to_le_bytes();
    }
    fake.entry("decoder.prediction.embed.weight").bytes = Some(bytes);
    if let Err(error) = fake.load() {
        panic!("an export whose blank row is -0 was refused: {error}");
    }
}

#[test]
fn the_pinned_export_loads_at_both_precisions_with_the_options_given() {
    let cases = [
        (Tier::SCALAR, Precision::I8x1, 1),
        (Tier::best(), Precision::I8x2, 3),
    ];
    for (tier, precision, threads) in cases {
        let started = Instant::now();
        let Some(model) = support::model_with(
            "the_pinned_export_loads_at_both_precisions_with_the_options_given",
            tier,
            precision,
            threads,
        ) else {
            return;
        };
        let elapsed = started.elapsed();
        assert_eq!(
            model.options(),
            ModelOptions {
                tier,
                precision,
                threads: NonZeroUsize::new(threads).expect("not zero"),
            }
        );
        assert_eq!(model.vocabulary().len(), 1024);
        assert_eq!(model.vocabulary()[0], "<unk>");
        // Shown with `--nocapture`: how long the load took.
        println!(
            "loaded at {} {precision:?} with {threads} threads in {elapsed:?}",
            tier.name()
        );
    }
}
