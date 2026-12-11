//! The `math` group's contract. `relu_in_place` is the worked example every kernel's tests follow: the
//! specification's own values on every tier, then the cross-tier identity on inputs that reach every edge and every
//! vector tail, then the reference engine's vectors.
//!
//! The functions of one value have no tier: they are checked directly against the specifications' tables and the
//! reference engine's vectors, and through the slice operations that use them on every tier.

mod support;

use sorello_kernels::math;
use sorello_kernels::{Matrix, MatrixMut, Tier};
use support::{
    GoldenKernels, across_tiers, assert_bits, awkward, bits, golden_dir, hex_list, hex_u32,
    lengths, mixed, random, tiers,
};

/// Part 2, 5.5 and 8.3: `RELU(v) = MAX(v, +0)`, so `-0` and NaN give `+0` and a negative subnormal gives `+0`.
#[test]
fn relu_is_max_with_positive_zero() {
    let input = [
        -0.0,
        f32::NAN,
        1.5,
        -2.0,
        0.0,
        f32::from_bits(1),
        -f32::from_bits(1),
        f32::INFINITY,
        f32::NEG_INFINITY,
    ];
    let expected = [
        0.0,
        0.0,
        1.5,
        0.0,
        0.0,
        f32::from_bits(1),
        0.0,
        f32::INFINITY,
        0.0,
    ];
    for tier in tiers() {
        let mut values = input;
        math::relu_in_place(tier, &mut values);
        assert_bits(&format!("relu on {}", tier.name()), &expected, &values);
    }
}

/// Every tier gives the scalar reference's bits, at every length (every vector tail) and on every edge value.
#[test]
fn relu_is_the_same_on_every_tier() {
    for length in lengths() {
        let input = mixed(length, 7 + length as u64, 1000.0);
        across_tiers(&format!("relu, {length} values"), |tier: Tier| {
            let mut values = input.clone();
            math::relu_in_place(tier, &mut values);
            bits(&values)
        });
    }
}

/// The reference engine's own `relu` on its vector inputs.
#[test]
fn relu_matches_the_reference_engine() {
    let Some(golden) = GoldenKernels::load("relu_matches_the_reference_engine") else {
        return;
    };
    let input = golden.input_f32("relu_in");
    let expected = hex_list(golden.output("relu"));
    for tier in tiers() {
        let mut values = input.clone();
        math::relu_in_place(tier, &mut values);
        assert_bits(&format!("relu on {}", tier.name()), &expected, &values);
    }
}

/// `f32` from its bit pattern, as the specifications' tables write it.
fn f(bits: u32) -> f32 {
    f32::from_bits(bits)
}

/// Asserts `function(input)` has exactly `expected`'s bits, naming the function and the input.
fn assert_value(what: &str, function: fn(f32) -> f32, input: f32, expected: u32) {
    let got = function(input).to_bits();
    assert_eq!(
        got,
        expected,
        "{what}({input:e} [{:#010x}]): expected {expected:#010x}, got {got:#010x}",
        input.to_bits()
    );
}

/// Part 2, 8.3: `EXP`, with its clamps, its ties and its NaN.
#[test]
fn exp_gives_part_2_worked_values() {
    let cases: [(f32, u32); 17] = [
        (0.0, 0x3f80_0000),
        (-0.0, 0x3f80_0000),
        (1.0, 0x402d_f854),
        (-1.0, 0x3ebc_5ab2),
        (0.5, 0x3fd3_094c),
        (10.0, 0x46ac_14ee),
        (-10.0, 0x383e_6bce),
        (88.0, 0x7ef8_82b7),
        (88.3, 0x7f27_ba46),
        (100.0, 0x7f27_ba46),
        (f32::INFINITY, 0x7f27_ba46),
        (-87.3, 0x0084_c38b),
        (-100.0, 0x0084_c38b),
        (f32::NEG_INFINITY, 0x0084_c38b),
        (f32::NAN, 0x0084_c38b),
        (1e-8, 0x3f80_0000),
        (f(0x3eb1_7218), 0x3fb5_04f3),
    ];
    for (input, expected) in cases {
        assert_value("exp", math::exp, input, expected);
    }
    assert_value("exp", math::exp, f(0x3f85_1592), 0x4035_04f3);
    assert_eq!(f(0xc2ae_999a), -87.3);
    assert_eq!(f(0x42b0_999a), 88.3);
}

