//! The NEON tier of the float products: each vector lane is a different output's chain, never a part of one chain.
//! Same pattern as `math/neon.rs`.
//!
//! The dense product works on tiles of up to [`ROWS`] rows of `A` by 16 columns of `B` (four vectors): each `B`
//! vector loaded feeds every row's chain, and four values of each `A` row are loaded at once and used lane by lane
//! (`FMLA` by element), so a tile of 24 independent chains keeps every fused multiply-add pipe busy. Narrower tiles
//! (8 and 4 columns, fewer rows) take the edges; the last one to three columns are a 4-column tile whose spare lanes
//! multiply zeros and are not stored. Every lane computes `fma(b, a, acc)` exactly as the scalar reference does, so
//! the bits are the same.
//!
//! `matvec` reads a packed matrix one strip of 32 columns at a time, its rows contiguous, with `k` outside: eight
//! accumulators of one chain, or sixteen of two (even and odd). A strip held in binary16 is widened exactly as it is
//! loaded. Every lane computes `fma(w, x, acc)` as the scalar reference does.
#![allow(unsafe_code)]

use core::arch::aarch64::{
    float32x4_t, vaddq_f32, vcvt_f32_f16, vcvt_high_f32_f16, vdupq_n_f32, vfmaq_f32,
    vfmaq_laneq_f32, vget_low_f16, vld1q_f32, vld1q_u16, vreinterpretq_f16_u16, vst1q_f32,
};

use core::ops::Range;

use super::{BLOCK, Chains, STRIP};
use crate::{Matrix, MatrixMut};

/// The most rows of `A` in one tile: 6 rows by 4 vectors is 24 accumulators, which with the 6 vectors of `A` and
/// one of `B` fits the 32 vector registers.
const ROWS: usize = 6;

/// The dense product of part 2, 5.1.
pub(super) fn dense(a: Matrix<'_>, b: Matrix<'_>, bias: Option<&[f32]>, c: MatrixMut<'_>) {
    // SAFETY: NEON is part of every AArch64 target, which is the only one this module is built for.
    unsafe { dense_neon(a, b, bias, c) }
}

/// Four values from `values[at..]`.
#[inline]
#[target_feature(enable = "neon")]
fn load(values: &[f32], at: usize) -> float32x4_t {
    let four = &values[at..at + 4];
    // SAFETY: `four` is exactly four `f32`s, which is what the load reads.
    unsafe { vld1q_f32(four.as_ptr()) }
}

/// Four values into `values[at..]`.
#[inline]
#[target_feature(enable = "neon")]
fn store(values: &mut [f32], at: usize, vector: float32x4_t) {
    let four = &mut values[at..at + 4];
    // SAFETY: `four` is exactly four `f32`s, which is what the store writes.
    unsafe { vst1q_f32(four.as_mut_ptr(), vector) }
}

/// One step of the reduction for a tile: `acc[r][v] = fma(b[4v ..], A[r][k], acc[r][v])`, where `b` is the
/// packed row `k` of the strip and `A[r][k]` is lane `L` of `a[r]`.
#[inline]
#[target_feature(enable = "neon")]
fn step<const R: usize, const V: usize, const L: i32>(
    acc: &mut [[float32x4_t; V]; R],
    a: &[float32x4_t; R],
    b: &[f32],
) {
    // Each `B` vector is loaded once and used by every row before the next is loaded.
    for (v, b) in b.as_chunks::<4>().0.iter().take(V).enumerate() {
        let b = load(b, 0);
        for (acc, &a) in acc.iter_mut().zip(a) {
            acc[v] = vfmaq_laneq_f32::<L>(acc[v], b, a);
        }
    }
}

/// One block's chains for a tile of `R` rows by `4 V` columns. `packed` holds the block's rows of the strip of `B`,
/// `4 V` values each, and `k0` is where the block starts in each row of `A`.
#[inline]
#[target_feature(enable = "neon")]
fn tile<const R: usize, const V: usize>(
    a_rows: &[&[f32]; R],
    packed: &[f32],
    k0: usize,
) -> [[float32x4_t; V]; R] {
    let width = 4 * V;
    let mut acc = [[vdupq_n_f32(0.0); V]; R];
    let mut fours = packed.chunks_exact(4 * width);
    let mut k = k0;
    for b4 in &mut fours {
        let a: [float32x4_t; R] = core::array::from_fn(|r| load(a_rows[r], k));
        step::<R, V, 0>(&mut acc, &a, &b4[..width]);
        step::<R, V, 1>(&mut acc, &a, &b4[width..2 * width]);
        step::<R, V, 2>(&mut acc, &a, &b4[2 * width..3 * width]);
        step::<R, V, 3>(&mut acc, &a, &b4[3 * width..]);
        k += 4;
    }
    for b in fours.remainder().chunks_exact(width) {
        let a: [float32x4_t; R] = core::array::from_fn(|r| vdupq_n_f32(a_rows[r][k]));
        step::<R, V, 0>(&mut acc, &a, b);
        k += 1;
    }
    acc
}

