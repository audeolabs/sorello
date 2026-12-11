//! The NEON tier of quantisation and the 1-bit product. The integer products use the dot-product extension
//! (`vdotq_s32`): the NEON tier exists only where it was detected (`Tier::available`), and each function that uses
//! it is entered with `#[target_feature(enable = "neon,dotprod")]`.
//!
//! The product works on tiles: a few activation rows (each row's components counted separately) against a few
//! outputs, so each 16 bytes of activations and each 16 bytes of codes are loaded once per tile and every load feeds
//! several dot products. The codes' layout (`super::BLOCK`) makes one test against a constant give the 16 lane masks
//! of 16 consecutive inputs; a mask is `-1` where the code is `+1`, so the dot product with the masks is minus the
//! sum over the inputs whose code is set, and the dot product with the codes follows from the row's total.
#![allow(unsafe_code)]

use core::arch::aarch64::{float32x4_t, vaddvq_s32};
use core::arch::aarch64::{
    int8x16_t, int32x4_t, uint8x16_t, vabsq_f32, vandq_u32, vcleq_f32, vcombine_s8, vcombine_s16,
    vcvtq_s32_f32, vdotq_s32, vdupq_n_f32, vdupq_n_s8, vdupq_n_s32, vdupq_n_u8, vdupq_n_u32,
    vfmsq_f32, vld1q_f32, vld1q_s8, vld1q_u8, vmaxq_f32, vmaxvq_f32, vminq_f32, vminvq_u32,
    vmovn_s16, vmovn_s32, vmulq_f32, vreinterpretq_s8_u8, vrndnq_f32, vst1q_s8, vtstq_u8,
};

use super::{
    BLOCK, BLOCK_BYTES, BinaryRows, Precision, QuantiseError, QuantisedMut, QuantisedRows,
    RowScale, output,
};
use crate::{Matrix, MatrixMut};

/// Quantises every row of `x` into `out`.
pub(super) fn quantise(x: Matrix<'_>, out: QuantisedMut<'_>) -> Result<(), QuantiseError> {
    // SAFETY: NEON is part of every AArch64 target, which is the only one this module is built for.
    unsafe { quantise_neon(x, out) }
}

#[target_feature(enable = "neon")]
fn quantise_neon(x: Matrix<'_>, out: QuantisedMut<'_>) -> Result<(), QuantiseError> {
    let QuantisedMut {
        precision,
        cols,
        rows,
        q0,
        q1,
        scales,
    } = out;
    for (r, s) in scales.iter_mut().enumerate().take(rows) {
        let Some(row) = x.row(r) else {
            break;
        };
        let q0 = &mut q0[r * cols..(r + 1) * cols];
        let q1 = match precision {
            Precision::I8x1 => &mut [][..],
            Precision::I8x2 => &mut q1[r * cols..(r + 1) * cols],
        };
        *s = quantise_row(precision, row, q0, q1)?;
    }
    Ok(())
}