/// Part 2, 8.3: `SIGMOID` and `SILU`, including a subnormal result that flush-to-zero would lose.
#[test]
fn sigmoid_and_silu_give_part_2_worked_values() {
    let cases: [(f32, u32, u32); 9] = [
        (0.0, 0x3f00_0000, 0x0000_0000),
        (-0.0, 0x3f00_0000, 0x8000_0000),
        (1.0, 0x3f3b_26a8, 0x3f3b_26a8),
        (-1.0, 0x3e89_b2b1, 0xbe89_b2b1),
        (3.5, 0x3f78_7efe, 0x4059_6f1e),
        (-20.0, 0x310d_a433, 0xb331_0d40),
        (20.0, 0x3f80_0000, 0x41a0_0000),
        (200.0, 0x3f80_0000, 0x4348_0000),
        (-200.0, 0x0030_d752, 0x8398_a0e0),
    ];
    for (input, sigmoid, silu) in cases {
        assert_value("sigmoid", math::sigmoid, input, sigmoid);
        assert_value("silu", math::silu, input, silu);
    }
}

/// Part 2, 8.3: `TANH` on both sides of its switch, and saturated.
#[test]
fn tanh_gives_part_2_worked_values() {
    let cases: [(f32, u32); 7] = [
        (0.3, 0x3e95_26ee),
        (f(0x3f1f_fffe), 0x3f0d_fa3e),
        (0.625, 0x3f0d_fa40),
        (-0.625, 0xbf0d_fa40),
        (2.0, 0x3f76_ca83),
        (50.0, 0x3f80_0000),
        (-50.0, 0xbf80_0000),
    ];
    for (input, expected) in cases {
        assert_value("tanh", math::tanh, input, expected);
    }
}

/// Part 2, 8.3: `RELU(-0)` and `RELU(NaN)` are `+0`.
#[test]
fn relu_gives_part_2_worked_values() {
    assert_value("relu", math::relu, -0.0, 0);
    assert_value("relu", math::relu, f32::NAN, 0);
}

/// Part 3, 10.1: the decoder's table of `exp`, `sigmoid` and `tanh` (one implementation, ruling E9).
#[test]
fn transcendentals_give_part_3_worked_values() {
    // Input bits, then exp, sigmoid and tanh bits.
    let table: [[u32; 4]; 15] = [
        [0x0000_0000, 0x3f80_0000, 0x3f00_0000, 0x0000_0000],
        [0x3f80_0000, 0x402d_f854, 0x3f3b_26a8, 0x3f42_f7d6],
        [0xbf80_0000, 0x3ebc_5ab2, 0x3e89_b2b1, 0xbf42_f7d6],
        [0x3f00_0000, 0x3fd3_094c, 0x3f1f_597f, 0x3eec_9a9f],
        [0x3f20_0000, 0x3fef_22af, 0x3f26_bf32, 0x3f0d_fa40],
        [0xbf20_0000, 0x3f09_06e5, 0x3eb2_819d, 0xbf0d_fa40],
        [0x3f1f_ffff, 0x3fef_22ae, 0x3f26_bf32, 0x3f0d_fa3f],
        [0x4040_0000, 0x41a0_af2e, 0x3f73_dbe6, 0x3f7e_bbe9],
        [0xc120_0000, 0x383e_6bce, 0x383e_6998, 0xbf80_0000],
        [0x41a0_0000, 0x4de7_5844, 0x3f80_0000, 0x3f80_0000],
        [0x42b0_0000, 0x7ef8_82b7, 0x3f80_0000, 0x3f80_0000],
        [0xc2ae_0000, 0x00b3_3687, 0x00b3_3687, 0xbf80_0000],
        [0x42c8_0000, 0x7f27_ba46, 0x3f80_0000, 0x3f80_0000],
        [0xc2c8_0000, 0x0084_c38b, 0x0030_d752, 0xbf80_0000],
        [0x3a83_126f, 0x3f80_20c9, 0x3f00_1062, 0x3a83_126c],
    ];
    for [input, exp, sigmoid, tanh] in table {
        assert_value("exp", math::exp, f(input), exp);
        assert_value("sigmoid", math::sigmoid, f(input), sigmoid);
        assert_value("tanh", math::tanh, f(input), tanh);
    }
}