/// The first `count` values of a vector from `values[at..]`, the rest `+0`.
#[inline]
#[target_feature(enable = "neon")]
fn load_part(values: &[f32], at: usize, count: usize) -> float32x4_t {
    let mut four = [0.0f32; 4];
    four[..count].copy_from_slice(&values[at..at + count]);
    load(&four, 0)
}

/// The first `count` lanes of `vector` into `values[at..]`.
#[inline]
#[target_feature(enable = "neon")]
fn store_part(values: &mut [f32], at: usize, count: usize, vector: float32x4_t) {
    let mut four = [0.0f32; 4];
    store(&mut four, 0, vector);
    values[at..at + count].copy_from_slice(&four[..count]);
}

/// What one block does to a strip of `C`: where it starts in `A`'s rows and `C`'s columns, how many of the strip's
/// columns exist (fewer than its width only for the last one to three columns of `C`), the bias, and whether it is
/// the first block (`acc + bias`) or a later one (`(acc + 0) + C`).
#[derive(Clone, Copy)]
struct Block<'a> {
    k0: usize,
    n0: usize,
    columns: usize,
    bias: Option<&'a [f32]>,
    first: bool,
}

/// Computes and stores one block of a tile of `R` rows from `m0` by `4 V` columns.
#[inline]
#[target_feature(enable = "neon")]
fn tile_into<const R: usize, const V: usize>(
    a: Matrix<'_>,
    packed: &[f32],
    block: Block<'_>,
    c: &mut MatrixMut<'_>,
    m0: usize,
) {
    let a_rows: [&[f32]; R] = core::array::from_fn(|r| a.row(m0 + r).unwrap_or_default());
    let acc = tile::<R, V>(&a_rows, packed, block.k0);
    store_tile(&acc, block, c, m0);
}

/// One block of a single row of `A` by `4 V` columns, `B` read where it is: with one row nothing would reuse a packed
/// strip, so packing would cost as much as the product. `A[0][k]` fills every lane, so each lane's multiply-add is
/// the one the packed tile does by element.
#[inline]
#[target_feature(enable = "neon")]
fn row_into<const V: usize>(
    a_row: &[f32],
    b: Matrix<'_>,
    ks: Range<usize>,
    block: Block<'_>,
    c: &mut MatrixMut<'_>,
) {
    let mut acc = [[vdupq_n_f32(0.0); V]; 1];
    for k in ks {
        let (Some(&a_k), Some(b_row)) = (
            a_row.get(k),
            b.row(k).and_then(|row| row.get(block.n0..block.n0 + 4 * V)),
        ) else {
            return;
        };
        step::<1, V, 0>(&mut acc, &[vdupq_n_f32(a_k)], b_row);
    }
    store_tile(&acc, block, c, 0);
}

/// Stores one block's sums for a tile of `R` rows from `m0`: `acc + bias` (or `acc + 0`) for the first block,
/// `(acc + 0) + C` for a later one, only for the strip's columns that exist.
#[inline]
#[target_feature(enable = "neon")]
fn store_tile<const R: usize, const V: usize>(
    acc: &[[float32x4_t; V]; R],
    block: Block<'_>,
    c: &mut MatrixMut<'_>,
    m0: usize,
) {
    let zero = vdupq_n_f32(0.0);
    for (r, acc) in acc.iter().enumerate() {
        let Some(c_row) = c.row_mut(m0 + r) else {
            return;
        };
        for (v, &acc) in acc.iter().enumerate() {
            let at = block.n0 + 4 * v;
            let count = block.columns.saturating_sub(4 * v).min(4);
            if count == 4 {
                let sum = match (block.first, block.bias) {
                    (true, Some(bias)) => vaddq_f32(acc, load(bias, at)),
                    (true, None) => vaddq_f32(acc, zero),
                    (false, _) => vaddq_f32(vaddq_f32(acc, zero), load(c_row, at)),
                };
                store(c_row, at, sum);
            } else if count > 0 {
                // The lanes past the last column hold chains of the zeros `pack` put there, and are not stored.
                let sum = match (block.first, block.bias) {
                    (true, Some(bias)) => vaddq_f32(acc, load_part(bias, at, count)),
                    (true, None) => vaddq_f32(acc, zero),
                    (false, _) => vaddq_f32(vaddq_f32(acc, zero), load_part(c_row, at, count)),
                };
                store_part(c_row, at, count, sum);
            }
        }
    }
}

