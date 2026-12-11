//! The NEON tier of the slice operations, and the vector forms of `EXP`, `SIGMOID` and `SILU` that the other groups'
//! NEON kernels use. Each must give exactly the scalar reference's bits, lane by lane.
//!
//! Every NEON function is a safe `#[target_feature(enable = "neon")]` function; the safe wrappers the dispatch
//! calls enter it in one `unsafe` block, because NEON is part of every AArch64 target. Inside, the value
//! intrinsics are safe and only loads and stores through pointers need `unsafe`, each with its reason.
#![allow(unsafe_code)]

use core::arch::aarch64::{
    float32x4_t, vaddq_f32, vaddq_s32, vbslq_f32, vcgtq_f32, vcltq_f32, vcvtq_s32_f32, vdivq_f32,
    vdupq_n_f32, vdupq_n_s32, vfmaq_f32, vld1q_f32, vmulq_f32, vnegq_f32, vreinterpretq_f32_s32,
    vrndnq_f32, vshlq_n_s32, vst1q_f32, vsubq_f32,
};

use super::{EXP_C1, EXP_C2, EXP_HIGH, EXP_LOW, EXP_P, LOG2E};
use crate::{Matrix, MatrixMut};

/// `EXP` (part 2, 6.1) in each lane: exactly [`super::exp`]'s bits.
#[inline]
#[target_feature(enable = "neon")]
pub(crate) fn exp_f32x4(x: float32x4_t) -> float32x4_t {
    // MAX(x, LOW) then MIN(x, HIGH), each a compare and a select so that a NaN becomes LOW as in the scalar code.
    let low = vdupq_n_f32(EXP_LOW);
    let high = vdupq_n_f32(EXP_HIGH);
    let x = vbslq_f32(vcgtq_f32(x, low), x, low);
    let x = vbslq_f32(vcltq_f32(x, high), x, high);
    let k = vrndnq_f32(vmulq_f32(x, vdupq_n_f32(LOG2E)));
    let minus_k = vnegq_f32(k);
    let r = vfmaq_f32(x, minus_k, vdupq_n_f32(EXP_C1));
    let r = vfmaq_f32(r, minus_k, vdupq_n_f32(EXP_C2));
    let mut p = vdupq_n_f32(EXP_P[0]);
    for &coefficient in &EXP_P[1..] {
        p = vfmaq_f32(vdupq_n_f32(coefficient), p, r);
    }
    let y = vfmaq_f32(vaddq_f32(r, vdupq_n_f32(1.0)), p, vmulq_f32(r, r));
    // `k` is an integer in -126..=127: the conversion is exact and `(k + 127) << 23` is the normal number 2^k.
    let biased = vaddq_s32(vcvtq_s32_f32(k), vdupq_n_s32(127));
    let two_to_k = vreinterpretq_f32_s32(vshlq_n_s32::<23>(biased));
    vmulq_f32(y, two_to_k)
}

/// `SIGMOID` (part 2, 6.2) in each lane: `1 / (1 + EXP(0 - x))` with a true division, exactly [`super::sigmoid`].
#[inline]
#[target_feature(enable = "neon")]
pub(crate) fn sigmoid_f32x4(x: float32x4_t) -> float32x4_t {
    let one = vdupq_n_f32(1.0);
    let e = exp_f32x4(vsubq_f32(vdupq_n_f32(0.0), x));
    vdivq_f32(one, vaddq_f32(one, e))
}

/// `SILU` (part 2, 5.5) in each lane: `x * SIGMOID(x)`, exactly [`super::silu`].
#[inline]
#[target_feature(enable = "neon")]
pub(crate) fn silu_f32x4(x: float32x4_t) -> float32x4_t {
    vmulq_f32(x, sigmoid_f32x4(x))
}

/// `x[i] = RELU(x[i])`, four at a time.
pub(super) fn relu_in_place(x: &mut [f32]) {
    // SAFETY: NEON is part of every AArch64 target, which is the only one this module is built for.
    unsafe { relu_in_place_neon(x) }
}

#[target_feature(enable = "neon")]
fn relu_in_place_neon(x: &mut [f32]) {
    let zero = vdupq_n_f32(0.0);
    let (fours, rest) = x.as_chunks_mut::<4>();
    for four in fours {
        // SAFETY: `four` is exactly four `f32`s, which is what the load reads.
        let value = unsafe { vld1q_f32(four.as_ptr()) };
        // MAX(v, +0) is a compare and a select: `vmaxq_f32` would return NaN for a NaN and need not give +0 for -0.
        let positive = vcgtq_f32(value, zero);
        let result = vbslq_f32(positive, value, zero);
        // SAFETY: `four` is exactly four `f32`s, which is what the store writes.
        unsafe { vst1q_f32(four.as_mut_ptr(), result) };
    }
    super::scalar::relu_in_place(rest);
}

/// `x[i] = SILU(x[i])`.
pub(super) fn silu_in_place(x: &mut [f32]) {
    // SAFETY: NEON is part of every AArch64 target, which is the only one this module is built for.
    unsafe { silu_in_place_neon(x) }
}