/// Part 3, 10.2: inputs whose `x * LOG2E` is exactly 2.5, -0.5 and 1.5, so `k` is rounded ties-to-even.
#[test]
fn exp_rounds_k_ties_to_even() {
    assert_eq!(f(0x3fdd_ce9e) * std::f32::consts::LOG2_E, 2.5);
    assert_eq!(f(0xbeb1_7218) * std::f32::consts::LOG2_E, -0.5);
    assert_eq!(f(0x3f85_1592) * std::f32::consts::LOG2_E, 1.5);
    assert_value("exp", math::exp, f(0x3fdd_ce9e), 0x40b5_04f3);
    assert_value("exp", math::exp, f(0xbeb1_7218), 0x3f35_04f3);
    assert_value("exp", math::exp, f(0x3f85_1592), 0x4035_04f3);
}

/// The reference engine's `exp`, `sigmoid`, `silu`, `tanh` on its vector inputs.
#[test]
fn transcendentals_match_the_reference_engine() {
    let Some(golden) = GoldenKernels::load("transcendentals_match_the_reference_engine") else {
        return;
    };
    type Case = (&'static str, &'static str, fn(f32) -> f32);
    let cases: [Case; 4] = [
        ("exp", "exp_in", math::exp),
        ("sigmoid", "sigmoid_in", math::sigmoid),
        ("silu", "sigmoid_in", math::silu),
        ("tanh", "tanh_in", math::tanh),
    ];
    for (kernel, input, function) in cases {
        let input = golden.input_f32(input);
        let expected = hex_list(golden.output(kernel));
        let got: Vec<f32> = input.iter().map(|&x| function(x)).collect();
        assert_bits(kernel, &expected, &got);
    }
}

// ---------------------------------------------------------------------------------------------------------------
// The slice operations: the specification's values on every tier, sizes checked, and every tier the same.

/// Part 2, 8.3's `SILU` values through `silu_in_place`, on every tier.
#[test]
fn silu_in_place_gives_part_2_worked_values() {
    let input = [0.0, -0.0, 1.0, -1.0, 3.5, -20.0, 20.0, 200.0, -200.0];
    let expected = [
        0x0000_0000,
        0x8000_0000,
        0x3f3b_26a8,
        0xbe89_b2b1,
        0x4059_6f1e,
        0xb331_0d40,
        0x41a0_0000,
        0x4348_0000,
        0x8398_a0e0,
    ]
    .map(f);
    for tier in tiers() {
        let mut values = input;
        math::silu_in_place(tier, &mut values);
        assert_bits(&format!("silu on {}", tier.name()), &expected, &values);
    }
}

/// `GLU`: the first half of each row is the value, the second half the gate (part 2, 5.5), on every tier.
#[test]
fn glu_multiplies_each_value_by_the_sigmoid_of_its_gate() {
    // Two rows of C = 5: values, then gates. Expected values from part 2, 8.3's SIGMOID table.
    let g = [
        2.0, -3.0, 1.0, 0.5, 7.0, // values
        0.0, 1.0, -1.0, 3.5, -200.0, // gates
        -1.0, 4.0, 0.25, 1.0, -0.0, // values
        20.0, -20.0, 200.0, -0.0, 1.0, // gates
    ];
    let sigmoid = |bits: u32| f(bits);
    let expected = [
        2.0 * 0.5,
        -3.0 * sigmoid(0x3f3b_26a8),
        sigmoid(0x3e89_b2b1),
        0.5 * sigmoid(0x3f78_7efe),
        7.0 * sigmoid(0x0030_d752),
        -1.0,
        4.0 * sigmoid(0x310d_a433),
        0.25,
        0.5,
        -0.0 * sigmoid(0x3f3b_26a8),
    ];
    for tier in tiers() {
        let mut out = [f32::NAN; 10];
        math::glu(
            tier,
            Matrix::new(&g, 2, 10).unwrap(),
            MatrixMut::new(&mut out, 2, 5).unwrap(),
        )
        .unwrap();
        assert_bits(&format!("glu on {}", tier.name()), &expected, &out);
    }
}

