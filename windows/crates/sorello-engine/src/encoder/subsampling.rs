//! The subsampling, `dw_striding` by 8 (part 2, 3.1): five convolutions and a linear map, channel-last.

use std::ops::Range;

use sorello_kernels::conv::{self, Grid};
use sorello_kernels::dense::dense;
use sorello_kernels::math::relu_in_place;
use sorello_kernels::{Matrix, MatrixMut, ShapeError, Split};

use super::output_frames;
use super::position::MAX_FRAMES;
use crate::dims::{D_MODEL, MELS, SUB_CHANNELS, SUB_FREQ};
use crate::error::Failure;
use crate::model::{Compute, Features};
use crate::probe::{Point, Probe, Value};
use crate::weights::SubsamplingWeights;

/// `X0`, `[T][1024]` frame-major, from the features (part 2, 3.1 steps 1 to 7). Records `SubConv2`, `SubConv3`,
/// `SubConv5`, `SubConv6` and `SubOut`.
///
/// Fails with `AudioTooLong`, before computing anything, if the features would give more than 188 frames (more than
/// 1504 feature frames; ruling E5): the position embedding has no rows for them.
pub(super) fn run(
    compute: Compute<'_>,
    weights: &SubsamplingWeights,
    features: &Features,
    probe: &mut dyn Probe,
) -> Result<Vec<f32>, Failure> {
    if output_frames(features.frames()) > MAX_FRAMES {
        return Err(Failure::AudioTooLong);
    }
    let tier = compute.tier;
    let input = Grid {
        time: features.frames(),
        freq: MELS,
        channels: 1,
    };
    let first = input.halved(SUB_CHANNELS);
    let second = first.halved(SUB_CHANNELS);
    // Steps 1 and 2. The first convolution's output is the largest value (up to 49 MB), so it lives only here.
    let a2 = {
        let a1 = grid_rows(compute, first, |rows, out| {
            conv::conv3x3_s2_relu(
                tier,
                features.as_slice(),
                input,
                &weights.conv0_taps,
                &weights.conv0_bias,
                rows,
                out,
            )
        })?;
        grid_rows(compute, second, |rows, out| {
            conv::depthwise3x3_s2(
                tier,
                &a1,
                first,
                &weights.conv2_taps,
                &weights.conv2_bias,
                rows,
                out,
            )
        })?
    };
    probe.record(Point::SubConv2, Value::F32(&a2));
    // Step 3.
    let a3 = pointwise_relu(compute, &a2, &weights.conv3, &weights.conv3_bias)?;
    probe.record(Point::SubConv3, Value::F32(&a3));
    // Step 4.
    let third = second.halved(SUB_CHANNELS);
    let a4 = grid_rows(compute, third, |rows, out| {
        conv::depthwise3x3_s2(
            tier,
            &a3,
            second,
            &weights.conv5_taps,
            &weights.conv5_bias,
            rows,
            out,
        )
    })?;
    probe.record(Point::SubConv5, Value::F32(&a4));
    // Step 5.
    let a5 = pointwise_relu(compute, &a4, &weights.conv6, &weights.conv6_bias)?;
    probe.record(Point::SubConv6, Value::F32(&a5));
    // Steps 6 and 7: each time row of `A5` is already the flattened vector `f * 256 + ch` the permuted weight
    // expects (part 2, 2.3 item 4).
    let flat = Matrix::new(&a5, third.time, SUB_FREQ * SUB_CHANNELS)?;
    let out = Matrix::new(&weights.out, SUB_FREQ * SUB_CHANNELS, D_MODEL)?;
    let x0 = product(compute, flat, out, &weights.out_bias, false)?;
    probe.record(Point::SubOut, Value::F32(&x0));
    Ok(x0)
}

/// A channel-last grid of shape `grid`, its time rows computed in parts on the pool's threads: `rows(range, out)`
/// writes the time rows `range` into `out`.
fn grid_rows(
    compute: Compute<'_>,
    grid: Grid,
    rows: impl Fn(Range<usize>, &mut [f32]) -> Result<(), ShapeError> + Sync,
) -> Result<Vec<f32>, Failure> {
    let width = grid.freq * grid.channels;
    let mut values = vec![0.0; grid.time * width];
    compute
        .pool
        .split(Rows::new(&mut values, width), |range, part| {
            rows(range, part.values)
        })?;
    Ok(values)
}

/// A pointwise convolution and its ReLU (part 2, 3.1 steps 3 and 5): `RELU(DG(...))` of every position of the
/// channel-last `input` (`[positions][256]`) with the `k`-major `[256][256]` `weights` and `bias`.
fn pointwise_relu(
    compute: Compute<'_>,
    input: &[f32],
    weights: &[f32],
    bias: &[f32],
) -> Result<Vec<f32>, Failure> {
    let positions = input.len() / SUB_CHANNELS;
    let a = Matrix::new(input, positions, SUB_CHANNELS)?;
    let b = Matrix::new(weights, SUB_CHANNELS, SUB_CHANNELS)?;
    product(compute, a, b, bias, true)
}

/// `C = DG(A, B, bias)` (part 2, 5.1) for `a` `[M][K]` and the `k`-major `b` `[K][N]`, its rows computed in parts on
/// the pool's threads, then `RELU` of every value if `relu`.
fn product(
    compute: Compute<'_>,
    a: Matrix<'_>,
    b: Matrix<'_>,
    bias: &[f32],
    relu: bool,
) -> Result<Vec<f32>, Failure> {
    let width = b.cols();
    let mut values = vec![0.0; a.rows() * width];
    compute
        .pool
        .split(Rows::new(&mut values, width), |range, part| {
            let rows = a.rows_range(range).ok_or(ShapeError {
                what: "a part of the product reaches past A's rows",
            })?;
            let count = part.units();
            dense(
                compute.tier,
                rows,
                b,
                Some(bias),
                MatrixMut::new(&mut *part.values, count, width)?,
            )?;
            if relu {
                relu_in_place(compute.tier, part.values);
            }
            Ok::<(), ShapeError>(())
        })?;
    Ok(values)
}

/// Whole rows of `width` values in one contiguous buffer, divided among threads by rows. The convolution kernels
/// write a range of time rows into one slice, which `MatrixMut` does not lend out whole.
struct Rows<'a> {
    values: &'a mut [f32],
    width: usize,
}

impl<'a> Rows<'a> {
    /// The rows of `values`, `width` values each.
    fn new(values: &'a mut [f32], width: usize) -> Rows<'a> {
        Rows { values, width }
    }
}

impl Split for Rows<'_> {
    fn units(&self) -> usize {
        self.values.len().checked_div(self.width).unwrap_or(0)
    }

    fn split_at(self, at: usize) -> (Self, Self) {
        let cut = at.saturating_mul(self.width).min(self.values.len());
        let (first, rest) = self.values.split_at_mut(cut);
        (Rows::new(first, self.width), Rows::new(rest, self.width))
    }
}