#[target_feature(enable = "neon")]
fn silu_in_place_neon(x: &mut [f32]) {
    let (fours, rest) = x.as_chunks_mut::<4>();
    for four in fours {
        // SAFETY: `four` is exactly four `f32`s, which is what the load reads.
        let value = unsafe { vld1q_f32(four.as_ptr()) };
        let result = silu_f32x4(value);
        // SAFETY: `four` is exactly four `f32`s, which is what the store writes.
        unsafe { vst1q_f32(four.as_mut_ptr(), result) };
    }
    super::scalar::silu_in_place(rest);
}

/// The gated linear unit; shapes checked by the caller.
pub(super) fn glu(g: Matrix<'_>, out: MatrixMut<'_>) {
    // SAFETY: NEON is part of every AArch64 target, which is the only one this module is built for.
    unsafe { glu_neon(g, out) }
}

#[target_feature(enable = "neon")]
fn glu_neon(g: Matrix<'_>, mut out: MatrixMut<'_>) {
    let width = out.cols();
    for r in 0..out.rows() {
        let (Some(input), Some(output)) = (g.row(r), out.row_mut(r)) else {
            return;
        };
        let (value, gate) = input.split_at(width);
        let (out_fours, out_rest) = output.as_chunks_mut::<4>();
        let (value_fours, value_rest) = value.as_chunks::<4>();
        let (gate_fours, gate_rest) = gate.as_chunks::<4>();
        for ((out, value), gate) in out_fours.iter_mut().zip(value_fours).zip(gate_fours) {
            // SAFETY: `value` and `gate` are exactly four `f32`s each, which is what the loads read.
            let (value, gate) = unsafe { (vld1q_f32(value.as_ptr()), vld1q_f32(gate.as_ptr())) };
            let result = vmulq_f32(value, sigmoid_f32x4(gate));
            // SAFETY: `out` is exactly four `f32`s, which is what the store writes.
            unsafe { vst1q_f32(out.as_mut_ptr(), result) };
        }
        for ((out, &value), &gate) in out_rest.iter_mut().zip(value_rest).zip(gate_rest) {
            *out = value * super::sigmoid(gate);
        }
    }
}

/// `x[i] = fma(y[i], s, x[i])`; lengths checked by the caller.
pub(super) fn add_scaled(x: &mut [f32], y: &[f32], s: f32) {
    // SAFETY: NEON is part of every AArch64 target, which is the only one this module is built for.
    unsafe { add_scaled_neon(x, y, s) }
}

#[target_feature(enable = "neon")]
fn add_scaled_neon(x: &mut [f32], y: &[f32], s: f32) {
    let scale = vdupq_n_f32(s);
    let (x_fours, x_rest) = x.as_chunks_mut::<4>();
    let (y_fours, y_rest) = y.as_chunks::<4>();
    for (x, y) in x_fours.iter_mut().zip(y_fours) {
        // SAFETY: `x` and `y` are exactly four `f32`s each, which is what the loads read.
        let (xv, yv) = unsafe { (vld1q_f32(x.as_ptr()), vld1q_f32(y.as_ptr())) };
        // `vfmaq_f32(a, b, c)` is `a + b * c` rounded once: `fma(y, s, x)`.
        let result = vfmaq_f32(xv, yv, scale);
        // SAFETY: `x` is exactly four `f32`s, which is what the store writes.
        unsafe { vst1q_f32(x.as_mut_ptr(), result) };
    }
    super::scalar::add_scaled(x_rest, y_rest, s);
}

/// `out[i] = a[i] + b[i]`; lengths checked by the caller.
pub(super) fn add(a: &[f32], b: &[f32], out: &mut [f32]) {
    // SAFETY: NEON is part of every AArch64 target, which is the only one this module is built for.
    unsafe { add_neon(a, b, out) }
}

#[target_feature(enable = "neon")]
fn add_neon(a: &[f32], b: &[f32], out: &mut [f32]) {
    let (a_fours, a_rest) = a.as_chunks::<4>();
    let (b_fours, b_rest) = b.as_chunks::<4>();
    let (out_fours, out_rest) = out.as_chunks_mut::<4>();
    for ((out, a), b) in out_fours.iter_mut().zip(a_fours).zip(b_fours) {
        // SAFETY: `a` and `b` are exactly four `f32`s each, which is what the loads read.
        let (av, bv) = unsafe { (vld1q_f32(a.as_ptr()), vld1q_f32(b.as_ptr())) };
        // SAFETY: `out` is exactly four `f32`s, which is what the store writes.
        unsafe { vst1q_f32(out.as_mut_ptr(), vaddq_f32(av, bv)) };
    }
    super::scalar::add(a_rest, b_rest, out_rest);
}

/// The vector forms are crate-private (the norm and conv kernels call them), so they are held to the scalar
/// functions here rather than in the contract tests.
#[cfg(test)]
mod tests {
    use core::arch::aarch64::{vld1q_f32, vst1q_f32};

    use super::{exp_f32x4, sigmoid_f32x4, silu_f32x4};

