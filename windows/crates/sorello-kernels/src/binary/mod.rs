//! The 1-bit projections: activations quantised to 8-bit components, multiplied by ±1 weight codes in exact integer
//! arithmetic, and converted back to `f32` (part 2, section 4, and its `I8x1` section).
//!
//! Only the conversions to and from `f32` round, in a fixed order; the integer dot products are exact, so any
//! instruction, order or grouping may compute them.

mod scalar;

#[cfg(target_arch = "aarch64")]
mod neon;

use std::fmt;
use std::ops::Range;

use crate::tier::Kind;
use crate::{Matrix, MatrixMut, ShapeError, Split, Tier};

/// How many 8-bit components an activation row is quantised into (ruling E13). A value the caller passes in, like
/// the tier; both are proved against the reference engine.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Precision {
    /// One component per row: the rounding Kea-B 0.1 was trained with, and half the integer work.
    I8x1,
    /// Two components per row, the second with a fixed step of `s / 254`: the reference engine's default.
    I8x2,
}

impl Precision {
    /// How many components a row has: 1 or 2.
    pub fn components(self) -> usize {
        match self {
            Precision::I8x1 => 1,
            Precision::I8x2 => 2,
        }
    }
}

/// A 1-bit weight matrix of `rows` outputs by `cols` inputs: bit `j mod 8` (least significant first) of byte
/// `r * cols / 8 + j / 8` is the code of output `r`, input `j`, set meaning `+1` and clear `-1`; and one `f32`
/// scale per output (part 1, 2.4; part 2, 2.2). The weight is `scale[r] * code`, but the scale is applied to the
/// integer product, never to the codes.
///
/// The matrix is given the export's bytes and keeps the same codes in one private layout of its own (blocks
/// of 128 inputs, below), derived here, once, when the matrix is made, and read by every tier: the same number of bytes
/// whenever `cols` is a multiple of 128, as every Kea-B projection's is.
#[derive(Clone)]
pub struct BinaryMatrix {
    rows: usize,
    cols: usize,
    /// Blocks of [`BLOCK`] inputs per output, the last padded with clear bits.
    blocks: usize,
    /// `rows * blocks * BLOCK_BYTES` bytes: output `r`'s block `b` is the 16 bytes at `(r * blocks + b) * 16`, and
    /// bit `s` of its byte `j` is the code of input `128 b + 16 s + j` (set meaning `+1`).
    codes: Vec<u8>,
    scale: Vec<f32>,
}

/// Inputs per block of the codes' layout. Bit `s` of byte `j` of a block holds input `16 s + j`, so the 16 codes of
/// inputs `16 s .. 16 s + 16`, the width of one vector of bytes, are bit `s` of each of the 16 bytes: one test
/// against a constant gives them all as lane masks, with no shuffle.
const BLOCK: usize = 128;

/// Bytes per block of codes.
const BLOCK_BYTES: usize = BLOCK / 8;

/// The export's code bytes (`rows` rows of `cols / 8` bytes, least significant bit first) in the matrix's layout.
fn interleave(rows: usize, cols: usize, codes: &[u8]) -> Vec<u8> {
    let row_bytes = cols / 8;
    let blocks = cols.div_ceil(BLOCK);
    let mut out = vec![0; rows * blocks * BLOCK_BYTES];
    for (source, target) in codes
        .chunks_exact(row_bytes)
        .zip(out.chunks_exact_mut(blocks * BLOCK_BYTES))
    {
        for (block, target) in source
            .chunks(BLOCK_BYTES)
            .zip(target.as_chunks_mut::<BLOCK_BYTES>().0)
        {
            let mut padded = [0u8; BLOCK_BYTES];
            padded[..block.len()].copy_from_slice(block);
            // Input `16 s + 8 h + t` is bit `t` of source byte `2 s + h` and must become bit `s` of byte `8 h + t`:
            // for each half `h`, an 8 by 8 transpose of bits.
            for half in 0..2 {
                let mut square = 0u64;
                for s in 0..8 {
                    square |= u64::from(padded[2 * s + half]) << (8 * s);
                }
                let square = transpose_bits(square).to_le_bytes();
                target[8 * half..8 * half + 8].copy_from_slice(&square);
            }
        }
    }
    out
}

