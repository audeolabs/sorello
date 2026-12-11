//! Single-value functions, the transcendental functions (ruling E9: one implementation each, used by the encoder
//! and the decoder), and the element-wise operations over slices.
//!
//! The functions of one `f32` (`exp`, `sigmoid`, ...) have no tier: they are the scalar reference, and each SIMD
//! tier carries its own vector form inside this crate, held to the same bits by the cross-tier tests. The slice
//! operations take a [`Tier`].
//!
//! Two operations need care on x86-64, which runs this scalar code (ruling E14): Rust's `f32::mul_add` and
//! `f32::round_ties_even` compile there to calls into the C runtime (`fmaf`, `rintf`) unless the build enables FMA
//! and SSE4.1. The kernels must not depend on a C runtime for their bits (as ruling E4 says for `logf`), so every
//! kernel uses [`fma`] and [`rne`], which use the instruction where the target has it and an exact software form
//! everywhere else.

mod logf;
mod scalar;

#[cfg(target_arch = "aarch64")]
pub(crate) mod neon;

use crate::tier::Kind;
use crate::{Matrix, MatrixMut, ShapeError, Tier};

/// `a * b + c` rounded once (a fused multiply-add). The hardware instruction where the target has one (every
/// AArch64 CPU; x86-64 only when the build enables `fma`), otherwise [`fma_portable`]. Every kernel computes each
/// specification `fma` with this, never with `f32::mul_add` directly.
#[inline]
pub fn fma(a: f32, b: f32, c: f32) -> f32 {
    #[cfg(any(target_arch = "aarch64", target_feature = "fma"))]
    {
        a.mul_add(b, c)
    }
    #[cfg(not(any(target_arch = "aarch64", target_feature = "fma")))]
    {
        fma_portable(a, b, c)
    }
}

/// `a * b + c` rounded once, computed without a fused instruction or the C runtime: the product is exact in
/// `f64`, the sum is rounded to odd in `f64`, and that rounds correctly to `f32`. Gives the same bits as a hardware
/// fused multiply-add for every input, NaN payloads aside. Public so the tests prove it on every machine against
/// the hardware.
pub fn fma_portable(a: f32, b: f32, c: f32) -> f32 {
    // Two 24-bit significands make at most 48 bits, and the exponents stay far inside f64's range, so the product
    // is exact; an infinite or NaN operand gives the product IEEE's `fma` would form.
    let product = f64::from(a) * f64::from(b);
    let addend = f64::from(c);
    let sum = product + addend;
    if !sum.is_finite() {
        // Only an infinite or NaN operand gets here (finite operands sum below 2^257). The f64 sum of the exact
        // product and the addend is then what IEEE's `fma` gives: infinity, or NaN for `inf - inf` and `0 * inf`.
        return sum as f32;
    }
    // TwoSum: the exact error of the rounded sum (no overflow is possible here).
    let addend_part = sum - product;
    let product_part = sum - addend_part;
    let error = (product - product_part) + (addend - addend_part);
    let mut bits = sum.to_bits();
    // Round to odd: an inexact sum whose last bit is even moves to its odd neighbour on the error's side. An f64
    // rounded to odd has 29 bits beyond f32's 24, so rounding it to f32 is correctly rounded once.
    if error != 0.0 && bits & 1 == 0 {
        // `sum` is not zero here (a zero sum is exact). The bits grow with the magnitude, for either sign.
        if (error > 0.0) == (sum > 0.0) {
            bits += 1;
        } else {
            bits -= 1;
        }
    }
    f64::from_bits(bits) as f32
}

/// Rounds to the nearest integer, ties to even, as an `f32` (the specification's `rne`). The instruction where the
/// target has one (AArch64; x86-64 only with SSE4.1), otherwise [`rne_portable`].
#[inline]
pub fn rne(x: f32) -> f32 {
    #[cfg(any(target_arch = "aarch64", target_feature = "sse4.1"))]
    {
        x.round_ties_even()
    }
    #[cfg(not(any(target_arch = "aarch64", target_feature = "sse4.1")))]
    {
        rne_portable(x)
    }
}

/// [`rne`] without the C runtime: exact for every `f32` (values of magnitude `2^23` or more, infinities and NaN
/// are returned unchanged), and it keeps the sign of zero. Public so the tests prove it against the instruction.
pub fn rne_portable(x: f32) -> f32 {
    const TWO_TO_23: f32 = 8_388_608.0;
    let magnitude = f32::from_bits(x.to_bits() & !SIGN);
    // False for NaN, which is returned as it is, like every value already an integer.
    if magnitude < TWO_TO_23 {
        // Adding 2^23 leaves no fraction bits, so the addition rounds to an integer, ties to even, exactly.
        let rounded = (magnitude + TWO_TO_23) - TWO_TO_23;
        f32::from_bits(rounded.to_bits() | (x.to_bits() & SIGN))
    } else {
        x
    }
}

