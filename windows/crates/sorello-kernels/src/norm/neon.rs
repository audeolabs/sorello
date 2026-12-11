//! The NEON tier of the row reductions: the 16 stripes are four `float32x4_t` accumulators (element `i` in
//! accumulator `(i mod 16) / 4`, lane `i mod 4`), reduced by `R16` exactly. Same pattern as `math/neon.rs`.
//!
//! Each row is walked in blocks of 16, so block element `k` always lands in stripe `k`; the tail after the last
//! whole block starts at stripe 0 and is finished by the scalar helpers, and the stripes are reduced by the scalar
//! `R16`, so the order of every operation is the reference's.
#![allow(unsafe_code)]

use core::arch::aarch64::{
    float32x4_t, vaddq_f32, vbslq_f32, vcgtq_f32, vdupq_n_f32, vfmaq_f32, vld1q_f32, vmulq_f32,
    vst1q_f32, vsubq_f32,
};

use super::scalar::{self, STRIPES};
use crate::math::neon::exp_f32x4;
use crate::{Matrix, MatrixMut};

/// `S16(x)`.
pub(super) fn striped_sum(x: &[f32]) -> f32 {
    // SAFETY: NEON is part of every AArch64 target, which is the only one this module is built for.
    unsafe { striped_sum_neon(x) }
}

#[target_feature(enable = "neon")]
fn striped_sum_neon(x: &[f32]) -> f32 {
    let (blocks, tail) = x.as_chunks::<STRIPES>();
    let mut acc = [vdupq_n_f32(0.0); 4];
    for block in blocks {
        let values = load_block(block);
        for (acc, value) in acc.iter_mut().zip(values) {
            *acc = vaddq_f32(*acc, value);
        }
    }
    let mut stripes = store_block(acc);
    scalar::add_to_stripes(&mut stripes, tail);
    scalar::r16(stripes)
}

/// Layer norm of every row.
pub(super) fn layer_norm(x: Matrix<'_>, gamma: &[f32], beta: &[f32], out: MatrixMut<'_>) {
    // SAFETY: NEON is part of every AArch64 target, which is the only one this module is built for.
    unsafe { layer_norm_neon(x, gamma, beta, out) }
}

#[target_feature(enable = "neon")]
fn layer_norm_neon(x: Matrix<'_>, gamma: &[f32], beta: &[f32], mut out: MatrixMut<'_>) {
    let width = x.cols();
    for r in 0..x.rows() {
        let (Some(row), Some(out_row)) = (x.row(r), out.row_mut(r)) else {
            return;
        };
        let mean = scalar::mean(striped_sum_neon(row), width);
        let inv = scalar::inverse_deviation(squares(row, mean), width);
        normalise(row, mean, inv, gamma, beta, out_row);
    }
}

/// The 16 stripes of `fma(c, c, v)` with `c = x[i] - mean`, from `+0`.
#[target_feature(enable = "neon")]
fn squares(x: &[f32], mean: f32) -> [f32; STRIPES] {
    let (blocks, tail) = x.as_chunks::<STRIPES>();
    let mean_v = vdupq_n_f32(mean);
    let mut acc = [vdupq_n_f32(0.0); 4];
    for block in blocks {
        let values = load_block(block);
        for (acc, value) in acc.iter_mut().zip(values) {
            let c = vsubq_f32(value, mean_v);
            // `vfmaq_f32(a, b, c)` is `b * c + a` rounded once: the reference's `fma(c, c, v)`.
            *acc = vfmaq_f32(*acc, c, c);
        }
    }
    let mut stripes = store_block(acc);
    scalar::add_squares_to_stripes(&mut stripes, tail, mean);
    stripes
}

/// `out[i] = fma((x[i] - mean) * inv, gamma[i], beta[i])`, four at a time.
#[target_feature(enable = "neon")]
fn normalise(x: &[f32], mean: f32, inv: f32, gamma: &[f32], beta: &[f32], out: &mut [f32]) {
    let mean_v = vdupq_n_f32(mean);
    let inv_v = vdupq_n_f32(inv);
    let (out_fours, out_tail) = out.as_chunks_mut::<4>();
    let (x_fours, x_tail) = x.as_chunks::<4>();
    let (gamma_fours, gamma_tail) = gamma.as_chunks::<4>();
    let (beta_fours, beta_tail) = beta.as_chunks::<4>();
    for (((out, x), gamma), beta) in out_fours
        .iter_mut()
        .zip(x_fours)
        .zip(gamma_fours)
        .zip(beta_fours)
    {
        // SAFETY: each of `x`, `gamma` and `beta` is exactly four `f32`s, which is what each load reads.
        let (x, gamma, beta) = unsafe {
            (
                vld1q_f32(x.as_ptr()),
                vld1q_f32(gamma.as_ptr()),
                vld1q_f32(beta.as_ptr()),
            )
        };
        let scaled = vmulq_f32(vsubq_f32(x, mean_v), inv_v);
        let result = vfmaq_f32(beta, scaled, gamma);
        // SAFETY: `out` is exactly four `f32`s, which is what the store writes.
        unsafe { vst1q_f32(out.as_mut_ptr(), result) };
    }
    scalar::normalise(x_tail, mean, inv, gamma_tail, beta_tail, out_tail);
}