/// `ADD(X, Y, s)` is one fused multiply-add per element, so with `s = 0.5` it differs from `x + 0.5 * y` where
/// the product's low bit matters.
#[test]
fn add_scaled_is_fused() {
    // With s = 1 + 2^-23, y = s and x = -(1 + 2^-22): y * s = 1 + 2^-22 + 2^-46 exactly, so the fused sum is
    // 2^-46, while rounding the product first loses the 2^-46 and gives 0.
    let x = [1.0, -f(0x3f80_0002), -0.0, 3.0];
    let y = [3.0, f(0x3f80_0001), -0.0, 0.0];
    let s = f(0x3f80_0001);
    for tier in tiers() {
        let mut got = x;
        math::add_scaled(tier, &mut got, &y, s).unwrap();
        let expected: Vec<f32> = x.iter().zip(&y).map(|(&x, &y)| y.mul_add(s, x)).collect();
        assert_bits(&format!("add_scaled on {}", tier.name()), &expected, &got);
        assert_eq!(got[1], 2f32.powi(-46), "add_scaled must be fused");
        assert_eq!(x[1] + y[1] * s, 0.0, "the case tells fused from unfused");
    }
}

/// `add` is one rounded addition per element, keeping IEEE's zeros, infinities and NaN.
#[test]
fn add_is_one_rounded_addition() {
    let a = [1.0, -0.0, -0.0, f32::INFINITY, 1e30, f32::MAX];
    let b = [
        f(0x3380_0000),
        0.0,
        -0.0,
        f32::NEG_INFINITY,
        -1e30,
        f32::MAX,
    ];
    for tier in tiers() {
        let mut out = [0.0; 6];
        math::add(tier, &a, &b, &mut out).unwrap();
        let expected = [1.0, 0.0, -0.0, f32::NAN, 0.0, f32::INFINITY];
        let label = format!("add on {}", tier.name());
        assert_eq!(bits(&out[..3]), bits(&expected[..3]), "{label}");
        assert!(out[3].is_nan(), "{label}: inf - inf");
        assert_eq!(bits(&out[4..]), bits(&expected[4..]), "{label}");
    }
}

/// Sizes that do not fit are reported, never panicked on, and nothing is written.
#[test]
fn slice_operations_refuse_sizes_that_do_not_fit() {
    for tier in tiers() {
        let g = [0.0; 12];
        let mut out = [7.0; 6];
        let wrong_width = math::glu(
            tier,
            Matrix::new(&g, 2, 6).unwrap(),
            MatrixMut::new(&mut out[..4], 2, 2).unwrap(),
        );
        assert!(wrong_width.is_err());
        let wrong_rows = math::glu(
            tier,
            Matrix::new(&g, 2, 6).unwrap(),
            MatrixMut::new(&mut out[..3], 1, 3).unwrap(),
        );
        assert!(wrong_rows.is_err());
        assert_eq!(out, [7.0; 6]);
        let mut x = [1.0; 3];
        assert!(math::add_scaled(tier, &mut x, &[1.0; 4], 0.5).is_err());
        assert_eq!(x, [1.0; 3]);
        let mut sum = [5.0; 3];
        assert!(math::add(tier, &[1.0; 3], &[1.0; 2], &mut sum).is_err());
        assert!(math::add(tier, &[1.0; 3], &[1.0; 3], &mut [0.0; 4]).is_err());
        assert_eq!(sum, [5.0; 3]);
    }
}

#[test]
fn silu_in_place_is_the_same_on_every_tier() {
    for length in lengths() {
        let input = mixed(length, 11 + length as u64, 30.0);
        across_tiers(&format!("silu, {length} values"), |tier: Tier| {
            let mut values = input.clone();
            math::silu_in_place(tier, &mut values);
            bits(&values)
        });
    }
}

