//! Watching the intermediate values of a recognition, for the tests that compare each stage with the reference engine
//! and for the developer tool's timings.

/// Receives intermediate values as a recognition computes them. The engine calls [`Probe::record`] at each
/// [`Point`], in the order computed, with the value it already holds; recording costs one call and copies nothing.
/// [`NoProbe`] records nothing, and is what dictation uses.
pub trait Probe {
    /// `value` is what the engine computed at `point`. It is lent for the length of the call.
    fn record(&mut self, point: Point, value: Value<'_>);
}

/// A probe that ignores everything.
#[derive(Clone, Copy, Default, Debug)]
pub struct NoProbe;

impl Probe for NoProbe {
    fn record(&mut self, _point: Point, _value: Value<'_>) {}
}

/// A value at a [`Point`]: a flat, row-major array whose shape the point defines (in the specifications' symbols:
/// `F` feature frames, `T` encoder frames).
#[derive(Clone, Copy, Debug)]
pub enum Value<'a> {
    /// `f32` values.
    F32(&'a [f32]),
    /// `f64` values.
    F64(&'a [f64]),
    /// 8-bit integers.
    I8(&'a [i8]),
    /// 32-bit integers.
    I32(&'a [i32]),
    /// Unsigned 32-bit integers.
    U32(&'a [u32]),
}

/// Where in a recognition a value was computed. The names follow the specifications' golden-data lists (part 1,
/// section 9; part 2, section 11; part 3, section 13).
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Point {
    /// `[F][257]` f32: the power spectrum (part 1, 4.4).
    Power,
    /// `[F][128]` f32: mel energies before the log (part 1, 4.4).
    Mel,
    /// `[F][128]` f32: after the log, before normalisation (part 1, 4.5).
    LogMel,
    /// `[128]` f64: each band's mean (part 1, 4.6 step 1).
    NormMean,
    /// `[128]` f64: each band's `1 / (std + eps)` (part 1, 4.6 step 4).
    NormInvStd,
    /// `[F][128]` f32: the encoder's input (part 1, 6.2).
    Features,
    /// `[T2][32][256]` f32: after the first convolution, its ReLU and the first depthwise convolution (part 2, 3.1).
    SubConv2,
    /// `[T2][32][256]` f32: after the first pointwise convolution and its ReLU.
    SubConv3,
    /// `[T][16][256]` f32: after the second depthwise convolution.
    SubConv5,
    /// `[T][16][256]` f32: after the second pointwise convolution and its ReLU.
    SubConv6,
    /// `[T][1024]` f32: the subsampling's output `X0`.
    SubOut,
    /// `[2T - 1][1024]` f32: the relative position embedding for this `T` (part 2, 3.2).
    PositionEmbedding,
    /// A step of conformer layer `layer` (0 to 23).
    Layer {
        /// The layer, 0 to 23.
        layer: usize,
        /// The step within it.
        step: LayerStep,
    },
    /// `[T][1024]` f32: the encoder's output (part 2, 3.4), after the finiteness check.
    EncoderOut,
    /// `[T][640]` f32: the encoder-side joint projection (part 3, 3).
    Projection,
    /// `[640]` f32: the prediction network after step `step`; step 0 is the start step (part 3, 4).
    Prediction {
        /// The step, from 0 (the start step on the blank).
        step: usize,
        /// Which part of the state.
        part: PredictionPart,
    },
    /// Decision `index` of the greedy loop, from 0 (part 3, 5 and 6).
    Decision {
        /// The decision, from 0.
        index: usize,
        /// Which of its values.
        part: DecisionPart,
    },
}

/// A step of a conformer layer (part 2, 3.3). Each is `[T][1024]` f32 unless it says otherwise.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum LayerStep {
    /// The layer norm before the first feed-forward module.
    Ff1Ln,
    /// `[T][1024]` i8: the first component of that norm's quantised form.
    Ff1LnQ0,
    /// `[T][1024]` i8: the second component, at `I8x2` only.
    Ff1LnQ1,
    /// `[T]` f32: the quantised form's per-row scales.
    Ff1LnScale,
    /// `[T][4096]` f32: the first projection, before SiLU.
    Ff1H,
    /// `[T][4096]` f32: after SiLU.
    Ff1HSilu,
    /// The second projection.
    Ff1Y,
    /// `X` after the first feed-forward module's residual.
    AfterFf1,
    /// The layer norm before attention.
    AttLn,
    /// The queries.
    AttQ,
    /// The keys.
    AttK,
    /// The values.
    AttV,
    /// `[2T - 1][1024]` f32: the projected position embedding.
    AttP,
    /// The attention output, before `linear_out`.
    AttOut,
    /// `X` after attention's residual.
    AfterAtt,
    /// The layer norm before the convolution module.
    ConvLn,
    /// `[T][2048]` f32: the first pointwise projection.
    ConvPw1,
    /// After the gated linear unit.
    ConvGlu,
    /// After the depthwise time convolution and SiLU.
    ConvDwSilu,
    /// `X` after the convolution module's residual.
    AfterConv,
    /// The layer norm before the second feed-forward module.
    Ff2Ln,
    /// `[T][4096]` f32: its first projection, before SiLU.
    Ff2H,
    /// `[T][4096]` f32: after SiLU.
    Ff2HSilu,
    /// Its second projection.
    Ff2Y,
    /// `X` after the second feed-forward module's residual.
    AfterFf2,
    /// The layer's output, after its final layer norm.
    Out,
}

/// A part of the prediction network's state after a step (part 3, 4). Each is `[640]` f32.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum PredictionPart {
    /// Layer 0's hidden state.
    H0,
    /// Layer 0's cell.
    C0,
    /// Layer 1's hidden state.
    H1,
    /// Layer 1's cell.
    C1,
    /// The prediction-side joint projection.
    Pred,
}

/// A value of one decision of the greedy loop (part 3, 5 to 7).
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum DecisionPart {
    /// `[1030]` f32: every logit, the 1025 token rows then the 5 durations.
    Logits,
    /// `[4]` i32: the frame, the token (1024 is the blank), the duration's index and the duration.
    Choice,
    /// `[1]` f64: the chosen token's biased score, `f64(logit) + f64(bonus)` (part 3, 7.4). Recorded only with a
    /// bias graph.
    Score,
}