/// Part 2, 4.2 for one row, sixteen values at a time: exactly the scalar reference's components and `s`.
#[target_feature(enable = "neon")]
fn quantise_row(
    precision: Precision,
    row: &[f32],
    q0: &mut [i8],
    q1: &mut [i8],
) -> Result<f32, QuantiseError> {
    // Every value is checked finite (`|v| <= f32::MAX` is false for NaN and the infinities). With no NaN, and
    // magnitudes that are never `-0`, the maximum is the same whatever the order or the instruction.
    let largest = vdupq_n_f32(f32::MAX);
    let mut finite = vdupq_n_u32(u32::MAX);
    let mut maxima = [vdupq_n_f32(0.0); 4];
    let (sixteens, rest) = row.as_chunks::<16>();
    for sixteen in sixteens {
        for (lanes, maximum) in sixteen.as_chunks::<4>().0.iter().zip(maxima.iter_mut()) {
            // SAFETY: `lanes` is exactly four `f32`s, which is what the load reads.
            let magnitude = vabsq_f32(unsafe { vld1q_f32(lanes.as_ptr()) });
            finite = vandq_u32(finite, vcleq_f32(magnitude, largest));
            *maximum = vmaxq_f32(*maximum, magnitude);
        }
    }
    let mut all_finite = vminvq_u32(finite) != 0;
    let mut m = vmaxvq_f32(vmaxq_f32(
        vmaxq_f32(maxima[0], maxima[1]),
        vmaxq_f32(maxima[2], maxima[3]),
    ));
    for v in rest {
        all_finite &= v.is_finite();
        let magnitude = v.abs();
        if magnitude > m {
            m = magnitude;
        }
    }
    if !all_finite {
        return Err(QuantiseError::NonFinite);
    }
    let Some(scale) = RowScale::of(precision, m) else {
        q0.fill(0);
        q1.fill(0);
        return Ok(0.0);
    };

    let inv = vdupq_n_f32(scale.inv);
    let s = vdupq_n_f32(scale.s);
    let mult1 = vdupq_n_f32(scale.mult1);
    let done = sixteens.len() * 16;
    let (q0_sixteens, _) = q0.as_chunks_mut::<16>();
    for (i, (sixteen, q0)) in sixteens.iter().zip(q0_sixteens).enumerate() {
        let mut first = [vdupq_n_f32(0.0); 4];
        let mut second = [vdupq_n_f32(0.0); 4];
        for (lane, lanes) in sixteen.as_chunks::<4>().0.iter().enumerate() {
            // SAFETY: `lanes` is exactly four `f32`s, which is what the load reads.
            let v = unsafe { vld1q_f32(lanes.as_ptr()) };
            let c0 = clamped(vrndnq_f32(vmulq_f32(v, inv)));
            first[lane] = c0;
            if precision == Precision::I8x2 {
                // `vfmsq_f32(v, c0, s)` negates `c0` and adds the product to `v`, rounded once: `fma(-q0, s, v)`.
                let r = vfmsq_f32(v, c0, s);
                second[lane] = clamped(vrndnq_f32(vmulq_f32(r, mult1)));
            }
        }
        // SAFETY: `q0` is exactly sixteen bytes, which is what the store writes.
        unsafe { vst1q_s8(q0.as_mut_ptr(), narrow(first)) };
        if precision == Precision::I8x2
            && let Some(q1) = q1.get_mut(16 * i..16 * i + 16)
        {
            // SAFETY: `q1` is exactly sixteen bytes, which is what the store writes.
            unsafe { vst1q_s8(q1.as_mut_ptr(), narrow(second)) };
        }
    }
    let q1_rest = q1.get_mut(done..).unwrap_or(&mut []);
    super::scalar::quantise_values(precision, scale, rest, &mut q0[done..], q1_rest);
    Ok(scale.s)
}

/// `clamp(v, -127, 127)` in each lane; `v` is never NaN here, so minimum and maximum are the scalar clamp.
#[target_feature(enable = "neon")]
fn clamped(v: float32x4_t) -> float32x4_t {
    vminq_f32(vmaxq_f32(v, vdupq_n_f32(-127.0)), vdupq_n_f32(127.0))
}

/// Sixteen whole numbers in `-127..=127`, four lanes each, as sixteen bytes; every conversion is exact.
#[target_feature(enable = "neon")]
fn narrow(values: [float32x4_t; 4]) -> int8x16_t {
    let [a, b, c, d] = values.map(|v| vmovn_s32(vcvtq_s32_f32(v)));
    vcombine_s8(vmovn_s16(vcombine_s16(a, b)), vmovn_s16(vcombine_s16(c, d)))
}

/// Rows per tile in the product.
const ROWS: usize = 4;

/// The 1-bit product.
pub(super) fn project(x: QuantisedRows<'_>, w: BinaryRows<'_>, y: MatrixMut<'_>) {
    // SAFETY: a NEON `Tier` is only handed out where `Tier::available` detected the dot-product extension
    // (`dotprod`), and NEON is part of every AArch64 target: the CPU runs every instruction this enables.
    unsafe { project_dotprod(x, w, y) }
}