/// Softmax of one row with an addend and a scale.
pub(super) fn softmax(x: &[f32], add: &[f32], scale: f32, out: &mut [f32]) {
    // SAFETY: NEON is part of every AArch64 target, which is the only one this module is built for.
    unsafe { softmax_neon(x, add, scale, out) }
}

/// The reference's steps in its order: the scores into `out`, their striped maximum, `EXP` of each minus it, the
/// striped sum, and the multiply by its reciprocal. Each step's tail is the reference's own code.
#[target_feature(enable = "neon")]
fn softmax_neon(x: &[f32], add: &[f32], scale: f32, out: &mut [f32]) {
    let scale_v = vdupq_n_f32(scale);
    {
        let (out_fours, out_tail) = out.as_chunks_mut::<4>();
        let (x_fours, x_tail) = x.as_chunks::<4>();
        let (add_fours, add_tail) = add.as_chunks::<4>();
        for ((out, x), add) in out_fours.iter_mut().zip(x_fours).zip(add_fours) {
            // SAFETY: `x` and `add` are each exactly four `f32`s, which is what each load reads.
            let (x, add) = unsafe { (vld1q_f32(x.as_ptr()), vld1q_f32(add.as_ptr())) };
            store(out, vmulq_f32(vaddq_f32(x, add), scale_v));
        }
        scalar::scores(x_tail, add_tail, scale, out_tail);
    }

    let max = {
        let (blocks, tail) = out.as_chunks::<STRIPES>();
        let mut acc = [vdupq_n_f32(f32::NEG_INFINITY); 4];
        for block in blocks {
            let values = load_block(block);
            for (acc, value) in acc.iter_mut().zip(values) {
                // MAX(m, v) is a compare and a select, as the reference's `math::max`: `vmaxq_f32` would return NaN
                // for a NaN and need not pick the second operand between zeros.
                *acc = vbslq_f32(vcgtq_f32(*acc, value), *acc, value);
            }
        }
        let mut maxima = store_block(acc);
        scalar::max_to_stripes(&mut maxima, tail);
        scalar::r16_max(maxima)
    };

    let max_v = vdupq_n_f32(max);
    let (fours, tail) = out.as_chunks_mut::<4>();
    for four in fours.iter_mut() {
        store(four, exp_f32x4(vsubq_f32(load(four), max_v)));
    }
    scalar::exp_shifted(tail, max);

    let inv = 1.0 / striped_sum_neon(out);
    let inv_v = vdupq_n_f32(inv);
    let (fours, tail) = out.as_chunks_mut::<4>();
    for four in fours.iter_mut() {
        store(four, vmulq_f32(load(four), inv_v));
    }
    scalar::times(tail, inv);
}

/// Four values as a vector.
#[target_feature(enable = "neon")]
fn load(four: &[f32; 4]) -> float32x4_t {
    // SAFETY: `four` is exactly four `f32`s, which is what the load reads.
    unsafe { vld1q_f32(four.as_ptr()) }
}

/// Writes `value` to `four`.
#[target_feature(enable = "neon")]
fn store(four: &mut [f32; 4], value: float32x4_t) {
    // SAFETY: `four` is exactly four `f32`s, which is what the store writes.
    unsafe { vst1q_f32(four.as_mut_ptr(), value) }
}

/// The 16 values of a block as four vectors, stripe `k` in vector `k / 4`, lane `k mod 4`.
#[target_feature(enable = "neon")]
fn load_block(block: &[f32; STRIPES]) -> [float32x4_t; 4] {
    let (fours, _) = block.as_chunks::<4>();
    // SAFETY: each `four` is exactly four `f32`s, which is what the load reads.
    std::array::from_fn(|k| unsafe { vld1q_f32(fours[k].as_ptr()) })
}

/// Four accumulators back to the 16 stripes they hold, stripe `k` from vector `k / 4`, lane `k mod 4`.
#[target_feature(enable = "neon")]
fn store_block(acc: [float32x4_t; 4]) -> [f32; STRIPES] {
    let mut stripes = [0.0f32; STRIPES];
    let (fours, _) = stripes.as_chunks_mut::<4>();
    for (four, value) in fours.iter_mut().zip(acc) {
        // SAFETY: `four` is exactly four `f32`s, which is what the store writes.
        unsafe { vst1q_f32(four.as_mut_ptr(), value) };
    }
    stripes
}
