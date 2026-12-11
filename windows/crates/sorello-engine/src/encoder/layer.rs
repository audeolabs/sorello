//! One conformer layer (part 2, 3.3): two half-step feed-forward modules around attention and the convolution
//! module, then a layer norm.

use sorello_kernels::binary::{BinaryMatrix, Precision};
use sorello_kernels::{Matrix, MatrixMut, conv, math};

use super::{attention, steps};
use crate::dims::{CONV_INNER, D_MODEL, FF};
use crate::error::Failure;
use crate::model::Compute;
use crate::probe::{LayerStep, Point, Probe, Value};
use crate::weights::{LayerWeights, NormWeights};

/// Runs layer `index` on `x` (`[frames][1024]`, frame-major), in place. `embedding` is the `[2 frames - 1][1024]`
/// position embedding. Records every `Point::Layer { layer: index, .. }` step, `Out` last.
pub(super) fn run(
    compute: Compute<'_>,
    weights: &LayerWeights,
    index: usize,
    x: &mut [f32],
    frames: usize,
    embedding: Matrix<'_>,
    probe: &mut dyn Probe,
) -> Result<(), Failure> {
    let mut layer = Layer {
        compute,
        index,
        frames,
        probe,
    };
    layer.feed_forward(
        x,
        &weights.norm_ff1,
        &weights.ff1_linear1,
        &weights.ff1_linear2,
        &FF1,
    )?;

    let z = steps::layer_norm(compute, layer.state(x)?, &weights.norm_att)?;
    layer.record(LayerStep::AttLn, &z);
    let y = attention::run(
        compute,
        weights,
        index,
        Matrix::new(&z, frames, D_MODEL)?,
        embedding,
        &mut *layer.probe,
    )?;
    steps::residual(compute, x, &y, 1.0, D_MODEL)?;
    layer.record(LayerStep::AfterAtt, x);

    layer.convolution(x, weights)?;

    layer.feed_forward(
        x,
        &weights.norm_ff2,
        &weights.ff2_linear1,
        &weights.ff2_linear2,
        &FF2,
    )?;

    let out = steps::layer_norm(compute, layer.state(x)?, &weights.norm_out)?;
    x.copy_from_slice(&out);
    layer.record(LayerStep::Out, x);
    Ok(())
}

/// The points one feed-forward module records.
struct FeedForwardSteps {
    /// Its layer norm.
    ln: LayerStep,
    /// The quantised form of that norm (`q0`, `q1`, scales), recorded for the first module only, as the golden
    /// data dumps it.
    quantised: Option<[LayerStep; 3]>,
    /// The first projection, before SiLU.
    h: LayerStep,
    /// After SiLU.
    h_silu: LayerStep,
    /// The second projection.
    y: LayerStep,
    /// `X` after the residual.
    after: LayerStep,
}

/// The first feed-forward module's points.
const FF1: FeedForwardSteps = FeedForwardSteps {
    ln: LayerStep::Ff1Ln,
    quantised: Some([
        LayerStep::Ff1LnQ0,
        LayerStep::Ff1LnQ1,
        LayerStep::Ff1LnScale,
    ]),
    h: LayerStep::Ff1H,
    h_silu: LayerStep::Ff1HSilu,
    y: LayerStep::Ff1Y,
    after: LayerStep::AfterFf1,
};

/// The second feed-forward module's points.
const FF2: FeedForwardSteps = FeedForwardSteps {
    ln: LayerStep::Ff2Ln,
    quantised: None,
    h: LayerStep::Ff2H,
    h_silu: LayerStep::Ff2HSilu,
    y: LayerStep::Ff2Y,
    after: LayerStep::AfterFf2,
};

/// What every module of one layer shares: how to compute, which layer it is, and where to record.
struct Layer<'p, 'c> {
    compute: Compute<'c>,
    index: usize,
    frames: usize,
    probe: &'p mut dyn Probe,
}

