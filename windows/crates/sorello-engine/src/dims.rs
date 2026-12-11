//! The architecture's sizes. The engine is built for exactly this model (part 1, 1.4 refuses any other
//! configuration), so they are constants, named once here.

/// Samples per 10 ms feature frame (part 1, 4).
pub(crate) const HOP: usize = 160;
/// The analysis window, in samples (part 1, 4.2).
pub(crate) const WINDOW: usize = 400;
/// Frequency bins of the 512-point spectrum (part 1, 4.3).
pub(crate) const BINS: usize = 257;
/// Mel bands, the width of a feature frame (part 1, 4.4).
pub(crate) const MELS: usize = 128;
/// Channels of the subsampling convolutions (part 2, 3.1).
pub(crate) const SUB_CHANNELS: usize = 256;
/// Frequency positions left after the subsampling: 128 halved three times (part 2, 3.1).
pub(crate) const SUB_FREQ: usize = 16;
/// The model's width: one encoder frame (part 2, 1.2).
pub(crate) const D_MODEL: usize = 1024;
/// Conformer layers (part 2, 3.3).
pub(crate) const LAYERS: usize = 24;
/// The feed-forward modules' inner width (part 2, 2.1).
pub(crate) const FF: usize = 4096;
/// Attention heads, and each head's width (part 2, 5.6).
pub(crate) const HEADS: usize = 8;
/// Each attention head's width (part 2, 5.6).
pub(crate) const HEAD_DIM: usize = 128;
/// The convolution module's width before its gated linear unit (part 2, 3.3).
pub(crate) const CONV_INNER: usize = 2048;
/// Taps of the depthwise time convolution (part 2, 5.3).
pub(crate) const CONV_TAPS: usize = 9;
/// Rows of the token embedding: the 1024 pieces and the blank (part 3, 0).
pub(crate) const TOKEN_ROWS: usize = 1025;
/// The vocabulary's size; also the blank's id (part 1, 3.2).
pub(crate) const VOCABULARY: usize = 1024;
/// The prediction network's hidden size (part 3, 0).
pub(crate) const HIDDEN: usize = 640;
/// The joint network's hidden size (part 3, 0).
pub(crate) const JOINT: usize = 640;
/// An LSTM layer's gate rows: four gates of [`HIDDEN`] (part 3, 2.1).
pub(crate) const GATES: usize = 4 * HIDDEN;
/// The joint network's outputs: 1025 tokens, then 5 durations (part 3, 0).
pub(crate) const OUTPUTS: usize = 1030;