#[test]
fn add_scaled_is_the_same_on_every_tier() {
    for length in lengths() {
        let x = mixed(length, 13 + length as u64, 100.0);
        let y = mixed(length, 17 + length as u64, 100.0);
        for s in [0.5, 1.0] {
            across_tiers(&format!("add_scaled, {length} values, s = {s}"), |tier| {
                let mut values = x.clone();
                math::add_scaled(tier, &mut values, &y, s).unwrap();
                bits(&values)
            });
        }
    }
}

#[test]
fn add_is_the_same_on_every_tier() {
    for length in lengths() {
        let a = mixed(length, 19 + length as u64, 1e3);
        let b = mixed(length, 23 + length as u64, 1e3);
        across_tiers(&format!("add, {length} values"), |tier| {
            let mut out = vec![0.0; length];
            math::add(tier, &a, &b, &mut out).unwrap();
            bits(&out)
        });
    }
}

/// `GLU` on contiguous rows, on rows with a longer stride, and on a window of columns of a wider matrix: a tier
/// that ignored the stride would pass only the first.
#[test]
fn glu_is_the_same_on_every_tier() {
    let row_counts = [0, 1, 3];
    for width in lengths().into_iter().filter(|&w| w <= 1030) {
        for rows in row_counts {
            // Contiguous: rows of 2 * width.
            let g = mixed(rows * 2 * width, 29 + width as u64, 20.0);
            let contiguous = Matrix::new(&g, rows, 2 * width).unwrap();
            check_glu(&format!("glu {rows}x{width}"), contiguous);
            // Strided: rows 2 * width + 5 apart, the extra values never read.
            let stride = 2 * width + 5;
            let wide = mixed(rows * stride, 31 + width as u64, 20.0);
            let strided = Matrix::strided(&wide, rows, 2 * width, stride).unwrap();
            check_glu(&format!("glu {rows}x{width}, strided"), strided);
            // A window of columns 3 .. 3 + 2 * width of the strided matrix.
            if let Some(window) = Matrix::strided(&wide, rows, stride, stride)
                .ok()
                .and_then(|whole| whole.cols_range(3..3 + 2 * width))
            {
                check_glu(&format!("glu {rows}x{width}, columns from 3"), window);
            }
        }
    }
}

/// Runs `glu` on every tier into an output whose rows are spaced wider than its width, and checks the tiers agree
/// and that nothing outside the output's columns was written.
fn check_glu(what: &str, g: Matrix<'_>) {
    let rows = g.rows();
    let width = g.cols() / 2;
    let stride = width + 3;
    let length = if rows == 0 {
        0
    } else {
        (rows - 1) * stride + width
    };
    across_tiers(what, |tier| {
        let mut out = vec![f32::from_bits(0x7fc0_1234); length];
        math::glu(
            tier,
            g,
            MatrixMut::strided(&mut out, rows, width, stride).unwrap(),
        )
        .unwrap();
        for (i, value) in out.iter().enumerate() {
            if i % stride >= width {
                assert_eq!(
                    value.to_bits(),
                    0x7fc0_1234,
                    "{what}: wrote outside the output at {i}"
                );
            }
        }
        bits(&out)
    });
}

// ---------------------------------------------------------------------------------------------------------------
// The functions of one value.

/// The reference engine's `f16_to_f32`, and part 2, 8.9's table.
#[test]
fn widen_f16_gives_the_worked_values() {
    let table: [(u16, u32); 8] = [
        (0x3c00, 0x3f80_0000),
        (0xc000, 0xc000_0000),
        (0x0001, 0x3380_0000),
        (0x03ff, 0x387f_c000),
        (0x0400, 0x3880_0000),
        (0x7bff, 0x477f_e000),
        (0x8000, 0x8000_0000),
        (0x3555, 0x3eaa_a000),
    ];
    for (half, expected) in table {
        assert_eq!(
            math::widen_f16(half).to_bits(),
            expected,
            "widen_f16({half:#06x})"
        );
    }
    let Some(golden) = GoldenKernels::load("widen_f16_gives_the_worked_values") else {
        return;
    };
    let vectors = golden.output("f16_to_f32");
    let input: Vec<u16> = vectors["in"]
        .as_array()
        .expect("a list")
        .iter()
        .map(|word| hex_u32(word.as_str().expect("a hex word")) as u16)
        .collect();
    let expected = hex_list(&vectors["out"]);
    let got: Vec<f32> = input.iter().map(|&half| math::widen_f16(half)).collect();
    assert_bits("f16_to_f32", &expected, &got);
}

