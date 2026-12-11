//! The scalar reference of the row reductions. Shapes are checked by the caller.
//!
//! The 16 stripes are an array of 16 accumulators: each is its own chain, so the compiler may keep them in vector
//! registers without changing a bit.

use crate::math;
use crate::{Matrix, MatrixMut};

/// The number of stripes in every row reduction (part 2, 5.7).
pub(super) const STRIPES: usize = 16;

/// `R16`: `w_j = s_j + s_{j+8}`, `u_j = w_j + w_{j+4}`, `(u_0 + u_2) + (u_1 + u_3)`, each addition in that operand
/// order. The NEON tier ends its reductions here too.
pub(super) fn r16(s: [f32; STRIPES]) -> f32 {
    reduce(s, |a, b| a + b)
}

/// The maximum of 16 striped maxima, in `R16`'s tree with `MAX` in place of `+`. The specification lets the maximum
/// be taken in any order; one fixed order makes every tier agree on which NaN or which zero survives as well.
pub(super) fn r16_max(s: [f32; STRIPES]) -> f32 {
    reduce(s, math::max)
}

/// `R16`'s tree with `op`.
fn reduce(s: [f32; STRIPES], op: impl Fn(f32, f32) -> f32) -> f32 {
    let w: [f32; 8] = std::array::from_fn(|j| op(s[j], s[j + 8]));
    let u: [f32; 4] = std::array::from_fn(|j| op(w[j], w[j + 4]));
    op(op(u[0], u[2]), op(u[1], u[3]))
}

/// Adds `x[i]` to stripe `i mod 16` of `stripes`, in increasing `i`. The NEON tier finishes a row's tail with it,
/// from a multiple of 16.
pub(super) fn add_to_stripes(stripes: &mut [f32; STRIPES], x: &[f32]) {
    for chunk in x.chunks(STRIPES) {
        for (stripe, value) in stripes.iter_mut().zip(chunk) {
            *stripe += value;
        }
    }
}

/// Fuses `(x[i] - mean)^2` into stripe `i mod 16`: `v = fma(c, c, v)` with `c = x[i] - mean`.
pub(super) fn add_squares_to_stripes(stripes: &mut [f32; STRIPES], x: &[f32], mean: f32) {
    for chunk in x.chunks(STRIPES) {
        for (stripe, value) in stripes.iter_mut().zip(chunk) {
            let c = value - mean;
            *stripe = math::fma(c, c, *stripe);
        }
    }
}

/// Takes `m = MAX(m, x[i])` into stripe `i mod 16`.
pub(super) fn max_to_stripes(stripes: &mut [f32; STRIPES], x: &[f32]) {
    for chunk in x.chunks(STRIPES) {
        for (stripe, value) in stripes.iter_mut().zip(chunk) {
            *stripe = math::max(*stripe, *value);
        }
    }
}

/// A row's mean from its striped sum: `S16(x) / D` (part 2, 5.4).
pub(super) fn mean(sum: f32, width: usize) -> f32 {
    sum / width as f32
}

/// `inv = 1 / sqrt(R16(squares) / D + 1e-5)` (part 2, 5.4).
pub(super) fn inverse_deviation(squares: [f32; STRIPES], width: usize) -> f32 {
    let var = r16(squares) / width as f32;
    1.0 / (var + EPSILON).sqrt()
}

/// The layer norm's `1e-5` (`0x3727c5ac`).
const EPSILON: f32 = 1e-5;

/// `S16(x)`.
pub(super) fn striped_sum(x: &[f32]) -> f32 {
    let mut stripes = [0.0f32; STRIPES];
    add_to_stripes(&mut stripes, x);
    r16(stripes)
}

/// Layer norm of every row.
pub(super) fn layer_norm(x: Matrix<'_>, gamma: &[f32], beta: &[f32], mut out: MatrixMut<'_>) {
    let width = x.cols();
    for r in 0..x.rows() {
        let (Some(row), Some(out_row)) = (x.row(r), out.row_mut(r)) else {
            return;
        };
        let mean = mean(striped_sum(row), width);
        let mut squares = [0.0f32; STRIPES];
        add_squares_to_stripes(&mut squares, row, mean);
        let inv = inverse_deviation(squares, width);
        normalise(row, mean, inv, gamma, beta, out_row);
    }
}

/// `out[i] = fma((x[i] - mean) * inv, gamma[i], beta[i])`.
pub(super) fn normalise(
    x: &[f32],
    mean: f32,
    inv: f32,
    gamma: &[f32],
    beta: &[f32],
    out: &mut [f32],
) {
    for (((out, x), gamma), beta) in out.iter_mut().zip(x).zip(gamma).zip(beta) {
        *out = math::fma((x - mean) * inv, *gamma, *beta);
    }
}

/// Softmax of one row with an addend and a scale.
///
/// The maximum is taken in 16 stripes from `-inf` (`m = MAX(m, v)`) reduced by `R16`'s tree with `MAX`, the order
/// part 2, 5.7 gives (the reference engine's).
pub(super) fn softmax(x: &[f32], add: &[f32], scale: f32, out: &mut [f32]) {
    scores(x, add, scale, out);
    let mut maxima = [f32::NEG_INFINITY; STRIPES];
    max_to_stripes(&mut maxima, out);
    let max = r16_max(maxima);
    exp_shifted(out, max);
    let inv = 1.0 / striped_sum(out);
    times(out, inv);
}

/// `out[j] = (x[j] + add[j]) * scale`: add, then multiply.
pub(super) fn scores(x: &[f32], add: &[f32], scale: f32, out: &mut [f32]) {
    for ((out, x), add) in out.iter_mut().zip(x).zip(add) {
        *out = (x + add) * scale;
    }
}

/// `v[j] = EXP(v[j] - max)`.
pub(super) fn exp_shifted(v: &mut [f32], max: f32) {
    for value in v {
        *value = math::exp(*value - max);
    }
}

/// `v[j] = v[j] * inv`: the multiply by the reciprocal, not a division by the sum.
pub(super) fn times(v: &mut [f32], inv: f32) {
    for value in v {
        *value *= inv;
    }
}