/// The specification's `MAX(a, b)`: `a` if `a > b`, else `b`. It is x86's `maxps`: when either is NaN, or the two
/// compare equal (as `-0` and `+0` do), the result is `b`. Not `f32::max`, which treats NaN and zeros otherwise.
#[inline]
pub fn max(a: f32, b: f32) -> f32 {
    if a > b { a } else { b }
}

/// The specification's `MIN(a, b)`: `a` if `a < b`, else `b` (x86's `minps`).
#[inline]
pub fn min(a: f32, b: f32) -> f32 {
    if a < b { a } else { b }
}

/// `RELU(v) = MAX(v, +0)`: `v` when `v > 0`, otherwise `+0`, so `-0` and NaN both give `+0` (part 2, 5.5).
#[inline]
pub fn relu(v: f32) -> f32 {
    max(v, 0.0)
}

/// `EXP(x)`: the Cephes-style exponential of part 2, section 6.1 (part 3, 8.3 is the same function), with its
/// clamp to `[-87.3, 88.3]`, so `EXP(NaN) = EXP(-87.3)`.
pub fn exp(x: f32) -> f32 {
    let x = min(max(x, EXP_LOW), EXP_HIGH);
    let k = rne(x * LOG2E);
    let r = fma(-k, EXP_C1, x);
    let r = fma(-k, EXP_C2, r);
    let mut p = EXP_P[0];
    for &coefficient in &EXP_P[1..] {
        p = fma(p, r, coefficient);
    }
    let y = fma(p, r * r, r + 1.0);
    // After the clamp `k` is an integer in -126..=127, so the conversion is exact and `2^k` a normal number.
    y * f32::from_bits(((k as i32 + 127) as u32) << 23)
}

/// `SIGMOID(x) = 1 / (1 + EXP(0 - x))`, a true division (part 2, 6.2).
pub fn sigmoid(x: f32) -> f32 {
    // `0 - x`, not `-x`: both zeros go in as `+0`.
    1.0 / (1.0 + exp(0.0 - x))
}

/// `TANH(x)`: the polynomial below 0.625 in magnitude and `1 - 2 / (EXP(2|x|) + 1)` with `x`'s sign above
/// (part 2, 6.3). Used only by the decoder.
pub fn tanh(x: f32) -> f32 {
    let ax = f32::from_bits(x.to_bits() & !SIGN);
    let z = x * x;
    let mut p = TANH_T[0];
    for &coefficient in &TANH_T[1..] {
        p = fma(p, z, coefficient);
    }
    let small = fma(p * z, x, x);
    let e = exp(ax + ax);
    let big = 1.0 - 2.0 / (e + 1.0);
    let big = f32::from_bits(big.to_bits() | (x.to_bits() & SIGN));
    // An ordered comparison: a NaN takes the exponential branch.
    if ax < TANH_SWITCH { small } else { big }
}

/// `SILU(v) = v * SIGMOID(v)`, one multiply (part 2, 5.5).
pub fn silu(v: f32) -> f32 {
    v * sigmoid(v)
}

/// The sign bit of an `f32`.
const SIGN: u32 = 0x8000_0000;

// The constants are the specifications' bit patterns, so no decimal literal's rounding stands between the text and
// the code. The NEON tier reads the same constants.

/// `EXP`'s clamp below: -87.3 (part 2, 6.1).
pub(crate) const EXP_LOW: f32 = f32::from_bits(0xc2ae_999a);
/// `EXP`'s clamp above: 88.3.
pub(crate) const EXP_HIGH: f32 = f32::from_bits(0x42b0_999a);
/// `log2(e)` rounded to `f32`.
pub(crate) const LOG2E: f32 = f32::from_bits(0x3fb8_aa3b);
/// Cody-Waite's split of `ln 2`, high part: exactly 0.693359375.
pub(crate) const EXP_C1: f32 = f32::from_bits(0x3f31_8000);
/// Cody-Waite's split of `ln 2`, low part.
pub(crate) const EXP_C2: f32 = f32::from_bits(0xb95e_8083);
/// `EXP`'s polynomial, `P0` first.
pub(crate) const EXP_P: [f32; 6] = [
    f32::from_bits(0x3950_6967),
    f32::from_bits(0x3ab7_43ce),
    f32::from_bits(0x3c08_8908),
    f32::from_bits(0x3d2a_a9c1),
    f32::from_bits(0x3e2a_aaaa),
    f32::from_bits(0x3f00_0000),
];
/// `TANH`'s polynomial, `T0` first (part 2, 6.3).
const TANH_T: [f32; 5] = [
    f32::from_bits(0xbbba_f0ea),
    f32::from_bits(0x3ca9_134f),
    f32::from_bits(0xbd5c_1e2d),
    f32::from_bits(0x3e08_8393),
    f32::from_bits(0xbeaa_aa99),
];
/// Below this magnitude `TANH` is the polynomial: 0.625.
const TANH_SWITCH: f32 = f32::from_bits(0x3f20_0000);

