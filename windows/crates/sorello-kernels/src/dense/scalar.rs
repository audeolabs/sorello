//! The scalar reference of the float products. Shapes are checked by the caller.
//!
//! Each output's chain is the specification's, literally. The code is register-blocked so the compiler may
//! vectorise it without changing a bit: [`COLUMNS`] output columns at a time for `dense`, a packed strip's
//! [`STRIP`] for `matvec`, each with its own accumulator, `k` outside, so a vector lane is always one column's chain
//! and the columns' chains interleave.

use super::{BLOCK, Chains, STRIP};
use crate::math::fma;
use crate::{Matrix, MatrixMut};

/// How many output columns are computed together, one accumulator each.
const COLUMNS: usize = 16;

/// The dense product of part 2, 5.1.
///
/// Loop order: blocks of `K` outermost, so each block's `C = acc + bias` (first) or `C = (acc + 0) + C` (later)
/// happens in block order for every element; then strips of columns, so a strip of `B` stays in cache for every row.
pub(super) fn dense(a: Matrix<'_>, b: Matrix<'_>, bias: Option<&[f32]>, mut c: MatrixMut<'_>) {
    let (m, k, n) = (a.rows(), a.cols(), b.cols());
    // With `K = 0` there is still one (empty) block, so `C = +0 + bias` is written.
    let mut start = 0;
    loop {
        let end = (start + BLOCK).min(k);
        let mut n0 = 0;
        while n0 < n {
            let width = COLUMNS.min(n - n0);
            for row in 0..m {
                let a_row = a.row(row).unwrap_or_default();
                let mut acc = [0.0f32; COLUMNS];
                if width == COLUMNS {
                    chain_strip(&mut acc, a_row, b, start..end, n0);
                } else {
                    chain_tail(&mut acc[..width], a_row, b, start..end, n0);
                }
                let Some(c_row) = c.row_mut(row) else { return };
                let c_strip = &mut c_row[n0..n0 + width];
                let bias_strip = bias.map(|bias| &bias[n0..n0 + width]);
                finish(c_strip, &acc[..width], bias_strip, start == 0);
            }
            n0 += width;
        }
        if end >= k {
            return;
        }
        start = end;
    }
}

/// `acc[j] = fma(B[k][n0 + j], a[k], acc[j])` for `k` in `ks`, for a whole strip of [`COLUMNS`]: fixed sizes, so
/// the compiler keeps the accumulators in registers.
#[inline]
fn chain_strip(
    acc: &mut [f32; COLUMNS],
    a_row: &[f32],
    b: Matrix<'_>,
    ks: std::ops::Range<usize>,
    n0: usize,
) {
    for k in ks {
        let ak = a_row[k];
        let Some(b_strip) = b
            .row(k)
            .and_then(|row| row.get(n0..n0 + COLUMNS))
            .and_then(|strip| <&[f32; COLUMNS]>::try_from(strip).ok())
        else {
            return;
        };
        for (acc, &bk) in acc.iter_mut().zip(b_strip) {
            *acc = fma(bk, ak, *acc);
        }
    }
}

/// [`chain_strip`] for the last, narrower strip.
fn chain_tail(
    acc: &mut [f32],
    a_row: &[f32],
    b: Matrix<'_>,
    ks: std::ops::Range<usize>,
    n0: usize,
) {
    for k in ks {
        let ak = a_row[k];
        let Some(b_strip) = b.row(k).and_then(|row| row.get(n0..n0 + acc.len())) else {
            return;
        };
        for (acc, &bk) in acc.iter_mut().zip(b_strip) {
            *acc = fma(bk, ak, *acc);
        }
    }
}