#[target_feature(enable = "neon,dotprod")]
fn project_dotprod(x: QuantisedRows<'_>, w: BinaryRows<'_>, mut y: MatrixMut<'_>) {
    let source = x.source;
    let matrix = w.matrix;
    let (cols, precision) = (source.cols, source.precision);
    let components = precision.components();
    let full = cols / BLOCK;
    let rest = cols % BLOCK;
    let row_bytes = matrix.blocks * BLOCK_BYTES;
    let mut start = x.rows.start;
    while start < x.rows.end {
        let tile = if x.rows.end - start >= ROWS {
            start..start + ROWS
        } else {
            start..start + 1
        };
        // Activation row `k` of the tile is component `k % components` of row `tile.start + k / components`.
        let mut rows: [&[[i8; BLOCK]]; 2 * ROWS] = [&[]; 2 * ROWS];
        let mut tails = [[0_i8; BLOCK]; 2 * ROWS];
        let mut totals = [0_i32; 2 * ROWS];
        let count = tile.len() * components;
        for k in 0..count {
            let t = tile.start + k / components;
            let values = if k % components == 0 {
                &source.q0
            } else {
                &source.q1
            };
            let values = &values[t * cols..(t + 1) * cols];
            totals[k] = total(values);
            let (blocks, tail) = values.as_chunks::<BLOCK>();
            rows[k] = blocks;
            tails[k][..rest].copy_from_slice(tail);
        }
        let mut j = 0;
        while j < w.outputs.len() {
            let o = w.outputs.start + j;
            let codes = |o: usize| {
                let (blocks, _) =
                    matrix.codes[o * row_bytes..(o + 1) * row_bytes].as_chunks::<BLOCK_BYTES>();
                blocks
            };
            let remaining = w.outputs.len() - j;
            // Each arm computes, for its tile, every activation row's dot product with each output's masks.
            let (outputs, sums) = match (components, count, remaining) {
                (1, ROWS, 4..) => (4, tile_dots::<4, 4>(&rows, &tails, codes, o, full).spread()),
                (1, ROWS, _) => (1, tile_dots::<4, 1>(&rows, &tails, codes, o, full).spread()),
                (1, _, 4..) => (4, tile_dots::<1, 4>(&rows, &tails, codes, o, full).spread()),
                (1, _, _) => (1, tile_dots::<1, 1>(&rows, &tails, codes, o, full).spread()),
                (_, 8, 2..) => (2, tile_dots::<8, 2>(&rows, &tails, codes, o, full).spread()),
                (_, 8, _) => (1, tile_dots::<8, 1>(&rows, &tails, codes, o, full).spread()),
                (_, _, 2..) => (2, tile_dots::<2, 2>(&rows, &tails, codes, o, full).spread()),
                (_, _, _) => (1, tile_dots::<2, 1>(&rows, &tails, codes, o, full).spread()),
            };
            for (i, t) in tile.clone().enumerate() {
                let Some(row) = y.row_mut(t - x.rows.start) else {
                    continue;
                };
                for (n, cell) in row[j..j + outputs].iter_mut().enumerate() {
                    // `sums` is minus each row's total over the inputs whose code is +1, so the dot product with
                    // the codes is `2 * set - total = -2 * sums - total`.
                    let d = |k: usize| -2 * sums[k][n] - totals[k];
                    let d1 = if components == 2 { d(2 * i + 1) } else { 0 };
                    *cell = output(
                        precision,
                        d(i * components),
                        d1,
                        matrix.scale[o + n],
                        source.scales[t],
                    );
                }
            }
            j += outputs;
        }
        start = tile.end;
    }
}

/// The sum of a row's values.
#[target_feature(enable = "neon")]
fn total(values: &[i8]) -> i32 {
    values.iter().map(|&q| i32::from(q)).sum()
}

/// A tile's dot products, `[activation row][output]`, laid out in the largest tile's shape.
type Sums = [[i32; 4]; 2 * ROWS];

/// Widens an `A` by `OB` result to [`Sums`].
trait Spread {
    fn spread(self) -> Sums;
}