    /// The three vector forms applied to four values: `EXP`, `SIGMOID` and `SILU`, in that order.
    #[target_feature(enable = "neon")]
    fn vector_forms(x: [f32; 4]) -> [[f32; 4]; 3] {
        // SAFETY: `x` is exactly four `f32`s, which is what the load reads.
        let v = unsafe { vld1q_f32(x.as_ptr()) };
        let mut out = [[0.0; 4]; 3];
        for (result, out) in [exp_f32x4(v), sigmoid_f32x4(v), silu_f32x4(v)]
            .into_iter()
            .zip(&mut out)
        {
            // SAFETY: `out` is exactly four `f32`s, which is what the store writes.
            unsafe { vst1q_f32(out.as_mut_ptr(), result) };
        }
        out
    }

    /// Each vector form against its scalar function, lane by lane, on `inputs` (four at a time, rotated so each
    /// value visits every lane).
    fn check(inputs: &[f32]) {
        type Scalar = (&'static str, fn(f32) -> f32);
        let scalar: [Scalar; 3] = [
            ("exp", crate::math::exp),
            ("sigmoid", crate::math::sigmoid),
            ("silu", crate::math::silu),
        ];
        for start in 0..inputs.len() {
            let four: [f32; 4] = core::array::from_fn(|lane| inputs[(start + lane) % inputs.len()]);
            // SAFETY: NEON is part of every AArch64 target, which is the only one this module is built for.
            let got = unsafe { vector_forms(four) };
            for (got, (name, function)) in got.iter().zip(scalar) {
                for (lane, &x) in four.iter().enumerate() {
                    assert_eq!(
                        got[lane].to_bits(),
                        function(x).to_bits(),
                        "{name}({:#010x}) in lane {lane}",
                        x.to_bits()
                    );
                }
            }
        }
    }

    #[test]
    fn the_vector_forms_give_the_scalar_bits_on_edge_values() {
        let mut edges: Vec<f32> = [
            0x0000_0000u32,
            0x8000_0000,
            0x0000_0001,
            0x8000_0001,
            0x007f_ffff,
            0x807f_ffff,
            0x0080_0000,
            0x8080_0000,
            0x7f7f_ffff,
            0xff7f_ffff,
            0x7f80_0000,
            0xff80_0000,
            0x7fc0_0000,
            0xffc0_0000,
            0x7fc0_1234,
            0x7f80_0001,
            0xc2ae_999a, // -87.3, the clamp
            0x42b0_999a, // 88.3
            0xc2ae_9999,
            0x42b0_999b,
            0x3eb1_7218, // k ties
            0xbeb1_7218,
            0x3f85_1592,
            0x3fdd_ce9e,
        ]
        .map(f32::from_bits)
        .to_vec();
        edges.extend([
            0.5, -0.5, 1.0, -1.0, 1.5, -2.5, 20.0, -20.0, 200.0, -200.0, 1e-8, -1e-8,
        ]);
        check(&edges);
    }

    #[test]
    fn the_vector_forms_give_the_scalar_bits_on_a_million_random_values() {
        let mut state = 0x5eed_0004_u64;
        let mut next = || {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            (state >> 32) as u32
        };
        // Half every bit pattern (every exponent, NaNs included); half spread over the range the clamp leaves.
        let values: Vec<f32> = (0..1_000_000)
            .map(|i| {
                let word = next();
                if i % 2 == 0 {
                    f32::from_bits(word)
                } else {
                    (word as f32 / 4_294_967_296.0) * 200.0 - 100.0
                }
            })
            .collect();
        check(&values);
    }

    /// Every one of the 2^32 inputs, on all cores (about three seconds here): each vector form gives its scalar
    /// function's bits. The edge values and the random million above miss inputs that matter: `k`'s ties, for
    /// one, are a few dozen inputs, and rounding them away from zero changes 67 results.
    #[test]
    fn the_vector_forms_give_the_scalar_bits_on_every_f32() {
        let threads = std::thread::available_parallelism()
            .map_or(4, |n| n.get())
            .min(16) as u64;
        let span = (1u64 << 32) / threads;
        std::thread::scope(|scope| {
            for t in 0..threads {
                scope.spawn(move || {
                    let end = if t == threads - 1 {
                        1u64 << 32
                    } else {
                        (t + 1) * span
                    };
                    for start in (t * span..end).step_by(4) {
                        // The last group of a thread's range repeats its last input to fill the vector.
                        let four: [f32; 4] = core::array::from_fn(|lane| {
                            f32::from_bits((start + lane as u64).min(end - 1) as u32)
                        });
                        // SAFETY: NEON is part of every AArch64 target, which is the only one this module is built
                        // for.
                        let got = unsafe { vector_forms(four) };
                        let scalar: [fn(f32) -> f32; 3] =
                            [crate::math::exp, crate::math::sigmoid, crate::math::silu];
                        for (got, function) in got.iter().zip(scalar) {
                            for (lane, &x) in four.iter().enumerate() {
                                assert_eq!(
                                    got[lane].to_bits(),
                                    function(x).to_bits(),
                                    "input {:#010x}",
                                    x.to_bits()
                                );
                            }
                        }
                    }
                });
            }
        });
    }
}