impl Layer<'_, '_> {
    /// `x` as the `[frames][1024]` matrix it is.
    fn state<'x>(&self, x: &'x [f32]) -> Result<Matrix<'x>, Failure> {
        Ok(Matrix::new(x, self.frames, D_MODEL)?)
    }

    /// Records `values` at this layer's `step`.
    fn record(&mut self, step: LayerStep, values: &[f32]) {
        self.probe.record(
            Point::Layer {
                layer: self.index,
                step,
            },
            Value::F32(values),
        );
    }

    /// A feed-forward module (part 2, 3.3): `X = fma(PROJ(linear2, SILU(PROJ(linear1, LN(X)))), 0.5, X)`.
    fn feed_forward(
        &mut self,
        x: &mut [f32],
        norm: &NormWeights,
        linear1: &BinaryMatrix,
        linear2: &BinaryMatrix,
        points: &FeedForwardSteps,
    ) -> Result<(), Failure> {
        let compute = self.compute;
        let ln = steps::layer_norm(compute, self.state(x)?, norm)?;
        self.record(points.ln, &ln);
        let quantised = steps::quantise(compute, Matrix::new(&ln, self.frames, D_MODEL)?)?;
        if let Some([q0, q1, scale]) = points.quantised {
            let layer = self.index;
            let point = |step| Point::Layer { layer, step };
            self.probe.record(point(q0), Value::I8(quantised.q0()));
            if quantised.precision() == Precision::I8x2 {
                self.probe.record(point(q1), Value::I8(quantised.q1()));
            }
            self.probe
                .record(point(scale), Value::F32(quantised.scales()));
        }
        let mut h = steps::project(compute, &quantised, linear1)?;
        self.record(points.h, &h);
        steps::silu(compute, &mut h, FF)?;
        self.record(points.h_silu, &h);
        let y = steps::quantise_project(compute, Matrix::new(&h, self.frames, FF)?, linear2)?;
        self.record(points.y, &y);
        steps::residual(compute, x, &y, 0.5, D_MODEL)?;
        self.record(points.after, x);
        Ok(())
    }

    /// The convolution module (part 2, 3.3): `PROJ(pw1, LN(X))`, the gated linear unit, the depthwise time
    /// convolution with SiLU, `PROJ(pw2, ...)`, added to `X`.
    fn convolution(&mut self, x: &mut [f32], weights: &LayerWeights) -> Result<(), Failure> {
        let compute = self.compute;
        let frames = self.frames;
        let ln = steps::layer_norm(compute, self.state(x)?, &weights.norm_conv)?;
        self.record(LayerStep::ConvLn, &ln);
        let pw1 =
            steps::quantise_project(compute, Matrix::new(&ln, frames, D_MODEL)?, &weights.pw1)?;
        self.record(LayerStep::ConvPw1, &pw1);

        let pw1 = Matrix::new(&pw1, frames, CONV_INNER)?;
        let mut glu = vec![0.0; frames * D_MODEL];
        compute
            .pool
            .split(MatrixMut::new(&mut glu, frames, D_MODEL)?, |range, part| {
                math::glu(compute.tier, steps::rows(pw1, range)?, part).map_err(Failure::from)
            })?;
        self.record(LayerStep::ConvGlu, &glu);

        let glu = Matrix::new(&glu, frames, D_MODEL)?;
        let mut dw = vec![0.0; frames * D_MODEL];
        compute
            .pool
            .split(MatrixMut::new(&mut dw, frames, D_MODEL)?, |range, part| {
                conv::depthwise_time9_silu(
                    compute.tier,
                    glu,
                    &weights.dw_taps,
                    &weights.dw_bias,
                    range,
                    part,
                )
                .map_err(Failure::from)
            })?;
        self.record(LayerStep::ConvDwSilu, &dw);

        let y = steps::quantise_project(compute, Matrix::new(&dw, frames, D_MODEL)?, &weights.pw2)?;
        steps::residual(compute, x, &y, 1.0, D_MODEL)?;
        self.record(LayerStep::AfterConv, x);
        Ok(())
    }
}
