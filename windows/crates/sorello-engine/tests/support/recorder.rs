//! A probe that keeps everything it is shown, and the golden data's name for each point.

use sorello_engine::{Cancel, DecisionPart, LayerStep, Point, PredictionPart, Probe, Value};

/// Records like a [`Recorder`], and sets `cancel` once it has seen `at`, so the recognition stops at the next
/// check: after the subsampling (`Point::SubOut`), after a layer (`Layer { step: Out, .. }`), or before the next
/// decoder decision. Tests use it to compare a stage before the stages after it exist, and to test cancellation.
pub struct StopAt {
    /// What was recorded, up to and including `at` (and whatever comes before the next check).
    pub recorder: Recorder,
    /// The point to stop after.
    pub at: Point,
    /// The flag given to the recognition.
    pub cancel: Cancel,
}

impl StopAt {
    /// A probe that stops the recognition given `self.cancel` after `at`.
    pub fn new(at: Point) -> StopAt {
        StopAt {
            recorder: Recorder::default(),
            at,
            cancel: Cancel::new(),
        }
    }
}

impl Probe for StopAt {
    fn record(&mut self, point: Point, value: Value<'_>) {
        self.recorder.record(point, value);
        if point == self.at {
            self.cancel.cancel();
        }
    }
}

/// An owned copy of a recorded [`Value`].
#[derive(Clone, Debug)]
pub enum Recorded {
    /// `f32` values.
    F32(Vec<f32>),
    /// `f64` values.
    F64(Vec<f64>),
    /// 8-bit integers.
    I8(Vec<i8>),
    /// 32-bit integers.
    I32(Vec<i32>),
    /// Unsigned 32-bit integers.
    U32(Vec<u32>),
}

/// Keeps every value a recognition shows it, in order.
#[derive(Default)]
pub struct Recorder {
    /// Each point and its value, in the order recorded.
    pub entries: Vec<(Point, Recorded)>,
}

impl Probe for Recorder {
    fn record(&mut self, point: Point, value: Value<'_>) {
        let owned = match value {
            Value::F32(values) => Recorded::F32(values.to_vec()),
            Value::F64(values) => Recorded::F64(values.to_vec()),
            Value::I8(values) => Recorded::I8(values.to_vec()),
            Value::I32(values) => Recorded::I32(values.to_vec()),
            Value::U32(values) => Recorded::U32(values.to_vec()),
        };
        self.entries.push((point, owned));
    }
}

impl Recorder {
    /// The value recorded at `point`; panics if there is none.
    pub fn get(&self, point: Point) -> &Recorded {
        self.entries
            .iter()
            .find(|(p, _)| *p == point)
            .map(|(_, value)| value)
            .unwrap_or_else(|| panic!("nothing was recorded at {point:?}"))
    }

    /// The `f32` values recorded at `point`.
    pub fn f32(&self, point: Point) -> &[f32] {
        match self.get(point) {
            Recorded::F32(values) => values,
            other => panic!("{point:?} holds {other:?}, not f32"),
        }
    }

    /// The `f32` values of every point `select` accepts, concatenated in the order recorded: the decoder's series
    /// (each step's `H0`, each decision's `Logits`) as one `[steps][width]` array, like the golden data's.
    pub fn stacked_f32(&self, select: impl Fn(Point) -> bool) -> Vec<f32> {
        let mut stacked = Vec::new();
        for (point, value) in &self.entries {
            if select(*point)
                && let Recorded::F32(values) = value
            {
                stacked.extend_from_slice(values);
            }
        }
        stacked
    }

    /// As [`Recorder::stacked_f32`], for `i32` values (the decisions' `Choice`).
    pub fn stacked_i32(&self, select: impl Fn(Point) -> bool) -> Vec<i32> {
        let mut stacked = Vec::new();
        for (point, value) in &self.entries {
            if select(*point)
                && let Recorded::I32(values) = value
            {
                stacked.extend_from_slice(values);
            }
        }
        stacked
    }

    /// As [`Recorder::stacked_f32`], for `f64` values (the biased decisions' `Score`).
    pub fn stacked_f64(&self, select: impl Fn(Point) -> bool) -> Vec<f64> {
        let mut stacked = Vec::new();
        for (point, value) in &self.entries {
            if select(*point)
                && let Recorded::F64(values) = value
            {
                stacked.extend_from_slice(values);
            }
        }
        stacked
    }
}