/// Bit `8 i + j` of the result is bit `8 j + i` of `x`: the transpose of an 8 by 8 matrix of bits, rows as bytes.
fn transpose_bits(x: u64) -> u64 {
    let t = (x ^ (x >> 7)) & 0x00aa_00aa_00aa_00aa;
    let x = x ^ t ^ (t << 7);
    let t = (x ^ (x >> 14)) & 0x0000_cccc_0000_cccc;
    let x = x ^ t ^ (t << 14);
    let t = (x ^ (x >> 28)) & 0x0000_0000_f0f0_f0f0;
    x ^ t ^ (t << 28)
}

/// The most inputs a [`BinaryMatrix`] may have: the largest multiple of 8 whose dot products, at most `127 * cols`
/// in magnitude, stay within `2^24`, where converting them to `f32` is exact (part 2, 4.3 step 1). Every Kea-B
/// projection has 4096 at most. Wider, `f32(d)` would round, and from about 16.9 million inputs `d` would not fit
/// an `i32`.
pub const MAX_COLS: usize = 132_104;

/// `W1` and `INV1` (part 2, 4.1). `WLAST` is `W1` at `I8x2` and 1 at `I8x1` ([`RowScale::of`]).
const W1: f32 = 254.0;
const INV1: f32 = f32::from_bits(0x3b81_0204);

/// One row's factors (part 2, 4.2 steps 3 and 4), from its maximum magnitude `m`: `None` when the row is too
/// small, which is where the precisions differ (`WLAST`).
#[derive(Clone, Copy)]
struct RowScale {
    inv: f32,
    s: f32,
    /// `inv * 254`, used only at `I8x2`.
    mult1: f32,
}

impl RowScale {
    fn of(precision: Precision, m: f32) -> Option<RowScale> {
        let wlast = match precision {
            Precision::I8x1 => 1.0,
            Precision::I8x2 => W1,
        };
        if m == 0.0 || ((127.0 / m) * wlast).is_infinite() {
            return None;
        }
        let inv = 127.0 / m;
        Some(RowScale {
            inv,
            s: m / 127.0,
            mult1: inv * W1,
        })
    }
}

/// `clamp(rne(v), -127, 127)` as an integer: `v` is never NaN here.
#[inline]
fn component(v: f32) -> f32 {
    crate::math::rne(v).clamp(-127.0, 127.0)
}

/// Part 2, 4.3 steps 2 and 3: one output from its exact dot products (`d1` is 0 at `I8x1`), the weight row's
/// scale and the activation row's `s`.
#[inline]
fn output(precision: Precision, d0: i32, d1: i32, scale: f32, s: f32) -> f32 {
    // |d| <= 127 * cols <= 2^24 (`MAX_COLS`), so each conversion is exact.
    let acc = match precision {
        Precision::I8x1 => d0 as f32,
        Precision::I8x2 => {
            let acc = crate::math::fma(d1 as f32, INV1, 0.0);
            crate::math::fma(d0 as f32, 1.0, acc)
        }
    };
    (acc * scale) * s
}

impl BinaryMatrix {
    /// A matrix from the export's two tensors. `cols` must be a positive multiple of 8 and at most [`MAX_COLS`],
    /// `codes` exactly `rows * cols / 8` bytes and `scale` exactly `rows` values.
    pub fn new(
        rows: usize,
        cols: usize,
        codes: Vec<u8>,
        scale: Vec<f32>,
    ) -> Result<BinaryMatrix, ShapeError> {
        if rows == 0 || cols == 0 || !cols.is_multiple_of(8) {
            return Err(ShapeError {
                what: "a binary matrix has rows and a positive multiple of 8 columns",
            });
        }
        if cols > MAX_COLS {
            return Err(ShapeError {
                what: "a binary matrix has at most MAX_COLS columns",
            });
        }
        if rows.checked_mul(cols / 8) != Some(codes.len()) || scale.len() != rows {
            return Err(ShapeError {
                what: "a binary matrix has rows * cols / 8 code bytes and rows scales",
            });
        }
        Ok(BinaryMatrix {
            rows,
            cols,
            blocks: cols.div_ceil(BLOCK),
            codes: interleave(rows, cols, &codes),
            scale,
        })
    }

    /// The number of outputs.
    pub fn rows(&self) -> usize {
        self.rows
    }

    /// The number of inputs.
    pub fn cols(&self) -> usize {
        self.cols
    }

    /// Every output.
    pub fn all(&self) -> BinaryRows<'_> {
        BinaryRows {
            matrix: self,
            outputs: 0..self.rows,
        }
    }
}