/// Every one of the 65 536 binary16 values: a number is exactly `(-1)^s * m * 2^(e - 25)` with the implicit bit
/// (or `m * 2^-24` for a subnormal), an infinity stays one, and a NaN is quiet with its payload shifted up 13 bits.
#[test]
fn widen_f16_is_exact_for_every_input() {
    for half in 0..=u16::MAX {
        let sign = if half & 0x8000 != 0 { -1.0 } else { 1.0 };
        let exponent = i32::from((half >> 10) & 0x1f);
        let mantissa = f64::from(half & 0x3ff);
        let got = math::widen_f16(half);
        match exponent {
            31 if half & 0x3ff == 0 => assert_eq!(f64::from(got), sign * f64::INFINITY),
            31 => {
                let expected =
                    u32::from(half & 0x8000) << 16 | 0x7fc0_0000 | u32::from(half & 0x3ff) << 13;
                assert_eq!(got.to_bits(), expected, "NaN {half:#06x}");
            }
            0 => {
                let value = sign * mantissa * 2f64.powi(-24);
                assert_eq!(f64::from(got).to_bits(), value.to_bits(), "{half:#06x}");
            }
            _ => {
                let value = sign * (1024.0 + mantissa) * 2f64.powi(exponent - 25);
                assert_eq!(f64::from(got).to_bits(), value.to_bits(), "{half:#06x}");
            }
        }
    }
}

/// Part 1, 4.5's seven worked values.
#[test]
fn logf_gives_part_1_worked_values() {
    let table: [(u32, u32); 7] = [
        (0x3380_0000, 0xc185_1592),
        (0x3a83_126f, 0xc0dd_0c55),
        (0x3f00_0000, 0xbf31_7218),
        (0x4000_0000, 0x3f31_7218),
        (0x4040_0000, 0x3f8c_9f54),
        (0x4120_0000, 0x4013_5d8e),
        (0x449a_5000, 0x40e3_ca1b),
    ];
    for (input, expected) in table {
        assert_value("logf", math::logf, f(input), expected);
    }
}

/// Step 1 and 2 of part 1, 4.5: one, zeros, infinity, negatives, NaN and subnormals.
#[test]
fn logf_handles_the_edges() {
    assert_eq!(math::logf(1.0).to_bits(), 0);
    assert_eq!(math::logf(0.0), f32::NEG_INFINITY);
    assert_eq!(math::logf(-0.0), f32::NEG_INFINITY);
    assert_eq!(math::logf(f32::INFINITY), f32::INFINITY);
    for input in [
        -1.0,
        -f32::MIN_POSITIVE,
        -f(1),
        f32::NEG_INFINITY,
        f32::NAN,
        -f32::NAN,
    ] {
        assert!(math::logf(input).is_nan(), "logf({input}) is NaN");
    }
    // Subnormals take the scaled path; each must be the same as the f64 logarithm to within the function's
    // accuracy (its bits are pinned for normal inputs by the sweep; this checks the scaling).
    for bits in [1u32, 2, 3, 0x1234, 0x0040_0000, 0x007f_ffff] {
        let x = f(bits);
        let reference = f64::from(x).ln();
        let got = f64::from(math::logf(x));
        assert!(
            (got - reference).abs() <= reference.abs() * 2e-7,
            "logf({bits:#x}) = {got}, ln = {reference}"
        );
    }
}

