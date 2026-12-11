//! Float matrix products, each output element one fixed chain of fused multiply-adds.
//!
//! Both kernels take the right-hand matrix `k`-major (`[K][N]`: row `k` holds every output column's weight for
//! input `k`), so a vector holds several *outputs* of one step of their chains. That is the only way to vectorise
//! them without changing a bit: a chain is never split across lanes or threads (part 1, section 5; part 2, 5.1;
//! part 3, 8.1). [`matvec`]'s matrix is packed once into a [`PackedMatrix`], because the decoder multiplies by the
//! same few matrices hundreds of times a chunk and the time goes in reading them.

mod scalar;

#[cfg(target_arch = "aarch64")]
mod neon;

use core::fmt;

use crate::math::widen_f16;
use crate::tier::Kind;
use crate::{Matrix, MatrixMut, ShapeError, Tier};

/// The length of one block of the dense product's reduction (part 2, 5.1).
pub const BLOCK: usize = 512;

/// `C[m][n] = DG(row m of A, column n of B, bias[n])`, the dense product of part 2, section 5.1 (part 1, section 5
/// is the same rule): `K` is cut into blocks of [`BLOCK`]; each block's sum is one fused chain from `+0` in
/// increasing `k`; the first block's sum is added to `bias[n]` (or `+0` without a bias), and each later block's
/// sum, plus `+0`, is added to what is stored.
///
/// `a` is `[M][K]`, `b` is `[K][N]` (`k`-major), `bias` has `N` values, `c` is `[M][N]`. Used by the front end's
/// DFT and mel products, the subsampling's pointwise convolutions and output, and attention.
pub fn dense(
    tier: Tier,
    a: Matrix<'_>,
    b: Matrix<'_>,
    bias: Option<&[f32]>,
    c: MatrixMut<'_>,
) -> Result<(), ShapeError> {
    if a.cols() != b.rows() || c.rows() != a.rows() || c.cols() != b.cols() {
        return Err(ShapeError {
            what: "dense: A is [M][K], B is [K][N] and C is [M][N]",
        });
    }
    if bias.is_some_and(|bias| bias.len() != b.cols()) {
        return Err(ShapeError {
            what: "dense: the bias has N values",
        });
    }
    match tier.kind() {
        Kind::Scalar => scalar::dense(a, b, bias, c),
        #[cfg(target_arch = "aarch64")]
        Kind::Neon => neon::dense(a, b, bias, c),
    }
    Ok(())
}

/// How many fused chains one output of [`matvec`] is summed in (part 3, 8.1).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Chains {
    /// `dot1`: one chain over `k = 0, 1, 2, ...` from `+0`.
    One,
    /// `dot2`: the even `k` in one chain and the odd `k` in another, each from `+0` and in increasing `k`, then
    /// the even sum plus the odd sum. For odd `K` the last index is even and goes to the even chain.
    Two,
}

/// The width of a strip of a [`PackedMatrix`]: the columns one pass of [`matvec`] keeps in registers.
const STRIP: usize = 32;

/// Whether a matrix whose values are all binary16 values is held in binary16. Only on AArch64: there the widening is
/// one instruction per four values and the product is bound by the bytes it reads, so halving them pays; the scalar
/// code that ships on x86-64 is bound by its software fused multiply-add instead, and would only pay for widening.
const NARROW: bool = cfg!(target_arch = "aarch64");

/// A `[K][N]` matrix (`k`-major, row `k` holding input `k`'s weight for every output) packed once for [`matvec`],
/// which multiplies by it many times: the decoder's weights are packed when the model loads.
///
/// Packing copies values and changes none, and it changes no product's order, so [`matvec`] gives on every tier the
/// bits the chains of part 3, 8.1 give on the matrix it was made from. How it is laid out is this module's own
/// business, with one consequence a caller can see: on AArch64 a matrix whose every value is finite and exactly a
/// binary16 value is held in two bytes a value, and each is widened exactly before its multiply-add (part 3, 2.3 and
/// 8.5). Any other matrix, and every matrix on other targets, is held in four.
#[derive(Clone)]
pub struct PackedMatrix {
    rows: usize,
    cols: usize,
    /// Strips of [`STRIP`] columns, the last padded with `+0`; strip `s` is rows `s K .. (s + 1) K`, one per `k`.
    values: Packed,
}

