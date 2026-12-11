//! Row reductions in a fixed order: the striped sum, layer norm and softmax (part 2, 5.4 and 5.7).
//!
//! A row reduction always uses 16 stripes (element `i` in stripe `i mod 16`, in increasing `i`) and the fixed
//! `R16` tree, so a 4-, 8- or 16-lane vector holds the stripes exactly and every tier gives the same bits.

mod scalar;

#[cfg(target_arch = "aarch64")]
mod neon;

use crate::tier::Kind;
use crate::{Matrix, MatrixMut, ShapeError, Tier};

/// `S16(x)`: 16 stripes from `+0`, element `i` added to stripe `i mod 16` in increasing `i` (plain additions), then
/// the `R16` tree `((s0+s8)+(s4+s12)) + ...` exactly as part 2, 5.7 writes it. Not the sequential sum (example 8.5).
pub fn striped_sum(tier: Tier, x: &[f32]) -> f32 {
    match tier.kind() {
        Kind::Scalar => scalar::striped_sum(x),
        #[cfg(target_arch = "aarch64")]
        Kind::Neon => neon::striped_sum(x),
    }
}

/// `LN`, the layer norm of part 2, 5.4, applied to each row of `x` (`[R][D]`) into `out` (`[R][D]`): the mean by
/// [`striped_sum`], the biased variance from 16 fused stripes of `(x - mean)^2`, `inv = 1 / sqrt(var + 1e-5)`, and
/// `out = fma((x - mean) * inv, gamma, beta)`. Any `D` works (the tests use 32; the encoder uses 1024).
pub fn layer_norm(
    tier: Tier,
    x: Matrix<'_>,
    gamma: &[f32],
    beta: &[f32],
    out: MatrixMut<'_>,
) -> Result<(), ShapeError> {
    if gamma.len() != x.cols() || beta.len() != x.cols() {
        return Err(ShapeError {
            what: "layer_norm: gamma and beta have one value per column",
        });
    }
    if out.rows() != x.rows() || out.cols() != x.cols() {
        return Err(ShapeError {
            what: "layer_norm: x and out differ in shape",
        });
    }
    match tier.kind() {
        Kind::Scalar => scalar::layer_norm(x, gamma, beta, out),
        #[cfg(target_arch = "aarch64")]
        Kind::Neon => neon::layer_norm(x, gamma, beta, out),
    }
    Ok(())
}

/// `SOFTMAX` of one row with an addend and a scale (part 2, 5.7): `v = (x + add) * scale`, `e = EXP(v - max v)`,
/// `out = e * (1 / S16(e))`. Attention passes the content scores, the position scores and `1 / sqrt(128)`.
///
/// The specification lets the maximum be taken in any order, since for finite values only the sign of a zero
/// maximum depends on it and that does not change `EXP(v - max)`. Here it has one order on every tier, 16 striped
/// running `MAX(m, v)` from `-inf` reduced by `R16`'s tree with `MAX`, so a row holding a NaN also gives the same
/// bits everywhere.
pub fn softmax(
    tier: Tier,
    x: &[f32],
    add: &[f32],
    scale: f32,
    out: &mut [f32],
) -> Result<(), ShapeError> {
    if add.len() != x.len() || out.len() != x.len() {
        return Err(ShapeError {
            what: "softmax: x, add and out differ in length",
        });
    }
    match tier.kind() {
        Kind::Scalar => scalar::softmax(x, add, scale, out),
        #[cfg(target_arch = "aarch64")]
        Kind::Neon => neon::softmax(x, add, scale, out),
    }
    Ok(())
}
