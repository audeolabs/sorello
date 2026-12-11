//! A whole export in memory, all zeros unless a test says otherwise, with the configuration and vocabulary of the
//! pinned model: what the loader's refusals and the hostile-model tests start from.

use std::collections::BTreeMap;
use std::num::NonZeroUsize;

use serde_json::{Value, json};
use sorello_engine::{
    Dtype, ExportSource, LoadError, Model, ModelOptions, Precision, TensorView, Tier,
};

/// The configuration's pointers and values that part 1, 1.4 requires, in its table's order.
pub fn required() -> Vec<(&'static str, Value)> {
    vec![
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

/// The keys part 1, 1.4 checks only when present, with the value each must then have.
pub fn optional() -> Vec<(&'static str, Value)> {
    vec![
        ("/preprocessor/exact_pad", json!(false)),
        ("/preprocessor/mel_norm", json!("slaney")),
        ("/preprocessor/mag_power", json!(2.0)),
        ("/preprocessor/log_zero_guard_type", json!("add")),
        (
            "/preprocessor/log_zero_guard_value",
            json!(5.960_464_477_539_063e-8),
        ),
        ("/preprocessor/preemph", json!(0.97)),
        ("/preprocessor/lowfreq", json!(0)),
        ("/preprocessor/highfreq", Value::Null),
        ("/preprocessor/nb_augmentation_prob", json!(0.0)),
        ("/encoder/reduction", Value::Null),
    ]
}

/// A configuration that passes: the strategy and every required key, and no optional one.
pub fn good_config() -> Value {
    let mut config = json!({});
    set(&mut config, "/decoding/strategy", json!("greedy_batch"));
    for (pointer, value) in required() {
        set(&mut config, pointer, value);
    }
    config
}

/// Sets `pointer` in `config` to `value`, making the objects on the way.
pub fn set(config: &mut Value, pointer: &str, value: Value) {
    let mut at = config;
    let keys: Vec<&str> = pointer[1..].split('/').collect();
    for key in &keys[..keys.len() - 1] {
        at = at
            .as_object_mut()
            .expect("an object on the way")
            .entry(*key)
            .or_insert_with(|| json!({}));
    }
    at.as_object_mut()
        .expect("an object on the way")
        .insert(keys[keys.len() - 1].to_owned(), value);
}

/// Removes `pointer` from `config`.
pub fn remove(config: &mut Value, pointer: &str) {
    let (parent, key) = pointer.rsplit_once('/').expect("a pointer");
    config
        .pointer_mut(parent)
        .and_then(Value::as_object_mut)
        .expect("the parent exists")
        .remove(key);
}

/// 1024 distinct pieces, `<unk>` first.
pub fn good_vocabulary() -> Vec<String> {
    std::iter::once("<unk>".to_owned())
        .chain((1..1024).map(|id| format!("▁piece{id}")))
        .collect()
}

/// One fake tensor.
pub struct Entry {
    pub dtype: Dtype,
    pub shape: Vec<usize>,
    /// `None`: all zeros, as many bytes as the shape and dtype need.
    pub bytes: Option<Vec<u8>>,
}

/// An export in memory.
pub struct Fake {
    pub config: Value,
    pub vocabulary: Vec<String>,
    pub tensors: BTreeMap<String, Entry>,
    pub zeros: Vec<u8>,
}

/// The bytes one element of `dtype` takes.
pub fn size(dtype: Dtype) -> usize {
    match dtype {
        Dtype::U8 => 1,
        Dtype::F16 => 2,
        Dtype::F32 => 4,
        Dtype::I64 => 8,
    }
}

impl Fake {
    /// Every tensor of part 1, 2.3 the engine reads, all zeros, with the configuration and vocabulary that pass.
    pub fn whole() -> Fake {
        let mut fake = Fake {
            config: good_config(),
            vocabulary: good_vocabulary(),
            tensors: BTreeMap::new(),
            zeros: Vec::new(),
        };
        fake.put("preprocessor.featurizer.fb", Dtype::F32, &[1, 128, 257]);
        fake.put("preprocessor.featurizer.window", Dtype::F32, &[400]);
        for conv in ["0", "2", "5"] {
            let name = format!("encoder.pre_encode.conv.{conv}");
            fake.put(&format!("{name}.weight"), Dtype::F16, &[256, 1, 3, 3]);
            fake.put(&format!("{name}.bias"), Dtype::F16, &[256]);
        }
        for conv in ["3", "6"] {
            let name = format!("encoder.pre_encode.conv.{conv}");
            fake.put(&format!("{name}.weight"), Dtype::F16, &[256, 256, 1, 1]);
            fake.put(&format!("{name}.bias"), Dtype::F16, &[256]);
        }
        fake.put("encoder.pre_encode.out.weight", Dtype::F16, &[1024, 4096]);
        fake.put("encoder.pre_encode.out.bias", Dtype::F16, &[1024]);
        for layer in 0..24 {
            let name = |part: &str| format!("encoder.layers.{layer}.{part}");
            for norm in [
                "norm_feed_forward1",
                "norm_self_att",
                "norm_conv",
                "norm_feed_forward2",
                "norm_out",
            ] {
                fake.put(&name(&format!("{norm}.weight")), Dtype::F16, &[1024]);
                fake.put(&name(&format!("{norm}.bias")), Dtype::F16, &[1024]);
            }
            let projections = [
                ("feed_forward1.linear1", 4096, 1024),
                ("feed_forward1.linear2", 1024, 4096),
                ("self_attn.linear_q", 1024, 1024),
                ("self_attn.linear_k", 1024, 1024),
                ("self_attn.linear_v", 1024, 1024),
                ("self_attn.linear_pos", 1024, 1024),
                ("self_attn.linear_out", 1024, 1024),
                ("conv.pointwise_conv1", 2048, 1024),
                ("conv.pointwise_conv2", 1024, 1024),
                ("feed_forward2.linear1", 4096, 1024),
                ("feed_forward2.linear2", 1024, 4096),
            ];
            for (module, rows, cols) in projections {
                fake.put(
                    &name(&format!("{module}.codes")),
                    Dtype::U8,
                    &[rows, cols / 8],
                );
                fake.put(&name(&format!("{module}.scale")), Dtype::F32, &[rows]);
            }
            fake.put(&name("self_attn.pos_bias_u"), Dtype::F16, &[8, 128]);
            fake.put(&name("self_attn.pos_bias_v"), Dtype::F16, &[8, 128]);
            fake.put(
                &name("conv.depthwise_conv.weight"),
                Dtype::F16,
                &[1024, 1, 9],
            );
            for part in ["weight", "bias", "running_mean", "running_var"] {
                fake.put(
                    &name(&format!("conv.batch_norm.{part}")),
                    Dtype::F16,
                    &[1024],
                );
            }
            fake.put(
                &name("conv.batch_norm.num_batches_tracked"),
                Dtype::I64,
                &[],
            );
        }
        fake.put("decoder.prediction.embed.weight", Dtype::F16, &[1025, 640]);
        for layer in 0..2 {
            for part in ["weight_ih", "weight_hh"] {
                let name = format!("decoder.prediction.dec_rnn.lstm.{part}_l{layer}");
                fake.put(&name, Dtype::F16, &[2560, 640]);
            }
            for part in ["bias_ih", "bias_hh"] {
                let name = format!("decoder.prediction.dec_rnn.lstm.{part}_l{layer}");
                fake.put(&name, Dtype::F16, &[2560]);
            }
        }
        fake.put("joint.enc.weight", Dtype::F16, &[640, 1024]);
        fake.put("joint.enc.bias", Dtype::F16, &[640]);
        fake.put("joint.pred.weight", Dtype::F16, &[640, 640]);
        fake.put("joint.pred.bias", Dtype::F16, &[640]);
        fake.put("joint.joint_net.2.weight", Dtype::F16, &[1030, 640]);
        fake.put("joint.joint_net.2.bias", Dtype::F16, &[1030]);
        fake
    }

    /// Adds (or replaces) the tensor `name`, all zeros.
    pub fn put(&mut self, name: &str, dtype: Dtype, shape: &[usize]) {
        let length = shape.iter().product::<usize>() * size(dtype);
        if self.zeros.len() < length {
            self.zeros.resize(length, 0);
        }
        self.tensors.insert(
            name.to_owned(),
            Entry {
                dtype,
                shape: shape.to_vec(),
                bytes: None,
            },
        );
    }

    /// Sets every element `i` of the tensor `name` (which must exist) to `value(i)`, as the tensor's dtype stores
    /// it: half-precision bits for F16, `f32` bits for F32.
    pub fn fill(&mut self, name: &str, value: impl Fn(usize) -> u32) {
        let entry = self.entry(name);
        let count: usize = entry.shape.iter().product();
        let bytes = match entry.dtype {
            Dtype::F16 => (0..count)
                .flat_map(|i| (value(i) as u16).to_le_bytes())
                .collect(),
            Dtype::F32 => (0..count).flat_map(|i| value(i).to_le_bytes()).collect(),
            other => panic!("{name} is {other:?}, not a float tensor"),
        };
        entry.bytes = Some(bytes);
    }

    /// The tensor `name`, which must exist.
    pub fn entry(&mut self, name: &str) -> &mut Entry {
        self.tensors
            .get_mut(name)
            .unwrap_or_else(|| panic!("the fake has no {name}"))
    }

    /// What loading it gives.
    pub fn load(&self) -> Result<Model, LoadError> {
        Model::load(
            self,
            ModelOptions {
                tier: Tier::SCALAR,
                precision: Precision::I8x1,
                threads: NonZeroUsize::MIN,
            },
        )
    }

    /// The error loading it gives.
    pub fn refusal(&self) -> LoadError {
        match self.load() {
            Ok(_) => panic!("the fake export loaded"),
            Err(error) => error,
        }
    }
}

impl ExportSource for Fake {
    fn config(&self) -> &Value {
        &self.config
    }

    fn vocabulary(&self) -> &[String] {
        &self.vocabulary
    }

    fn tensor(&self, name: &str) -> Option<TensorView<'_>> {
        let entry = self.tensors.get(name)?;
        let bytes = match &entry.bytes {
            Some(bytes) => bytes,
            None => &self.zeros[..entry.shape.iter().product::<usize>() * size(entry.dtype)],
        };
        Some(TensorView {
            dtype: entry.dtype,
            shape: &entry.shape,
            bytes,
        })
    }
}