/// The values of a [`PackedMatrix`].
#[derive(Clone)]
enum Packed {
    Single(Vec<[f32; STRIP]>),
    Half(Vec<[u16; STRIP]>),
}

impl PackedMatrix {
    /// `w` packed: the same `rows() x cols()` values, contiguous or strided.
    pub fn new(w: Matrix<'_>) -> PackedMatrix {
        let (rows, cols) = (w.rows(), w.cols());
        let strip_row = |strip: usize, k: usize| {
            let mut values = [0.0f32; STRIP];
            let n0 = strip * STRIP;
            let width = (cols - n0).min(STRIP);
            if let Some(row) = w.row(k).and_then(|row| row.get(n0..n0 + width)) {
                values[..width].copy_from_slice(row);
            }
            values
        };
        let single: Vec<[f32; STRIP]> = (0..cols.div_ceil(STRIP))
            .flat_map(|strip| (0..rows).map(move |k| strip_row(strip, k)))
            .collect();
        let values = match NARROW.then(|| narrow(&single)).flatten() {
            Some(half) => Packed::Half(half),
            None => Packed::Single(single),
        };
        PackedMatrix { rows, cols, values }
    }

    /// `K`, the length of the vector it multiplies.
    pub fn rows(&self) -> usize {
        self.rows
    }

    /// `N`, the length of the product.
    pub fn cols(&self) -> usize {
        self.cols
    }
}

impl fmt::Debug for PackedMatrix {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PackedMatrix")
            .field("rows", &self.rows)
            .field("cols", &self.cols)
            .field(
                "storage",
                &match self.values {
                    Packed::Single(_) => "f32",
                    Packed::Half(_) => "binary16",
                },
            )
            .finish()
    }
}

/// Every value as binary16 bits, or `None` if one is not finite or not exactly a binary16 value.
fn narrow(rows: &[[f32; STRIP]]) -> Option<Vec<[u16; STRIP]>> {
    rows.iter()
        .map(|row| {
            let mut half = [0u16; STRIP];
            for (half, &value) in half.iter_mut().zip(row) {
                *half = half_of(value)?;
            }
            Some(half)
        })
        .collect()
}

/// `value`'s binary16 bits, when it is finite and [`widen_f16`] gives back exactly its bits.
fn half_of(value: f32) -> Option<u16> {
    if !value.is_finite() {
        return None;
    }
    // For a binary16 value, the magnitude times 2^-112 is exact, and its f32 bits are the binary16 bits shifted up
    // by 13: binary16's exponent bias is 112 less than f32's, and both formats' subnormals line up. For any other
    // value the candidate is wrong and the check below refuses it.
    const TWO_TO_MINUS_112: f32 = f32::from_bits((127 - 112) << 23);
    let magnitude = (value.abs() * TWO_TO_MINUS_112).to_bits() >> 13;
    let sign = (value.to_bits() >> 16) & 0x8000;
    let half = u16::try_from(magnitude | sign).ok()?;
    (widen_f16(half).to_bits() == value.to_bits()).then_some(half)
}

/// `out[n] = dot(column n of W, x)` with the given chains and nothing added: the decoder's products (part 3, 8.1).
/// The caller adds the bias, or the precomputed table, with one rounded addition.
///
/// `x` has `w.rows()` values and `out` has `w.cols()`.
pub fn matvec(
    tier: Tier,
    chains: Chains,
    w: &PackedMatrix,
    x: &[f32],
    out: &mut [f32],
) -> Result<(), ShapeError> {
    if x.len() != w.rows || out.len() != w.cols {
        return Err(ShapeError {
            what: "matvec: W is [K][N], x has K values and out has N",
        });
    }
    match (tier.kind(), &w.values) {
        (Kind::Scalar, Packed::Single(rows)) => scalar::matvec(chains, rows, x, out),
        (Kind::Scalar, Packed::Half(rows)) => scalar::matvec_half(chains, rows, x, out),
        #[cfg(target_arch = "aarch64")]
        (Kind::Neon, Packed::Single(rows)) => neon::matvec(chains, rows, x, out),
        #[cfg(target_arch = "aarch64")]
        (Kind::Neon, Packed::Half(rows)) => neon::matvec_half(chains, rows, x, out),
    }
    Ok(())
}
