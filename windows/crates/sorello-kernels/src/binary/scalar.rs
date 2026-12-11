//! The scalar reference of quantisation and the 1-bit product. Shapes are checked by the caller.
//!
//! The integer dot products may be written in any form that gives the exact integer, including one the compiler
//! vectorises; the float steps around them are written exactly as the specification orders them.
//!
//! This is also what x86-64 runs in v0 (ruling E14), so the integer loop is shaped for the compiler's vectoriser:
//! each output's codes are unpacked once, in input order, into a byte per input that is `0` for `+1` and `-1` for
//! `-1`, so that `q * c` is `(q ^ f) - f`, a sign flip without a multiply. Every activation row then sums its
//! flipped values in 16-bit lanes, one block of 128 at a time (at most `128 * 127 = 16256` in magnitude), which
//! SSE2 does eight values to a register instead of the four that 32-bit lanes allow.

use super::{
    BLOCK, BLOCK_BYTES, BinaryRows, Precision, QuantiseError, QuantisedMut, QuantisedRows,
    RowScale, component, output,
};
use crate::{Matrix, MatrixMut};

/// Quantises every row of `x` into `out`.
pub(super) fn quantise(x: Matrix<'_>, out: QuantisedMut<'_>) -> Result<(), QuantiseError> {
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

/// Part 2, 4.2 for one row: fills `q0` (and `q1` at `I8x2`; it is empty at `I8x1`) and returns `s`.
fn quantise_row(
    precision: Precision,
    row: &[f32],
    q0: &mut [i8],
    q1: &mut [i8],
) -> Result<f32, QuantiseError> {
    if row.iter().any(|v| !v.is_finite()) {
        return Err(QuantiseError::NonFinite);
    }
    let mut m = 0.0_f32;
    for v in row {
        let magnitude = v.abs();
        if magnitude > m {
            m = magnitude;
        }
    }
    match RowScale::of(precision, m) {
        None => {
            q0.fill(0);
            q1.fill(0);
            Ok(0.0)
        }
        Some(scale) => {
            quantise_values(precision, scale, row, q0, q1);
            Ok(scale.s)
        }
    }
}

/// Part 2, 4.2 step 5 for each value of a row that is not too small. The NEON tier uses it for its tails.
pub(super) fn quantise_values(
    precision: Precision,
    scale: RowScale,
    row: &[f32],
    q0: &mut [i8],
    q1: &mut [i8],
) {
    for (i, (&v, q0)) in row.iter().zip(q0.iter_mut()).enumerate() {
        let c0 = component(v * scale.inv);
        *q0 = c0 as i8;
        if precision == Precision::I8x2 {
            let r = crate::math::fma(-c0, scale.s, v);
            q1[i] = component(r * scale.mult1) as i8;
        }
    }
}

/// The 1-bit product.
pub(super) fn project(x: QuantisedRows<'_>, w: BinaryRows<'_>, mut y: MatrixMut<'_>) {
    let source = x.source;
    let matrix = w.matrix;
    let (cols, precision) = (source.cols, source.precision);
    let row_bytes = matrix.blocks * BLOCK_BYTES;
    let mut flips = vec![0_i8; matrix.blocks * BLOCK];
    for (j, o) in w.outputs.clone().enumerate() {
        unpack(
            &matrix.codes[o * row_bytes..(o + 1) * row_bytes],
            &mut flips,
        );
        let flips = &flips[..cols];
        for (i, t) in x.rows.clone().enumerate() {
            let d0 = dot(&source.q0[t * cols..(t + 1) * cols], flips);
            let d1 = match precision {
                Precision::I8x1 => 0,
                Precision::I8x2 => dot(&source.q1[t * cols..(t + 1) * cols], flips),
            };
            let value = output(precision, d0, d1, matrix.scale[o], source.scales[t]);
            if let Some(cell) = y.row_mut(i).and_then(|row| row.get_mut(j)) {
                *cell = value;
            }
        }
    }
}

/// The exact dot product of a component with the codes whose flips are `flips`, a block of 128 at a time.
#[inline]
fn dot(q: &[i8], flips: &[i8]) -> i32 {
    let (q_blocks, q_rest) = q.as_chunks::<BLOCK>();
    let (f_blocks, f_rest) = flips.as_chunks::<BLOCK>();
    let whole: i32 = q_blocks
        .iter()
        .zip(f_blocks)
        .map(|(q, f)| i32::from(block_dot(q, f)))
        .sum();
    whole + i32::from(block_dot(q_rest, f_rest))
}

/// The dot product of at most 128 values with their codes, in 16-bit arithmetic: it cannot leave
/// `-16256..=16256`, so the wrapping additions never wrap (they only spare a debug build its overflow checks).
#[inline]
fn block_dot(q: &[i8], flips: &[i8]) -> i16 {
    q.iter()
        .zip(flips)
        .map(|(&q, &f)| i16::from((q ^ f).wrapping_sub(f)))
        .fold(0, i16::wrapping_add)
}

/// One output's codes, in the matrix's layout, as a byte per input in input order (padding included): `0` where the
/// code is `+1` and `-1` where it is `-1`.
fn unpack(codes: &[u8], flips: &mut [i8]) {
    let (blocks, _) = codes.as_chunks::<BLOCK_BYTES>();
    let (targets, _) = flips.as_chunks_mut::<BLOCK>();
    for (block, target) in blocks.iter().zip(targets) {
        for (s, flips) in target.as_chunks_mut::<16>().0.iter_mut().enumerate() {
            let bit = 1_u8 << s;
            for (flip, &byte) in flips.iter_mut().zip(block) {
                *flip = if byte & bit != 0 { 0 } else { -1 };
            }
        }
    }
}
