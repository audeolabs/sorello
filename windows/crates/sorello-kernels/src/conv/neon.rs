//! The NEON tier of the convolutions: lanes are channels, each lane its own chain. Same pattern as `math/neon.rs`.
//!
//! For each output position, the taps inside the input are gathered once, in the specification's order, each as its
//! row of weights and what it multiplies, cut into vectors of four channels. Then sixteen channels at a time (four
//! vectors, so four chains run side by side), then four at a time, start from their biases and take the taps in that
//! order; the channels after the last whole vector are finished by the scalar code.
#![allow(unsafe_code)]

use std::ops::Range;

use core::arch::aarch64::{
    float32x4_t, vbslq_f32, vcgtq_f32, vdupq_n_f32, vfmaq_f32, vld1q_f32, vst1q_f32,
};

use super::Grid;
use super::scalar;
use crate::math::neon::silu_f32x4;
use crate::{Matrix, MatrixMut};

/// Rows of four-channel vectors.
type Vectors<'a> = &'a [[f32; 4]];

/// The first subsampling convolution, then `RELU`.
pub(super) fn conv3x3_s2_relu(
    input: &[f32],
    grid: Grid,
    taps: &[f32],
    bias: &[f32],
    rows: Range<usize>,
    out: &mut [f32],
) {
    // SAFETY: NEON is part of every AArch64 target, which is the only one this module is built for.
    unsafe { conv3x3_s2_relu_neon(input, grid, taps, bias, rows, out) }
}