impl fmt::Debug for BinaryMatrix {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("BinaryMatrix")
            .field("rows", &self.rows)
            .field("cols", &self.cols)
            .finish_non_exhaustive()
    }
}

/// Some consecutive outputs of a [`BinaryMatrix`].
#[derive(Clone, Debug)]
pub struct BinaryRows<'a> {
    matrix: &'a BinaryMatrix,
    outputs: Range<usize>,
}

impl BinaryRows<'_> {
    /// The number of outputs.
    pub fn rows(&self) -> usize {
        self.outputs.len()
    }

    /// The number of inputs.
    pub fn cols(&self) -> usize {
        self.matrix.cols
    }
}

/// Rows of activations quantised for a 1-bit projection: per row, its components (`q0`, and `q1` at
/// [`Precision::I8x2`]) as integers in `-127..=127`, and its scale `s`, so that the row is about
/// `s * (q0 + q1 / 254)`. Owned; made once per shape and filled by [`quantise`].
#[derive(Clone)]
pub struct Quantised {
    precision: Precision,
    rows: usize,
    cols: usize,
    q0: Vec<i8>,
    q1: Vec<i8>,
    scales: Vec<f32>,
}

impl Quantised {
    /// Room for `rows` rows of `cols` values, all zero. Fails if the size overflows or a buffer would be larger
    /// than a Rust allocation can be (`isize::MAX` bytes).
    pub fn new(precision: Precision, rows: usize, cols: usize) -> Result<Quantised, ShapeError> {
        let too_large = ShapeError {
            what: "quantised rows: rows * cols overflows",
        };
        let length = rows.checked_mul(cols).ok_or(too_large)?;
        let limit = isize::MAX.unsigned_abs();
        if length > limit
            || rows
                .checked_mul(size_of::<f32>())
                .is_none_or(|bytes| bytes > limit)
        {
            return Err(too_large);
        }
        let second = if precision == Precision::I8x2 {
            length
        } else {
            0
        };
        Ok(Quantised {
            precision,
            rows,
            cols,
            q0: vec![0; length],
            q1: vec![0; second],
            scales: vec![0.0; rows],
        })
    }

    /// The precision the rows were made for.
    pub fn precision(&self) -> Precision {
        self.precision
    }

    /// The number of rows.
    pub fn rows(&self) -> usize {
        self.rows
    }

    /// The number of values in a row.
    pub fn cols(&self) -> usize {
        self.cols
    }

    /// The first component of every row, row-major.
    pub fn q0(&self) -> &[i8] {
        &self.q0
    }

    /// The second component of every row, row-major; empty at [`Precision::I8x1`].
    pub fn q1(&self) -> &[i8] {
        &self.q1
    }

    /// Each row's scale `s`.
    pub fn scales(&self) -> &[f32] {
        &self.scales
    }

    /// The rows in `range`, to project, or `None` past the last row.
    pub fn rows_range(&self, range: Range<usize>) -> Option<QuantisedRows<'_>> {
        if range.start > range.end || range.end > self.rows {
            return None;
        }
        Some(QuantisedRows {
            source: self,
            rows: range,
        })
    }

    /// Every row, to fill with [`quantise`]; it divides by rows ([`Split`]).
    pub fn as_mut(&mut self) -> QuantisedMut<'_> {
        QuantisedMut {
            precision: self.precision,
            cols: self.cols,
            rows: self.rows,
            q0: &mut self.q0,
            q1: &mut self.q1,
            scales: &mut self.scales,
        }
    }
}

impl fmt::Debug for Quantised {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Quantised")
            .field("precision", &self.precision)
            .field("rows", &self.rows)
            .field("cols", &self.cols)
            .finish_non_exhaustive()
    }
}

/// Some consecutive rows of a [`Quantised`], read-only.
#[derive(Clone, Debug)]
pub struct QuantisedRows<'a> {
    source: &'a Quantised,
    rows: Range<usize>,
}

impl QuantisedRows<'_> {
    /// The number of rows.
    pub fn rows(&self) -> usize {
        self.rows.len()
    }

    /// The number of values in a row.
    pub fn cols(&self) -> usize {
        self.source.cols
    }
}

/// Some consecutive rows of a [`Quantised`], to fill.
pub struct QuantisedMut<'a> {
    precision: Precision,
    cols: usize,
    rows: usize,
    q0: &'a mut [i8],
    q1: &'a mut [i8],
    scales: &'a mut [f32],
}