/// The natural logarithm the front end uses: glibc's `logf`, evaluated unfused in `f64` from its table (part 1,
/// section 4.5; ruling E4), so the features do not depend on a C runtime. Bit-identical to glibc 2.27 and later on
/// every non-negative input; a negative input gives a NaN.
pub fn logf(x: f32) -> f32 {
    logf::logf(x)
}

/// An IEEE binary16 value widened to `f32`, exactly (part 1, 2.2; part 2, 2.4): subnormals kept, NaN quieted with
/// its payload.
pub fn widen_f16(bits: u16) -> f32 {
    let bits = u32::from(bits);
    let sign = (bits & 0x8000) << 16;
    let exponent = (bits >> 10) & 0x1f;
    let mantissa = bits & 0x3ff;
    let widened = match (exponent, mantissa) {
        (0, 0) => sign,
        (0, _) => {
            // `m * 2^-24`: shift the leading one up to bit 10, and lower the exponent by as much.
            let shift = mantissa.leading_zeros() - 21;
            sign | ((113 - shift) << 23) | (((mantissa << shift) & 0x3ff) << 13)
        }
        (31, 0) => sign | 0x7f80_0000,
        (31, _) => sign | 0x7fc0_0000 | (mantissa << 13),
        _ => sign | ((exponent + 112) << 23) | (mantissa << 13),
    };
    f32::from_bits(widened)
}

/// `x[i] = RELU(x[i])` for every element.
///
/// The worked example of a tiered kernel: the scalar reference, a NEON version that must give the same bits, and
/// the dispatch. Every other tiered kernel follows this shape.
pub fn relu_in_place(tier: Tier, x: &mut [f32]) {
    match tier.kind() {
        Kind::Scalar => scalar::relu_in_place(x),
        #[cfg(target_arch = "aarch64")]
        Kind::Neon => neon::relu_in_place(x),
    }
}

/// `x[i] = SILU(x[i])` for every element (part 2, 5.5).
pub fn silu_in_place(tier: Tier, x: &mut [f32]) {
    match tier.kind() {
        Kind::Scalar => scalar::silu_in_place(x),
        #[cfg(target_arch = "aarch64")]
        Kind::Neon => neon::silu_in_place(x),
    }
}

/// `out[r][c] = g[r][c] * SIGMOID(g[r][C + c])` for `c < C`, where `g` has `2C` columns: the gated linear unit of
/// the convolution module (part 2, 5.5). `out` has `g`'s rows and `C` columns.
pub fn glu(tier: Tier, g: Matrix<'_>, out: MatrixMut<'_>) -> Result<(), ShapeError> {
    if out.cols() * 2 != g.cols() || out.rows() != g.rows() {
        return Err(ShapeError {
            what: "glu: the output is not half the input's width",
        });
    }
    match tier.kind() {
        Kind::Scalar => scalar::glu(g, out),
        #[cfg(target_arch = "aarch64")]
        Kind::Neon => neon::glu(g, out),
    }
    Ok(())
}

/// `x[i] = fma(y[i], s, x[i])`: the residual addition `ADD(X, Y, s)` (part 2, 3.3 and 5.5). With `s = 0.5` this is
/// not `x + 0.5 * y`; it must be fused.
pub fn add_scaled(tier: Tier, x: &mut [f32], y: &[f32], s: f32) -> Result<(), ShapeError> {
    if x.len() != y.len() {
        return Err(ShapeError {
            what: "add_scaled: lengths differ",
        });
    }
    match tier.kind() {
        Kind::Scalar => scalar::add_scaled(x, y, s),
        #[cfg(target_arch = "aarch64")]
        Kind::Neon => neon::add_scaled(x, y, s),
    }
    Ok(())
}

/// `out[i] = a[i] + b[i]`, one rounded `f32` addition each: the per-head biases of attention (part 2, 5.6 step 1)
/// and the decoder's sums of a product and a bias (part 3, 4 and 5).
pub fn add(tier: Tier, a: &[f32], b: &[f32], out: &mut [f32]) -> Result<(), ShapeError> {
    if a.len() != b.len() || a.len() != out.len() {
        return Err(ShapeError {
            what: "add: lengths differ",
        });
    }
    match tier.kind() {
        Kind::Scalar => scalar::add(a, b, out),
        #[cfg(target_arch = "aarch64")]
        Kind::Neon => neon::add(a, b, out),
    }
    Ok(())
}
