//! Every tensor name the engine reads, and nothing else (ruling M3): another export layout is a change here and in
//! `read.rs`, never in the stages. The table is part 1, section 2.3.

/// The analysis window, `[400]` F32.
pub(crate) const WINDOW: &str = "preprocessor.featurizer.window";

/// The mel filterbank, `[1][128][257]` F32, band then bin.
pub(crate) const FILTERBANK: &str = "preprocessor.featurizer.fb";

/// A tensor of the subsampling: `part` is, for example, `conv.0.weight` or `out.bias`.
pub(crate) fn pre_encode(part: &str) -> String {
    format!("encoder.pre_encode.{part}")
}

/// A tensor of conformer layer `layer` (0 to 23, decimal, no padding): `part` is, for example,
/// `norm_feed_forward1.weight` or `self_attn.linear_q` (a 1-bit module, without `.codes` or `.scale`).
pub(crate) fn layer(layer: usize, part: &str) -> String {
    format!("encoder.layers.{layer}.{part}")
}

/// The token embedding, `[1025][640]`; row 1024 is the blank.
pub(crate) const EMBED: &str = "decoder.prediction.embed.weight";

/// A tensor of LSTM layer `layer` (0 or 1): `part` is `weight_ih`, `weight_hh`, `bias_ih` or `bias_hh`.
pub(crate) fn lstm(part: &str, layer: usize) -> String {
    format!("decoder.prediction.dec_rnn.lstm.{part}_l{layer}")
}

/// A tensor of the joint network: `part` is `enc.weight`, `enc.bias`, `pred.weight`, `pred.bias`,
/// `joint_net.2.weight` or `joint_net.2.bias`.
pub(crate) fn joint(part: &str) -> String {
    format!("joint.{part}")
}