#[target_feature(enable = "neon")]
fn conv3x3_s2_relu_neon(
    input: &[f32],
    grid: Grid,
    taps: &[f32],
    bias: &[f32],
    rows: Range<usize>,
    out: &mut [f32],
) {
    let channels = bias.len();
    let freq = grid.halved(channels).freq;
    let tap_rows = tap_rows(taps, channels);
    let bias4 = bias.as_chunks::<4>().0;
    for (t, out_row) in rows.zip(out.chunks_exact_mut(freq * channels)) {
        for (f, position) in out_row.chunks_exact_mut(channels).enumerate() {
            // The one input value each tap inside multiplies, broadcast to every channel.
            let mut weights: [Vectors<'_>; 9] = [&[]; 9];
            let mut values = [0.0f32; 9];
            let mut count = 0;
            for (tap, at) in scalar::taps_inside(grid, t, f) {
                weights[count] = tap_rows[tap];
                values[count] = input[at];
                count += 1;
            }
            let (weights, values) = (&weights[..count], &values[..count]);
            let (fours, tail) = position.as_chunks_mut::<4>();
            let (sixteens, rest) = fours.as_chunks_mut::<4>();
            for (block, sixteen) in sixteens.iter_mut().enumerate() {
                let acc = broadcast_chains::<4>(4 * block, bias4, weights, values);
                for (four, acc) in sixteen.iter_mut().zip(acc) {
                    store(four, relu(acc));
                }
            }
            let first = 4 * sixteens.len();
            for (k, four) in rest.iter_mut().enumerate() {
                let [acc] = broadcast_chains::<1>(first + k, bias4, weights, values);
                store(four, relu(acc));
            }
            let whole = channels - channels % 4;
            scalar::conv0_position(input, grid, taps, bias, (t, f), whole..channels, tail);
        }
    }
}

/// A depthwise 3x3 stride-2 convolution.
pub(super) fn depthwise3x3_s2(
    input: &[f32],
    grid: Grid,
    taps: &[f32],
    bias: &[f32],
    rows: Range<usize>,
    out: &mut [f32],
) {
    // SAFETY: NEON is part of every AArch64 target, which is the only one this module is built for.
    unsafe { depthwise3x3_s2_neon(input, grid, taps, bias, rows, out) }
}

#[target_feature(enable = "neon")]
fn depthwise3x3_s2_neon(
    input: &[f32],
    grid: Grid,
    taps: &[f32],
    bias: &[f32],
    rows: Range<usize>,
    out: &mut [f32],
) {
    let channels = grid.channels;
    let freq = grid.halved(channels).freq;
    let tap_rows = tap_rows(taps, channels);
    let bias4 = bias.as_chunks::<4>().0;
    for (t, out_row) in rows.zip(out.chunks_exact_mut(freq * channels)) {
        for (f, position) in out_row.chunks_exact_mut(channels).enumerate() {
            let mut weights: [Vectors<'_>; 9] = [&[]; 9];
            let mut values: [Vectors<'_>; 9] = [&[]; 9];
            let mut count = 0;
            for (tap, at) in scalar::taps_inside(grid, t, f) {
                weights[count] = tap_rows[tap];
                values[count] = input[at * channels..(at + 1) * channels].as_chunks::<4>().0;
                count += 1;
            }
            let (weights, values) = (&weights[..count], &values[..count]);
            write_chains(position, bias4, weights, values, |acc| acc);
            let whole = channels - channels % 4;
            let tail = &mut position[whole..];
            scalar::depthwise_position(input, grid, taps, bias, (t, f), whole..channels, tail);
        }
    }
}

/// The depthwise time convolution, then `SILU`.
pub(super) fn depthwise_time9_silu(
    g: Matrix<'_>,
    taps: &[f32],
    bias: &[f32],
    rows: Range<usize>,
    out: MatrixMut<'_>,
) {
    // SAFETY: NEON is part of every AArch64 target, which is the only one this module is built for.
    unsafe { depthwise_time9_silu_neon(g, taps, bias, rows, out) }
}

#[target_feature(enable = "neon")]
fn depthwise_time9_silu_neon(
    g: Matrix<'_>,
    taps: &[f32],
    bias: &[f32],
    rows: Range<usize>,
    mut out: MatrixMut<'_>,
) {
    let channels = g.cols();
    let tap_rows = tap_rows(taps, channels);
    let bias4 = bias.as_chunks::<4>().0;
    for (r, t) in rows.enumerate() {
        let Some(out_row) = out.row_mut(r) else {
            return;
        };
        let mut weights: [Vectors<'_>; 9] = [&[]; 9];
        let mut values: [Vectors<'_>; 9] = [&[]; 9];
        let mut count = 0;
        for (j, row) in scalar::rows_inside(g.rows(), t) {
            if let Some(row) = g.row(row) {
                weights[count] = tap_rows[j];
                values[count] = row.as_chunks::<4>().0;
                count += 1;
            }
        }
        let (weights, values) = (&weights[..count], &values[..count]);
        write_chains(out_row, bias4, weights, values, |acc| silu_f32x4(acc));
        let whole = channels - channels % 4;
        let tail = &mut out_row[whole..];
        scalar::time9_row(g, taps, bias, t, whole..channels, tail);
    }
}

/// The nine rows of `taps` (`[9][C]`), each cut into vectors of four channels (the last partial vector left out).
fn tap_rows(taps: &[f32], channels: usize) -> [Vectors<'_>; 9] {
    std::array::from_fn(|tap| {
        taps.get(tap * channels..(tap + 1) * channels)
            .unwrap_or_default()
            .as_chunks::<4>()
            .0
    })
}

/// Writes every whole vector of `position`'s channels: each chain from its bias through `weights[i] * values[i]` in
/// order, then `activation`. The channels after the last whole vector are left to the caller.
#[target_feature(enable = "neon")]
fn write_chains(
    position: &mut [f32],
    bias: Vectors<'_>,
    weights: &[Vectors<'_>],
    values: &[Vectors<'_>],
    activation: impl Fn(float32x4_t) -> float32x4_t,
) {
    let (fours, _) = position.as_chunks_mut::<4>();
    let (sixteens, rest) = fours.as_chunks_mut::<4>();
    for (block, sixteen) in sixteens.iter_mut().enumerate() {
        let acc = chains::<4>(4 * block, bias, weights, values);
        for (four, acc) in sixteen.iter_mut().zip(acc) {
            store(four, activation(acc));
        }
    }
    let first = 4 * sixteens.len();
    for (k, four) in rest.iter_mut().enumerate() {
        let [acc] = chains::<1>(first + k, bias, weights, values);
        store(four, activation(acc));
    }
}

/// `V` vectors of chains starting at vector `first`: `acc = bias`, then for each tap in order
/// `acc = fma(weight, value, acc)`. `vfmaq_f32(acc, w, x)` is `w * x + acc` rounded once, the reference's
/// `fma(w, x, acc)`.
#[target_feature(enable = "neon")]
#[inline]
fn chains<const V: usize>(
    first: usize,
    bias: Vectors<'_>,
    weights: &[Vectors<'_>],
    values: &[Vectors<'_>],
) -> [float32x4_t; V] {
    let mut acc = [vdupq_n_f32(0.0); V];
    for (k, acc) in acc.iter_mut().enumerate() {
        *acc = load(&bias[first + k]);
    }
    for (weights, values) in weights.iter().zip(values) {
        for (k, acc) in acc.iter_mut().enumerate() {
            *acc = vfmaq_f32(*acc, load(&weights[first + k]), load(&values[first + k]));
        }
    }
    acc
}

/// As [`chains`], each tap multiplying one value broadcast to every channel (the first convolution's one input
/// channel).
#[target_feature(enable = "neon")]
#[inline]
fn broadcast_chains<const V: usize>(
    first: usize,
    bias: Vectors<'_>,
    weights: &[Vectors<'_>],
    values: &[f32],
) -> [float32x4_t; V] {
    let mut acc = [vdupq_n_f32(0.0); V];
    for (k, acc) in acc.iter_mut().enumerate() {
        *acc = load(&bias[first + k]);
    }
    for (weights, &value) in weights.iter().zip(values) {
        let value = vdupq_n_f32(value);
        for (k, acc) in acc.iter_mut().enumerate() {
            *acc = vfmaq_f32(*acc, load(&weights[first + k]), value);
        }
    }
    acc
}

/// `RELU = MAX(acc, +0)` in each lane: a compare and a select, so -0 and NaN give +0 as in the reference.
#[target_feature(enable = "neon")]
#[inline]
fn relu(acc: float32x4_t) -> float32x4_t {
    let zero = vdupq_n_f32(0.0);
    vbslq_f32(vcgtq_f32(acc, zero), acc, zero)
}

/// Four values as a vector.
#[target_feature(enable = "neon")]
#[inline]
fn load(four: &[f32; 4]) -> float32x4_t {
    // SAFETY: `four` is exactly four `f32`s, which is what the load reads.
    unsafe { vld1q_f32(four.as_ptr()) }
}

/// Writes `value` to `four`.
#[target_feature(enable = "neon")]
#[inline]
fn store(four: &mut [f32; 4], value: float32x4_t) {
    // SAFETY: `four` is exactly four `f32`s, which is what the store writes.
    unsafe { vst1q_f32(four.as_mut_ptr(), value) }
}