/// The golden data's name for a single-valued point of a whole clip (its `index.json`), or `None` for the decoder's
/// series (use [`series_name`]) and for steps of layers the reference engine did not dump (only layer 0's steps and
/// every layer's output are dumped).
pub fn golden_name(point: Point) -> Option<String> {
    let name = match point {
        Point::Power => "power".to_owned(),
        Point::Mel => "mel".to_owned(),
        Point::LogMel => "log_mel".to_owned(),
        Point::NormMean => "norm_mean".to_owned(),
        Point::NormInvStd => "norm_inv_std".to_owned(),
        Point::Features => "features".to_owned(),
        Point::SubConv2 => "sub.conv2".to_owned(),
        Point::SubConv3 => "sub.conv3".to_owned(),
        Point::SubConv5 => "sub.conv5".to_owned(),
        Point::SubConv6 => "sub.conv6".to_owned(),
        Point::SubOut => "sub.out".to_owned(),
        Point::PositionEmbedding => "pos_emb".to_owned(),
        Point::Layer {
            layer,
            step: LayerStep::Out,
        } => format!("layer.{layer}"),
        Point::Layer { layer: 0, step } => format!("l0.{}", layer_step(step)),
        Point::Layer { .. } => return None,
        Point::EncoderOut => "encoder_out".to_owned(),
        Point::Projection => "dec.proj".to_owned(),
        Point::Prediction { .. } | Point::Decision { .. } => return None,
    };
    Some(name)
}

/// The golden name of a layer-0 step, after `l0.`.
fn layer_step(step: LayerStep) -> &'static str {
    match step {
        LayerStep::Ff1Ln => "ff1.ln",
        LayerStep::Ff1LnQ0 => "ff1.ln.q0",
        LayerStep::Ff1LnQ1 => "ff1.ln.q1",
        LayerStep::Ff1LnScale => "ff1.ln.scale",
        LayerStep::Ff1H => "ff1.h",
        LayerStep::Ff1HSilu => "ff1.h_silu",
        LayerStep::Ff1Y => "ff1.y",
        LayerStep::AfterFf1 => "after_ff1",
        LayerStep::AttLn => "att.ln",
        LayerStep::AttQ => "att.q",
        LayerStep::AttK => "att.k",
        LayerStep::AttV => "att.v",
        LayerStep::AttP => "att.p",
        LayerStep::AttOut => "att.out",
        LayerStep::AfterAtt => "after_att",
        LayerStep::ConvLn => "conv.ln",
        LayerStep::ConvPw1 => "conv.pw1",
        LayerStep::ConvGlu => "conv.glu",
        LayerStep::ConvDwSilu => "conv.dw_silu",
        LayerStep::AfterConv => "after_conv",
        LayerStep::Ff2Ln => "ff2.ln",
        LayerStep::Ff2H => "ff2.h",
        LayerStep::Ff2HSilu => "ff2.h_silu",
        LayerStep::Ff2Y => "ff2.y",
        LayerStep::AfterFf2 => "after_ff2",
        LayerStep::Out => "out",
    }
}

/// The golden name of a decoder series, under `prefix` (`"dec."` in a clip or chunk, `""` in `decoder_synth`):
/// each prediction part is `[S][640]` over the steps (the start step first), and each decision part is
/// `[D][...]` over the decisions (`trace` is the choices, `trace.logits` the logits, `trace.score` the biased
/// score).
pub fn series_name(prefix: &str, point: Point) -> Option<String> {
    let name = match point {
        Point::Prediction { part, .. } => match part {
            PredictionPart::H0 => "h0",
            PredictionPart::C0 => "c0",
            PredictionPart::H1 => "h1",
            PredictionPart::C1 => "c1",
            PredictionPart::Pred => "pred",
        },
        Point::Decision { part, .. } => match part {
            DecisionPart::Logits => "trace.logits",
            DecisionPart::Choice => "trace",
            DecisionPart::Score => "trace.score",
        },
        _ => return None,
    };
    Some(format!("{prefix}{name}"))
}