/// One block of every row for a strip of `4 V` columns, in tiles of [`ROWS`] rows and one of the rest.
#[inline]
#[target_feature(enable = "neon")]
fn strip<const V: usize>(a: Matrix<'_>, packed: &[f32], block: Block<'_>, c: &mut MatrixMut<'_>) {
    let m = a.rows();
    let mut m0 = 0;
    while m0 + ROWS <= m {
        tile_into::<ROWS, V>(a, packed, block, c, m0);
        m0 += ROWS;
    }
    match m - m0 {
        5 => tile_into::<5, V>(a, packed, block, c, m0),
        4 => tile_into::<4, V>(a, packed, block, c, m0),
        3 => tile_into::<3, V>(a, packed, block, c, m0),
        2 => tile_into::<2, V>(a, packed, block, c, m0),
        1 => tile_into::<1, V>(a, packed, block, c, m0),
        _ => {}
    }
}

/// Copies rows `ks` of the block's columns of `b` into `packed`, `width` values a row (zeros after the last column),
/// so a tile reads its strip of `B` from one contiguous run instead of one cache line per row of a wide matrix.
/// Copying changes no bit.
fn pack(b: Matrix<'_>, ks: Range<usize>, block: Block<'_>, width: usize, packed: &mut Vec<f32>) {
    packed.clear();
    for k in ks {
        if let Some(columns) = b
            .row(k)
            .and_then(|row| row.get(block.n0..block.n0 + block.columns))
        {
            packed.extend_from_slice(columns);
            packed.resize(packed.len() + width - block.columns, 0.0);
        }
    }
}

#[target_feature(enable = "neon")]
fn dense_neon(a: Matrix<'_>, b: Matrix<'_>, bias: Option<&[f32]>, mut c: MatrixMut<'_>) {
    let (k, n) = (a.cols(), b.cols());
    let mut packed = Vec::new();
    // With `K = 0` there is still one (empty) block, so `C = +0 + bias` is written.
    let mut k0 = 0;
    loop {
        let k1 = (k0 + BLOCK).min(k);
        let first = k0 == 0;
        let mut n0 = 0;
        if let (1, Some(a_row)) = (a.rows(), a.row(0)) {
            // One row (attention's position scores): strips of 64 columns, sixteen chains in flight, then 16, 8 and
            // 4, straight from `B`; the last one to three columns are left to the packed code below.
            while n - n0 >= 4 {
                let width = match n - n0 {
                    64.. => 64,
                    16..=63 => 16,
                    8..=15 => 8,
                    _ => 4,
                };
                let block = Block {
                    k0,
                    n0,
                    columns: width,
                    bias,
                    first,
                };
                match width {
                    64 => row_into::<16>(a_row, b, k0..k1, block, &mut c),
                    16 => row_into::<4>(a_row, b, k0..k1, block, &mut c),
                    8 => row_into::<2>(a_row, b, k0..k1, block, &mut c),
                    _ => row_into::<1>(a_row, b, k0..k1, block, &mut c),
                }
                n0 += width;
            }
        }
        // Strips of 16 columns, then one of 8, one of 4 and one of the last one to three, each the widest that fits.
        while n0 < n {
            let (width, columns) = match n - n0 {
                16.. => (16, 16),
                8..=15 => (8, 8),
                4..=7 => (4, 4),
                rest => (4, rest),
            };
            let block = Block {
                k0,
                n0,
                columns,
                bias,
                first,
            };
            pack(b, k0..k1, block, width, &mut packed);
            match width {
                16 => strip::<4>(a, &packed, block, &mut c),
                8 => strip::<2>(a, &packed, block, &mut c),
                _ => strip::<1>(a, &packed, block, &mut c),
            }
            n0 += block.columns;
        }
        if k1 >= k {
            return;
        }
        k0 = k1;
    }
}

/// The vectors of one packed row: [`STRIP`] values as eight vectors of four.
type Row = [float32x4_t; STRIP / 4];

/// A row held in `f32`.
#[inline]
#[target_feature(enable = "neon")]
fn single(row: &[f32; STRIP]) -> Row {
    let (fours, _) = row.as_chunks::<4>();
    core::array::from_fn(|v| load(&fours[v], 0))
}