/// The reference engine's `logf` over its sweep of 96 257 inputs: every output bit-identical.
#[test]
fn logf_matches_the_reference_engine_sweep() {
    let Some(directory) = golden_dir("logf_matches_the_reference_engine_sweep") else {
        return;
    };
    let read = |name: &str| -> Vec<u32> {
        let path = directory.join("oracle-a/i8x2/model").join(name);
        let bytes = std::fs::read(&path)
            .unwrap_or_else(|error| panic!("cannot read {}: {error}", path.display()));
        assert_eq!(bytes.len() % 4, 0, "{}: not whole words", path.display());
        bytes
            .as_chunks::<4>()
            .0
            .iter()
            .map(|word| u32::from_le_bytes(*word))
            .collect()
    };
    let input = read("logf_sweep.in.u32");
    let expected = read("logf_sweep.out.u32");
    assert_eq!(input.len(), 96_257);
    assert_eq!(expected.len(), input.len());
    let got: Vec<f32> = input.iter().map(|&x| math::logf(f(x))).collect();
    let expected: Vec<f32> = expected.into_iter().map(f).collect();
    assert_bits("logf sweep", &expected, &got);
}

// ---------------------------------------------------------------------------------------------------------------
// The exact software forms, held to this machine's instructions (`f32::mul_add` and `f32::round_ties_even` are
// `fmadd` and `frintn` on AArch64).

/// SplitMix64: random bit patterns for the exhaustive-style tests.
struct Bits(u64);

impl Bits {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    fn word(&mut self) -> u32 {
        (self.next() >> 32) as u32
    }

    /// An `f32` with a random sign and significand and a biased exponent in `exponents`.
    fn with_exponent(&mut self, exponents: std::ops::RangeInclusive<u32>) -> f32 {
        let span = u64::from(exponents.end() - exponents.start() + 1);
        let exponent = exponents.start() + (self.next() % span) as u32;
        f((self.word() & 0x807f_ffff) | (exponent << 23))
    }
}

/// Asserts `fma_portable(a, b, c)` is the hardware's `fma`, bit for bit, or both NaN.
fn check_fma(a: f32, b: f32, c: f32) {
    let expected = a.mul_add(b, c);
    let got = math::fma_portable(a, b, c);
    let same = got.to_bits() == expected.to_bits() || (got.is_nan() && expected.is_nan());
    assert!(
        same,
        "fma_portable({:#010x}, {:#010x}, {:#010x}) = {:#010x}, hardware gives {:#010x}",
        a.to_bits(),
        b.to_bits(),
        c.to_bits(),
        got.to_bits(),
        expected.to_bits()
    );
}

/// Ten million triples of random bit patterns (every exponent, NaNs and infinities among them), and ten million
/// whose addend is near the product's size, where most of the rounding happens.
#[test]
fn fma_portable_is_the_hardware_fma_on_random_triples() {
    let mut random = Bits(0x5eed_0001);
    for _ in 0..10_000_000 {
        check_fma(f(random.word()), f(random.word()), f(random.word()));
    }
    for _ in 0..10_000_000 {
        let a = random.with_exponent(1..=254);
        let b = random.with_exponent(1..=254);
        // The product's biased exponent, about; the addend within 30 binades of it, kept in range.
        let product =
            ((a.to_bits() >> 23) & 0xff) as i64 + ((b.to_bits() >> 23) & 0xff) as i64 - 127;
        let centre = product.clamp(0, 254);
        let low = (centre - 30).max(0) as u32;
        let high = (centre + 30).min(254) as u32;
        check_fma(a, b, random.with_exponent(low..=high));
    }
}

/// Products that cancel the addend exactly or within a few units, and results in the subnormal range.
#[test]
fn fma_portable_is_the_hardware_fma_on_cancellations_and_subnormals() {
    let mut random = Bits(0x5eed_0002);
    for _ in 0..1_000_000 {
        let a = random.with_exponent(1..=254);
        let b = random.with_exponent(1..=254);
        let rounded = a * b;
        if rounded.is_finite() {
            for nudge in -3i32..=3 {
                let c = f(rounded.to_bits().wrapping_add_signed(nudge));
                check_fma(a, b, -c);
                check_fma(-a, b, c);
            }
        }
        // Products below the smallest normal, alone and with a subnormal or tiny normal addend.
        let small_a = random.with_exponent(30..=100);
        let small_b = random.with_exponent(0..=(130 - ((small_a.to_bits() >> 23) & 0xff)).min(127));
        let tiny = f(random.word() & 0x80ff_ffff);
        check_fma(small_a, small_b, tiny);
        check_fma(small_a, small_b, 0.0);
        check_fma(small_a, small_b, -0.0);
        check_fma(small_a, -small_b, f(random.word() & 0x807f_ffff));
    }
}