impl QuantisedMut<'_> {
    /// The number of rows.
    pub fn rows(&self) -> usize {
        self.rows
    }

    /// The number of values in a row.
    pub fn cols(&self) -> usize {
        self.cols
    }
}

impl fmt::Debug for QuantisedMut<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("QuantisedMut")
            .field("precision", &self.precision)
            .field("rows", &self.rows)
            .field("cols", &self.cols)
            .finish_non_exhaustive()
    }
}

impl Split for QuantisedMut<'_> {
    fn units(&self) -> usize {
        self.rows
    }

    fn split_at(self, at: usize) -> (Self, Self) {
        let at = at.min(self.rows);
        let values = at * self.cols;
        let (q0_first, q0_rest) = self.q0.split_at_mut(values.min(self.q0.len()));
        let (q1_first, q1_rest) = self.q1.split_at_mut(values.min(self.q1.len()));
        let (s_first, s_rest) = self.scales.split_at_mut(at.min(self.scales.len()));
        (
            QuantisedMut {
                precision: self.precision,
                cols: self.cols,
                rows: at,
                q0: q0_first,
                q1: q1_first,
                scales: s_first,
            },
            QuantisedMut {
                precision: self.precision,
                cols: self.cols,
                rows: self.rows - at,
                q0: q0_rest,
                q1: q1_rest,
                scales: s_rest,
            },
        )
    }
}

/// Why a row could not be quantised.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum QuantiseError {
    /// A value that reaches a 1-bit projection is NaN or infinite: the encoder fails (part 2, 1.2 and 4.2 step 1).
    NonFinite,
    /// The input and output sizes do not fit together.
    Shape(ShapeError),
}

impl fmt::Display for QuantiseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            QuantiseError::NonFinite => {
                f.write_str("a value reaching a 1-bit projection is not finite")
            }
            QuantiseError::Shape(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for QuantiseError {}

/// Quantises each row of `x` into `out`, at `out`'s precision (part 2, 4.2 for `I8x2`, and its `I8x1` section):
/// the row's maximum magnitude `m`, `inv = 127 / m`, `s = m / 127`, each component `clamp(rne(...), -127, 127)`,
/// and the "too small" rule that gives an all-zero row with `s = 0`. Rows are independent.
///
/// Any non-finite value fails the call with [`QuantiseError::NonFinite`]; rows already written are then
/// meaningless. `x` is `[R][K]` and `out` has `R` rows of `K`.
pub fn quantise(tier: Tier, x: Matrix<'_>, out: QuantisedMut<'_>) -> Result<(), QuantiseError> {
    if x.rows() != out.rows || x.cols() != out.cols {
        return Err(QuantiseError::Shape(ShapeError {
            what: "quantise: x and out differ in shape",
        }));
    }
    match tier.kind() {
        Kind::Scalar => scalar::quantise(x, out),
        #[cfg(target_arch = "aarch64")]
        Kind::Neon => neon::quantise(x, out),
    }
}

/// The 1-bit product of quantised rows and some outputs of a weight matrix (part 2, 4.3 for `I8x2`, and its `I8x1`
/// section): per row `t` and output `o`, the exact integer dot product of each component with the codes, the
/// components combined last-first by fused multiply-adds from `+0`, then `y[t][o] = (acc * scale[o]) * s[t]`.
///
/// `x` has `R` rows of `K`, `w` has `O` outputs of `K` inputs, and `y` is `[R][O]` (its column `j` is `w`'s output
/// `j`).
pub fn project(
    tier: Tier,
    x: QuantisedRows<'_>,
    w: BinaryRows<'_>,
    y: MatrixMut<'_>,
) -> Result<(), ShapeError> {
    if x.cols() != w.cols() || y.rows() != x.rows() || y.cols() != w.rows() {
        return Err(ShapeError {
            what: "project: x is [R][K], w is [O][K] and y is [R][O]",
        });
    }
    match tier.kind() {
        Kind::Scalar => scalar::project(x, w, y),
        #[cfg(target_arch = "aarch64")]
        Kind::Neon => neon::project(x, w, y),
    }
    Ok(())
}

impl BinaryMatrix {
    /// The outputs in `range`, or `None` past the last output.
    pub fn outputs(&self, range: Range<usize>) -> Option<BinaryRows<'_>> {
        if range.start > range.end || range.end > self.rows {
            return None;
        }
        Some(BinaryRows {
            matrix: self,
            outputs: range,
        })
    }
}