/// A row held in binary16, each value widened exactly (`FCVTL`, part 3, 8.4 and 8.5).
#[inline]
#[target_feature(enable = "neon")]
fn half(row: &[u16; STRIP]) -> Row {
    let (eights, _) = row.as_chunks::<8>();
    let mut vectors = [vdupq_n_f32(0.0); STRIP / 4];
    for (pair, eight) in vectors.as_chunks_mut::<2>().0.iter_mut().zip(eights) {
        // SAFETY: `eight` is exactly eight `u16`s, which is what the load reads.
        let bits = unsafe { vld1q_u16(eight.as_ptr()) };
        let halves = vreinterpretq_f16_u16(bits);
        *pair = [
            vcvt_f32_f16(vget_low_f16(halves)),
            vcvt_high_f32_f16(halves),
        ];
    }
    vectors
}

/// The decoder's chain products of part 3, 8.1, on a packed matrix held in `f32`.
pub(super) fn matvec(chains: Chains, rows: &[[f32; STRIP]], x: &[f32], out: &mut [f32]) {
    // SAFETY: NEON is part of every AArch64 target, which is the only one this module is built for.
    unsafe { strips_single(chains, rows, x, out) }
}

/// [`matvec`] on a packed matrix held in binary16.
pub(super) fn matvec_half(chains: Chains, rows: &[[u16; STRIP]], x: &[f32], out: &mut [f32]) {
    // SAFETY: NEON is part of every AArch64 target, which is the only one this module is built for.
    unsafe { strips_half(chains, rows, x, out) }
}

#[target_feature(enable = "neon")]
fn strips_single(chains: Chains, rows: &[[f32; STRIP]], x: &[f32], out: &mut [f32]) {
    strips(chains, rows, x, out, |row| single(row));
}

#[target_feature(enable = "neon")]
fn strips_half(chains: Chains, rows: &[[u16; STRIP]], x: &[f32], out: &mut [f32]) {
    strips(chains, rows, x, out, |row| half(row));
}

/// Each strip's [`STRIP`] outputs at once: one vector of four outputs per chain, `k` outside. With two chains that is
/// sixteen accumulators and the two rows' sixteen vectors, the whole register file.
#[inline]
#[target_feature(enable = "neon")]
fn strips<T>(
    chains: Chains,
    rows: &[[T; STRIP]],
    x: &[f32],
    out: &mut [f32],
    load_row: impl Fn(&[T; STRIP]) -> Row,
) {
    let k = x.len();
    for (strip, out) in out.chunks_mut(STRIP).enumerate() {
        let strip = rows.get(strip * k..(strip + 1) * k).unwrap_or_default();
        let sums = match chains {
            Chains::One => {
                let mut acc = [vdupq_n_f32(0.0); STRIP / 4];
                for (row, &xk) in strip.iter().zip(x) {
                    let (w, xk) = (load_row(row), vdupq_n_f32(xk));
                    for (acc, w) in acc.iter_mut().zip(w) {
                        *acc = vfmaq_f32(*acc, w, xk);
                    }
                }
                acc
            }
            Chains::Two => {
                let mut even = [vdupq_n_f32(0.0); STRIP / 4];
                let mut odd = [vdupq_n_f32(0.0); STRIP / 4];
                let (pairs, last) = strip.as_chunks::<2>();
                let (x_pairs, x_last) = x.as_chunks::<2>();
                for ([row_even, row_odd], [x_even, x_odd]) in pairs.iter().zip(x_pairs) {
                    let (w_even, x_even) = (load_row(row_even), vdupq_n_f32(*x_even));
                    let (w_odd, x_odd) = (load_row(row_odd), vdupq_n_f32(*x_odd));
                    for v in 0..STRIP / 4 {
                        even[v] = vfmaq_f32(even[v], w_even[v], x_even);
                        odd[v] = vfmaq_f32(odd[v], w_odd[v], x_odd);
                    }
                }
                // For odd `K` the last index is even.
                if let (Some(row), Some(&xk)) = (last.first(), x_last.first()) {
                    let (w, xk) = (load_row(row), vdupq_n_f32(xk));
                    for (even, w) in even.iter_mut().zip(w) {
                        *even = vfmaq_f32(*even, w, xk);
                    }
                }
                core::array::from_fn(|v| vaddq_f32(even[v], odd[v]))
            }
        };
        if out.len() == STRIP {
            for (v, sum) in sums.into_iter().enumerate() {
                store(out, 4 * v, sum);
            }
        } else {
            // The last strip's padding lanes are chains of the zeros `PackedMatrix::new` put there: not stored.
            let mut all = [0.0f32; STRIP];
            for (v, sum) in sums.into_iter().enumerate() {
                store(&mut all, 4 * v, sum);
            }
            out.copy_from_slice(&all[..out.len()]);
        }
    }
}