/// Exact ties and near-ties at every rounding position: `c` of every exponent and both parities, plus a product
/// of half of `c`'s unit in the last place times `(2k + 1)` or times a factor just off 1, the case where rounding
/// the f64 sum to nearest, then to f32, rounds twice and goes wrong.
#[test]
fn fma_portable_is_the_hardware_fma_on_ties() {
    let near_one = [
        1.0,
        f(0x3f80_0001), // 1 + 2^-23
        f(0x3f7f_ffff), // 1 - 2^-24
        f(0x3f7f_fffe), // 1 - 2^-23
        f(0x3f80_0002),
    ];
    let mut random = Bits(0x5eed_0003);
    for exponent in 0..=254u32 {
        for _ in 0..200 {
            let c = f((random.word() & 0x807f_ffff) | (exponent << 23));
            // Half of c's unit in the last place: 2^(e - 151) for a normal c, 2^-150 for a subnormal.
            let half_ulp_exponent = exponent.max(1) as i32 - 151;
            for odd in [1.0f32, 3.0, 5.0, 255.0] {
                for &factor in &near_one {
                    for &also in &near_one {
                        // a * b = odd * factor * also * 2^half_ulp_exponent, split so both are representable.
                        let (a, b) = if half_ulp_exponent >= -126 {
                            (odd * factor, also * 2f32.powi(half_ulp_exponent))
                        } else {
                            (
                                odd * factor * 2f32.powi(-24),
                                also * 2f32.powi(half_ulp_exponent + 24),
                            )
                        };
                        check_fma(a, b, c);
                        check_fma(-a, b, c);
                        check_fma(a, b, -c);
                    }
                }
            }
        }
    }
}

/// The edges: overflow, the largest values, both zeros, infinities and NaN in every position.
#[test]
fn fma_portable_is_the_hardware_fma_on_the_edges() {
    let mut edges = awkward();
    edges.extend([
        -f32::NAN,
        f(0x7f80_0001),
        f(0x7fc0_1234),
        f32::MAX,
        f(0x7f7f_fffe),
        f(0x7f00_0000),
        f(0x3f80_0001),
        2.0,
        0.5,
        f(0x0080_0001),
        f(0x1f80_0000), // 2^-64: its square is 2^-128, subnormal
        f(0x5f80_0000), // 2^64: its square is 2^128, overflow
    ]);
    for &a in &edges {
        for &b in &edges {
            for &c in &edges {
                check_fma(a, b, c);
            }
        }
    }
}

/// Every `f32` bit pattern: `rne_portable` is the hardware's round-to-nearest-even, including the sign of zero,
/// infinities and NaN. Run on all cores, as four billion inputs.
#[test]
fn rne_portable_is_the_hardware_rounding_for_every_f32() {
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
                for word in (t * span)..end {
                    let x = f(word as u32);
                    let expected = x.round_ties_even();
                    let got = math::rne_portable(x);
                    let same =
                        got.to_bits() == expected.to_bits() || (got.is_nan() && expected.is_nan());
                    assert!(
                        same,
                        "rne_portable({word:#010x}) = {:#010x}, hardware gives {:#010x}",
                        got.to_bits(),
                        expected.to_bits()
                    );
                }
            });
        }
    });
}

/// `fma` and `rne` are the functions the kernels call; on this machine they are the instructions, and on every
/// machine they agree with the portable forms.
#[test]
fn fma_and_rne_agree_with_their_portable_forms() {
    let values = random(10_000, 3, 1e6);
    for window in values.windows(3) {
        let [a, b, c] = [window[0], window[1], window[2]];
        assert_eq!(
            math::fma(a, b, c).to_bits(),
            math::fma_portable(a, b, c).to_bits()
        );
        assert_eq!(math::rne(a).to_bits(), math::rne_portable(a).to_bits());
    }
}