impl<const A: usize, const OB: usize> Spread for [[i32; OB]; A] {
    fn spread(self) -> Sums {
        let mut sums = [[0; 4]; 2 * ROWS];
        for (into, from) in sums.iter_mut().zip(self) {
            into[..OB].copy_from_slice(&from);
        }
        sums
    }
}

/// The dot products of the first `A` activation rows with the masks of outputs `o .. o + OB`, over the full
/// blocks (`rows`) and the padded last block (`tails`), if there is one.
#[target_feature(enable = "neon,dotprod")]
fn tile_dots<'a, const A: usize, const OB: usize>(
    rows: &[&'a [[i8; BLOCK]]; 2 * ROWS],
    tails: &'a [[i8; BLOCK]; 2 * ROWS],
    codes: impl Fn(usize) -> &'a [[u8; BLOCK_BYTES]],
    o: usize,
    full: usize,
) -> [[i32; OB]; A] {
    let mut acts: [&[[i8; BLOCK]]; A] = [&[]; A];
    acts.copy_from_slice(&rows[..A]);
    let mut weights: [&[[u8; BLOCK_BYTES]]; OB] = [&[]; OB];
    for (n, weight) in weights.iter_mut().enumerate() {
        *weight = codes(o + n);
    }
    let mut sums = dots::<A, OB>(&acts, &weights.map(|w| &w[..full]));
    if weights[0].len() > full {
        let mut padded: [&[[i8; BLOCK]]; A] = [&[]; A];
        for (k, row) in padded.iter_mut().enumerate() {
            *row = core::slice::from_ref(&tails[k]);
        }
        let tail = dots::<A, OB>(&padded, &weights.map(|w| &w[full..full + 1]));
        for (sums, tail) in sums.iter_mut().zip(tail) {
            for (sum, tail) in sums.iter_mut().zip(tail) {
                *sum += tail;
            }
        }
    }
    sums
}

/// For each of `A` activation rows and `OB` outputs, the dot product of the row with the output's masks over the
/// given blocks: minus the row's sum over the inputs whose code is set. Every slice has the same number of blocks.
#[target_feature(enable = "neon,dotprod")]
fn dots<const A: usize, const OB: usize>(
    acts: &[&[[i8; BLOCK]]; A],
    codes: &[&[[u8; BLOCK_BYTES]]; OB],
) -> [[i32; OB]; A] {
    let blocks = codes.first().map_or(0, |codes| codes.len());
    let mut acc: [[int32x4_t; OB]; A] = [[vdupq_n_s32(0); OB]; A];
    for b in 0..blocks {
        let mut bytes: [uint8x16_t; OB] = [vdupq_n_u8(0); OB];
        for (bytes, codes) in bytes.iter_mut().zip(codes) {
            // SAFETY: `codes[b]` is exactly sixteen bytes, which is what the load reads.
            *bytes = unsafe { vld1q_u8(codes[b].as_ptr()) };
        }
        for s in 0..8 {
            let bit = vdupq_n_u8(1 << s);
            let mut masks: [int8x16_t; OB] = [vdupq_n_s8(0); OB];
            for (mask, &bytes) in masks.iter_mut().zip(&bytes) {
                *mask = vreinterpretq_s8_u8(vtstq_u8(bytes, bit));
            }
            for (acc, act) in acc.iter_mut().zip(acts) {
                let values = &act[b][16 * s..16 * s + 16];
                // SAFETY: `values` is exactly sixteen bytes, which is what the load reads.
                let a = unsafe { vld1q_s8(values.as_ptr()) };
                for (acc, &mask) in acc.iter_mut().zip(&masks) {
                    *acc = vdotq_s32(*acc, a, mask);
                }
            }
        }
    }
    let mut sums = [[0; OB]; A];
    for (sums, acc) in sums.iter_mut().zip(&acc) {
        for (sum, &acc) in sums.iter_mut().zip(acc) {
            *sum = vaddvq_s32(acc);
        }
    }
    sums
}
