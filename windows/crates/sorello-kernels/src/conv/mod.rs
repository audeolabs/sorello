//! The encoder's convolutions: the three 3x3 stride-2 convolutions of the subsampling (part 2, 5.2) and the
//! conformer's depthwise time convolution (part 2, 5.3). Taps outside the input are skipped, never multiplied by
//! zero, and each output is one fused chain from its bias in the specification's tap order.
//!
//! Every kernel here writes a range of output time rows, so the engine's threads can each take some.

mod scalar;

#[cfg(target_arch = "aarch64")]
mod neon;

use std::ops::Range;

use crate::tier::Kind;
use crate::{Matrix, MatrixMut, ShapeError, Tier};

/// The shape of a channel-last grid, `[time][freq][channels]`, row-major.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Grid {
    /// Rows along time.
    pub time: usize,
    /// Positions along frequency.
    pub freq: usize,
    /// Values per position.
    pub channels: usize,
}

impl Grid {
    /// `time * freq * channels`, or `None` if it overflows.
    pub fn len(&self) -> Option<usize> {
        self.time.checked_mul(self.freq)?.checked_mul(self.channels)
    }

    /// Whether the grid holds no values.
    pub fn is_empty(&self) -> bool {
        self.time == 0 || self.freq == 0 || self.channels == 0
    }

    /// The grid a stride-2 convolution with padding 1 makes from this one, with `channels` channels: `L(n)`, which
    /// is `ceil(n / 2)`, along time and along frequency (part 2, 1.2).
    pub fn halved(&self, channels: usize) -> Grid {
        Grid {
            time: self.time.div_ceil(2),
            freq: self.freq.div_ceil(2),
            channels,
        }
    }
}

/// Checks that `input` fills `grid`, that `taps` is `[9][C]` and `bias` has `C` values, and that `out` holds the
/// output rows `rows` of the halved grid.
fn check_3x3(
    input: &[f32],
    grid: Grid,
    channels: usize,
    taps: &[f32],
    bias: &[f32],
    rows: &Range<usize>,
    out: &[f32],
) -> Result<(), ShapeError> {
    let output = grid.halved(channels);
    let row = output.freq.checked_mul(channels);
    let fits = grid.len() == Some(input.len())
        && Some(taps.len()) == channels.checked_mul(9)
        && bias.len() == channels
        && rows.start <= rows.end
        && rows.end <= output.time
        && row.and_then(|row| row.checked_mul(rows.len())) == Some(out.len());
    if fits {
        Ok(())
    } else {
        Err(ShapeError {
            what: "3x3 convolution: input, taps, bias, rows and output do not fit",
        })
    }
}

/// The first subsampling convolution, 1 channel to `C`, 3x3, stride 2, padding 1, then `RELU` (part 2, 3.1 step 1
/// and 5.2): for output `(t, f, ch)`, `acc = bias[ch]`, then for `kt = 0..3` (outer) and `kf = 0..3` (inner),
/// skipping input positions outside the grid, `acc = fma(taps[3 kt + kf][ch], input[2t + kt - 1][2f + kf - 1],
/// acc)`; then `RELU(acc)`.
///
/// `input` is `[T][F]` (one channel), `taps` is `[9][C]` tap-major, `out` holds output rows `rows` of
/// `[ceil(T/2)][ceil(F/2)][C]`.
pub fn conv3x3_s2_relu(
    tier: Tier,
    input: &[f32],
    grid: Grid,
    taps: &[f32],
    bias: &[f32],
    rows: Range<usize>,
    out: &mut [f32],
) -> Result<(), ShapeError> {
    if grid.channels != 1 {
        return Err(ShapeError {
            what: "conv3x3_s2_relu: the input has one channel",
        });
    }
    check_3x3(input, grid, bias.len(), taps, bias, &rows, out)?;
    // An output row of no values (no channels, or no frequencies) leaves nothing to compute: the kernels walk the
    // output in rows of its width, which must not be zero.
    if out.is_empty() {
        return Ok(());
    }
    match tier.kind() {
        Kind::Scalar => scalar::conv3x3_s2_relu(input, grid, taps, bias, rows, out),
        #[cfg(target_arch = "aarch64")]
        Kind::Neon => neon::conv3x3_s2_relu(input, grid, taps, bias, rows, out),
    }
    Ok(())
}

/// A depthwise 3x3 convolution, stride 2, padding 1, no activation (part 2, 3.1 steps 2 and 4, and 5.2): as
/// [`conv3x3_s2_relu`], but channel `ch` of the output reads only channel `ch` of the input.
///
/// `input` is `[T][F][C]`, `taps` is `[9][C]`, `out` holds output rows `rows` of `[ceil(T/2)][ceil(F/2)][C]`.
pub fn depthwise3x3_s2(
    tier: Tier,
    input: &[f32],
    grid: Grid,
    taps: &[f32],
    bias: &[f32],
    rows: Range<usize>,
    out: &mut [f32],
) -> Result<(), ShapeError> {
    check_3x3(input, grid, grid.channels, taps, bias, &rows, out)?;
    // As in `conv3x3_s2_relu`: nothing to compute, and no row width to walk by.
    if out.is_empty() {
        return Ok(());
    }
    match tier.kind() {
        Kind::Scalar => scalar::depthwise3x3_s2(input, grid, taps, bias, rows, out),
        #[cfg(target_arch = "aarch64")]
        Kind::Neon => neon::depthwise3x3_s2(input, grid, taps, bias, rows, out),
    }
    Ok(())
}

/// `DWTIME` then `SILU`, the conformer's depthwise time convolution (part 2, 5.3): kernel 9, padding 4, per
/// channel; `acc = bias[c]`, then for `j = 0..9`, skipping rows outside `0..T`, `acc = fma(taps[j][c],
/// g[t + j - 4][c], acc)`; then `SILU(acc)`. `taps` and `bias` are the batch-norm-folded ones (part 2, 2.3).
///
/// `g` is `[T][C]`, `taps` is `[9][C]`, `out` holds output rows `rows` (so `rows.len()` rows of `C`).
pub fn depthwise_time9_silu(
    tier: Tier,
    g: Matrix<'_>,
    taps: &[f32],
    bias: &[f32],
    rows: Range<usize>,
    out: MatrixMut<'_>,
) -> Result<(), ShapeError> {
    let fits = Some(taps.len()) == g.cols().checked_mul(9)
        && bias.len() == g.cols()
        && rows.start <= rows.end
        && rows.end <= g.rows()
        && out.rows() == rows.len()
        && out.cols() == g.cols();
    if !fits {
        return Err(ShapeError {
            what: "depthwise_time9_silu: g, taps, bias, rows and output do not fit",
        });
    }
    match tier.kind() {
        Kind::Scalar => scalar::depthwise_time9_silu(g, taps, bias, rows, out),
        #[cfg(target_arch = "aarch64")]
        Kind::Neon => neon::depthwise_time9_silu(g, taps, bias, rows, out),
    }
    Ok(())
}