/// Stores one block's sums: `acc + bias` (or `acc + 0`) for the first block, `(acc + 0) + C` for a later one.
#[inline]
fn finish(c: &mut [f32], acc: &[f32], bias: Option<&[f32]>, first: bool) {
    match (first, bias) {
        (true, Some(bias)) => {
            for ((c, &acc), &bias) in c.iter_mut().zip(acc).zip(bias) {
                *c = acc + bias;
            }
        }
        (true, None) => {
            for (c, &acc) in c.iter_mut().zip(acc) {
                *c = acc + 0.0;
            }
        }
        (false, _) => {
            for (c, &acc) in c.iter_mut().zip(acc) {
                let stored = *c;
                *c = (acc + 0.0) + stored;
            }
        }
    }
}

/// The decoder's chain products of part 3, 8.1, on a packed matrix held in `f32`: `rows` is its strips, `x.len()`
/// rows each.
pub(super) fn matvec(chains: Chains, rows: &[[f32; STRIP]], x: &[f32], out: &mut [f32]) {
    strips(chains, rows, x, out, |value| value);
}

/// [`matvec`] on a packed matrix held in binary16, every value finite.
pub(super) fn matvec_half(chains: Chains, rows: &[[u16; STRIP]], x: &[f32], out: &mut [f32]) {
    strips(chains, rows, x, out, widen_finite);
}

/// A finite binary16 value as `f32`, exactly, without a branch, so the loop it is in can still be vectorised: its
/// magnitude bits shifted into `f32`'s place are the value times 2^-112, subnormals included (part 3, 8.5), and
/// multiplying by 2^112 is exact. Gives the bits [`crate::math::widen_f16`] gives on every finite input.
#[inline]
fn widen_finite(half: u16) -> f32 {
    const TWO_TO_112: f32 = f32::from_bits((127 + 112) << 23);
    let magnitude = f32::from_bits(u32::from(half & 0x7fff) << 13) * TWO_TO_112;
    f32::from_bits(magnitude.to_bits() | (u32::from(half & 0x8000) << 16))
}

/// Each strip's [`STRIP`] outputs at once: one accumulator per output and chain, `k` outside, so a vector lane is
/// always one output's chain. Each row is widened whole before its multiply-adds, which keeps both loops simple
/// enough for the compiler to vectorise.
#[inline]
fn strips<T: Copy>(
    chains: Chains,
    rows: &[[T; STRIP]],
    x: &[f32],
    out: &mut [f32],
    widen: impl Fn(T) -> f32,
) {
    let k = x.len();
    let row_of = |row: &[T; STRIP]| -> [f32; STRIP] { row.map(&widen) };
    for (strip, out) in out.chunks_mut(STRIP).enumerate() {
        let strip = rows.get(strip * k..(strip + 1) * k).unwrap_or_default();
        let sums = match chains {
            Chains::One => {
                let mut acc = [0.0f32; STRIP];
                for (row, &xk) in strip.iter().zip(x) {
                    chain(&mut acc, &row_of(row), xk);
                }
                acc
            }
            Chains::Two => {
                let mut even = [0.0f32; STRIP];
                let mut odd = [0.0f32; STRIP];
                let (pairs, last) = strip.as_chunks::<2>();
                let (x_pairs, x_last) = x.as_chunks::<2>();
                for ([row_even, row_odd], [x_even, x_odd]) in pairs.iter().zip(x_pairs) {
                    chain(&mut even, &row_of(row_even), *x_even);
                    chain(&mut odd, &row_of(row_odd), *x_odd);
                }
                // For odd `K` the last index is even.
                if let (Some(row), Some(&xk)) = (last.first(), x_last.first()) {
                    chain(&mut even, &row_of(row), xk);
                }
                for (even, odd) in even.iter_mut().zip(odd) {
                    *even += odd;
                }
                even
            }
        };
        out.copy_from_slice(&sums[..out.len()]);
    }
}

/// One step of a strip's chains: `acc[j] = fma(w[j], x, acc[j])`.
#[inline]
fn chain(acc: &mut [f32; STRIP], w: &[f32; STRIP], x: f32) {
    for (acc, &w) in acc.iter_mut().zip(w) {
        *acc = fma(w, x, *acc);
    }
}
