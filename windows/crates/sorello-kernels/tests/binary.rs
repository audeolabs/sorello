//! The `binary` group's contract (part 2, section 4): quantisation and the 1-bit product, at both precisions
//! (ruling E13), on every tier.
//!
//! Four kinds of evidence, in this order: the reference engine's own kernel vectors; the specification's worked
//! examples (8.4) and the cases built to catch a misreading (8.12), each shown to give the right bits and not the
//! misread ones; the too-small rule's `WLAST`, the one place `I8x1` is not `I8x2` without its second component; and
//! every tier against a reference written here from section 4 alone, on inputs that reach every edge, every vector tail
//! and every sub-range.

mod support;

use sorello_kernels::binary::{self, BinaryMatrix, Precision, QuantiseError, Quantised};
use sorello_kernels::math::{fma, rne};
use sorello_kernels::{Matrix, MatrixMut, Split, Tier};
use support::{
    GoldenKernels, across_tiers, assert_bits, bits, finite_awkward, hex_f32, hex_list, random,
    tiers,
};

const PRECISIONS: [Precision; 2] = [Precision::I8x1, Precision::I8x2];

/// `INV1`, `1 / 254` rounded to `f32` (part 2, 4.1).
const INV1: f32 = f32::from_bits(0x3b81_0204);

// ---------------------------------------------------------------------------------------------------------------
// Helpers

/// `x` (`rows` by `cols`, contiguous) quantised on `tier` at `precision`.
fn quantise(
    tier: Tier,
    precision: Precision,
    x: &[f32],
    rows: usize,
    cols: usize,
) -> Result<Quantised, QuantiseError> {
    let mut out = Quantised::new(precision, rows, cols).expect("a small size");
    let x = Matrix::new(x, rows, cols).expect("a contiguous matrix");
    binary::quantise(tier, x, out.as_mut())?;
    Ok(out)
}

/// One row quantised.
fn quantise_row(tier: Tier, precision: Precision, x: &[f32]) -> Quantised {
    quantise(tier, precision, x, 1, x.len()).expect("a finite row")
}

/// Everything a quantisation gives, comparable across tiers: the components and the scales' bits.
#[derive(PartialEq, Debug)]
struct Quantisation {
    q0: Vec<i8>,
    q1: Vec<i8>,
    scales: Vec<u32>,
}

fn observe(q: &Quantised) -> Quantisation {
    Quantisation {
        q0: q.q0().to_vec(),
        q1: q.q1().to_vec(),
        scales: bits(q.scales()),
    }
}

/// `y = x * w^T` on `tier`, for all rows and outputs.
fn project(tier: Tier, x: &Quantised, w: &BinaryMatrix) -> Vec<f32> {
    let mut y = vec![f32::NAN; x.rows() * w.rows()];
    let rows = x.rows_range(0..x.rows()).expect("every row");
    let out = MatrixMut::new(&mut y, x.rows(), w.rows()).expect("y's shape");
    binary::project(tier, rows, w.all(), out).expect("matching shapes");
    y
}

/// A matrix of one output from code bytes and its scale.
fn one_output(codes: &[u8], scale: f32) -> BinaryMatrix {
    BinaryMatrix::new(1, codes.len() * 8, codes.to_vec(), vec![scale]).expect("a valid matrix")
}

/// The weight code (`+1` or `-1`) of output `o`, input `i`, read from the export's bytes as part 1, 2.4 says.
fn code(codes: &[u8], cols: usize, o: usize, i: usize) -> i32 {
    if codes[o * cols / 8 + i / 8] >> (i % 8) & 1 == 1 {
        1
    } else {
        -1
    }
}

/// Part 2, 4.2, written here from the specification alone: one row's `(q0, q1, s)`. `None` for a non-finite row.
fn reference_quantise(precision: Precision, x: &[f32]) -> Option<(Vec<i8>, Vec<i8>, f32)> {
    if x.iter().any(|v| !v.is_finite()) {
        return None;
    }
    let m = x
        .iter()
        .fold(0.0_f32, |m, v| if v.abs() > m { v.abs() } else { m });
    let wlast = match precision {
        Precision::I8x1 => 1.0_f32,
        Precision::I8x2 => 254.0,
    };
    let second = precision == Precision::I8x2;
    if m == 0.0 || ((127.0 / m) * wlast).is_infinite() {
        let q1 = if second { vec![0; x.len()] } else { vec![] };
        return Some((vec![0; x.len()], q1, 0.0));
    }
    let inv = 127.0 / m;
    let s = m / 127.0;
    let mult1 = inv * 254.0;
    let mut q0 = Vec::new();
    let mut q1 = Vec::new();
    for &v in x {
        let c0 = rne(v * inv).clamp(-127.0, 127.0);
        q0.push(c0 as i8);
        if second {
            let r = fma(-c0, s, v);
            q1.push(rne(r * mult1).clamp(-127.0, 127.0) as i8);
        }
    }
    Some((q0, q1, s))
}

/// Part 2, 4.3, written here from the specification alone: `y[t][o]` from the quantised rows and the export's
/// bytes, every code unpacked one at a time.
fn reference_project(x: &Quantised, codes: &[u8], scale: &[f32]) -> Vec<f32> {
    let cols = x.cols();
    let mut y = Vec::new();
    for t in 0..x.rows() {
        for (o, &scale) in scale.iter().enumerate() {
            let dot = |q: &[i8]| -> i32 {
                (0..cols)
                    .map(|i| q[t * cols + i] as i32 * code(codes, cols, o, i))
                    .sum()
            };
            let acc = match x.precision() {
                Precision::I8x1 => fma(dot(x.q0()) as f32, 1.0, 0.0),
                Precision::I8x2 => {
                    let acc = fma(dot(x.q1()) as f32, INV1, 0.0);
                    fma(dot(x.q0()) as f32, 1.0, acc)
                }
            };
            y.push((acc * scale) * x.scales()[t]);
        }
    }
    y
}

/// Deterministic bytes: the high bits of part 2 example 8.6's generator.
fn random_bytes(count: usize, seed: u64) -> Vec<u8> {
    let mut state = seed;
    (0..count)
        .map(|_| {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            (state >> 56) as u8
        })
        .collect()
}

/// A row of `cols` values of one of seven kinds, chosen by `kind`: plain random; random with every finite edge
/// value spliced in; all zeros of both signs; one huge value among small ones; ties for the first component
/// (`m = 127`, so `inv = 1`); a maximum in the band where only `I8x1` quantises; and the specification's cubed
/// random values with outliers.
fn activation_row(kind: usize, cols: usize, seed: u64) -> Vec<f32> {
    let mut row = random(cols, seed, 1.0);
    match kind % 7 {
        0 => {}
        1 => {
            let edges = finite_awkward();
            for (i, value) in row.iter_mut().enumerate() {
                if i % 5 == 2 {
                    *value = edges[(i / 5 + seed as usize) % edges.len()];
                }
            }
        }
        2 => {
            for (i, value) in row.iter_mut().enumerate() {
                *value = if i % 3 == 0 { -0.0 } else { 0.0 };
            }
        }
        3 => {
            let at = seed as usize % cols;
            row[at] = if seed.is_multiple_of(2) {
                3.0e38
            } else {
                -1.0e30
            };
        }
        4 => {
            for (i, value) in row.iter_mut().enumerate() {
                *value = (*value * 126.0).round() + if i % 2 == 0 { 0.5 } else { -0.5 };
            }
            row[seed as usize % cols] = -127.0;
        }
        5 => {
            for value in row.iter_mut() {
                *value *= 1.0e-36;
            }
        }
        _ => {
            for (i, value) in row.iter_mut().enumerate() {
                *value = *value * *value * *value * if i % 97 == 13 { 800.0 } else { 40.0 };
            }
        }
    }
    row
}

/// `rows` activation rows, the kinds cycling.
fn activations(rows: usize, cols: usize, seed: u64) -> Vec<f32> {
    (0..rows)
        .flat_map(|t| activation_row(t + seed as usize, cols, seed * 1000 + t as u64))
        .collect()
}

/// `outputs` scales: mostly small of both signs, with zeros, a subnormal and a large one mixed in.
fn scales(outputs: usize, seed: u64) -> Vec<f32> {
    let mut values = random(outputs, seed, 0.05);
    let edges = [0.0, -0.0, f32::from_bits(3), -2.0e30, 1.0];
    for (i, value) in values.iter_mut().enumerate() {
        if i % 11 == 4 {
            *value = edges[(i / 11) % edges.len()];
        }
    }
    values
}

// ---------------------------------------------------------------------------------------------------------------
// The reference engine's own vectors

/// `quantize`'s `ties`, `general`, `too_small` and `projection_x` cases, `.n1` at `I8x1` and `.n2` at `I8x2`: every
/// component and the scale, bit for bit, on every tier.
#[test]
fn quantise_matches_the_reference_engine() {
    let Some(golden) = GoldenKernels::load("quantise_matches_the_reference_engine") else {
        return;
    };
    let cases = golden.output("quantize");
    for case in ["ties", "general", "too_small", "projection_x"] {
        for (suffix, precision) in [("n1", Precision::I8x1), ("n2", Precision::I8x2)] {
            let name = format!("{case}.{suffix}");
            let vector = &cases[&name];
            let x = hex_list(&vector["x"]);
            let components: Vec<Vec<i8>> = vector["q"]
                .as_array()
                .unwrap_or_else(|| panic!("{name}: no q"))
                .iter()
                .map(|component| {
                    component
                        .as_array()
                        .unwrap_or_else(|| panic!("{name}: a component is not a list"))
                        .iter()
                        .map(|q| q.as_i64().expect("an integer") as i8)
                        .collect()
                })
                .collect();
            assert_eq!(components.len(), precision.components(), "{name}");
            let scale = hex_f32(vector["scale"].as_str().expect("a hex word"));
            for tier in tiers() {
                let what = format!("{name} on {}", tier.name());
                let got = quantise_row(tier, precision, &x);
                assert_eq!(got.q0(), components[0].as_slice(), "{what}: q0");
                match precision {
                    Precision::I8x1 => assert!(got.q1().is_empty(), "{what}: q1"),
                    Precision::I8x2 => {
                        assert_eq!(got.q1(), components[1].as_slice(), "{what}: q1")
                    }
                }
                assert_bits(&format!("{what}: s"), &[scale], got.scales());
            }
        }
    }
}

/// `projection_8_4`: the reference engine's one output of example 8.4's projection at `I8x2`.
#[test]
fn projection_matches_the_reference_engine() {
    let Some(golden) = GoldenKernels::load("projection_matches_the_reference_engine") else {
        return;
    };
    let expected = hex_f32(
        golden.output("projection_8_4")["y0"]
            .as_str()
            .expect("a hex word"),
    );
    assert_eq!(expected.to_bits(), 0x3daf_1914);
    let x = hex_list(&golden.output("quantize")["projection_x.n2"]["x"]);
    let w = one_output(&[0x8d], f32::from_bits(0x3cc0_0000));
    for tier in tiers() {
        let q = quantise_row(tier, Precision::I8x2, &x);
        assert_bits(
            &format!("projection_8_4 on {}", tier.name()),
            &[expected],
            &project(tier, &q, &w),
        );
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Part 2, 8.4: the worked examples

/// Asserts that `x` quantises at `precision` to `q0`, `q1` (empty at `I8x1`) and the scale with bits `s`, on every
/// tier.
fn assert_quantises(what: &str, precision: Precision, x: &[f32], q0: &[i8], q1: &[i8], s: u32) {
    for tier in tiers() {
        let what = format!("{what} at {precision:?} on {}", tier.name());
        let got = quantise_row(tier, precision, x);
        assert_eq!(got.q0(), q0, "{what}: q0");
        match precision {
            Precision::I8x1 => assert!(got.q1().is_empty(), "{what}: q1"),
            Precision::I8x2 => assert_eq!(got.q1(), q1, "{what}: q1"),
        }
        assert_eq!(got.scales()[0].to_bits(), s, "{what}: s");
    }
}

/// Ties go to even in the first component, and the half step becomes `±127` in the second.
#[test]
fn example_ties_and_the_second_component() {
    let x = [
        127.0, 0.5, 1.5, 2.5, -0.5, -2.5, 126.5, -127.0, 0.25, 0.75, 3.0, -3.0, 63.5, 64.5, 0.0,
        -0.0,
    ];
    let q0 = [127, 0, 2, 2, 0, -2, 126, -127, 0, 1, 3, -3, 64, 64, 0, 0];
    let q1 = [
        0, 127, -127, 127, -127, -127, 127, 0, 64, -64, 0, 0, -127, 127, 0, 0,
    ];
    for precision in PRECISIONS {
        assert_quantises("ties", precision, &x, &q0, &q1, 0x3f80_0000);
    }
}

/// A general scale: `m = 3`, `s = m / 127`.
#[test]
fn example_a_general_scale() {
    let x = [3.0, 1.0, -1.0, 0.1, -2.9, 1.5, 0.0, 2.0];
    let q0 = [127, 42, -42, 4, -123, 64, 0, 85];
    let q1 = [0, 85, -85, 59, 59, -127, 0, -85];
    for precision in PRECISIONS {
        assert_quantises("general", precision, &x, &q0, &q1, 0x3cc1_8306);
    }
}

/// Too small at `I8x2` only: `127 / m` is finite, `(127 / m) * 254` is not.
#[test]
fn example_too_small_where_the_precisions_part() {
    let x = [f32::from_bits(0x0554_ad2e), f32::from_bits(0x84d4_ad2e)];
    assert_quantises(
        "too small",
        Precision::I8x1,
        &x,
        &[127, -63],
        &[],
        0x01d6_59e2,
    );
    assert_quantises("too small", Precision::I8x2, &x, &[0, 0], &[0, 0], 0);
}

/// All zeros at both precisions: `127 / m` itself is infinite.
#[test]
fn example_all_zeros_at_both_precisions() {
    let x = [f32::from_bits(0x0100_0000), f32::from_bits(0x8080_0000)];
    for precision in PRECISIONS {
        assert_quantises("too small", precision, &x, &[0, 0], &[0, 0], 0);
    }
}

/// One full projection output (`K = 8`, codes from byte `0x8d`) at both precisions, with its intermediate values.
#[test]
fn example_one_full_projection_output() {
    let x = [0.9, -0.35, 0.02, 1.27, -1.27, 0.5, -0.0049, 0.333];
    let q0 = [90, -35, 2, 127, -127, 50, 0, 33];
    let q1 = [0, 0, 0, 0, 0, 0, -124, 76];
    let w = one_output(&[0x8d], f32::from_bits(0x3cc0_0000));
    for (precision, y) in [
        (Precision::I8x1, 0x3dae_b852),
        (Precision::I8x2, 0x3daf_1914),
    ] {
        assert_quantises("projection", precision, &x, &q0, &q1, 0x3c23_d70a);
        for tier in tiers() {
            let q = quantise_row(tier, precision, &x);
            assert_bits(
                &format!("projection at {precision:?} on {}", tier.name()),
                &[f32::from_bits(y)],
                &project(tier, &q, &w),
            );
        }
    }
}

/// Example 8.2: byte `0x8d` holds codes `+1, -1, +1, +1, -1, -1, -1, +1`, least significant bit first. Seen through
/// the product: with `m = 127` and `scale = 1`, `y` is the dot product itself, and a one-hot row reads one code.
#[test]
fn codes_are_read_least_significant_bit_first() {
    let codes = [1.0, -1.0, 1.0, 1.0, -1.0, -1.0, -1.0, 1.0];
    let w = one_output(&[0x8d], 1.0);
    for precision in PRECISIONS {
        for (i, expected) in codes.iter().enumerate() {
            let mut x = [0.0; 8];
            x[i] = 127.0;
            for tier in tiers() {
                let q = quantise_row(tier, precision, &x);
                assert_bits(
                    &format!("code {i} at {precision:?} on {}", tier.name()),
                    &[127.0 * expected],
                    &project(tier, &q, &w),
                );
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Part 2, 8.12: cases that catch a misreading of section 4

/// `I8x1`, output order: `y = (acc * scale) * s`. The row `1.27, 1.2` gives `q0 = 127, 120` and `s = 0.01`; codes
/// `+1, -1` make `d0 = 7`.
#[test]
fn misreading_the_output_order_at_i8x1() {
    let x = [1.27, 1.2, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0];
    let scale = f32::from_bits(0x3cc0_0000);
    let w = one_output(&[0b0000_0001], scale);
    let s = f32::from_bits(0x3c23_d70a);
    let wrong = (7.0 * s) * scale;
    assert_eq!(wrong.to_bits(), 0x3ad7_0a3e);
    for tier in tiers() {
        let q = quantise_row(tier, Precision::I8x1, &x);
        assert_eq!(q.q0(), [127, 120, 0, 0, 0, 0, 0, 0], "the premise: q0");
        assert_eq!(q.scales()[0].to_bits(), s.to_bits(), "the premise: s");
        let y = project(tier, &q, &w);
        assert_eq!(y[0].to_bits(), 0x3ad7_0a3d, "on {}", tier.name());
        assert_ne!(y[0].to_bits(), wrong.to_bits());
    }
}

/// `I8x2`, output order. The row is built so that `q0 = 127, 127, 46` and `q1 = 0, -125, 0`, all with code `+1`:
/// `d0 = 300`, `d1 = -125`, `s = 0.01`.
#[test]
fn misreading_the_output_order_at_i8x2() {
    let x = [1.27, 1.265_078_7, 0.46, 0.0, 0.0, 0.0, 0.0, 0.0];
    let scale = f32::from_bits(0x3cc0_0000);
    let w = one_output(&[0b0000_0111], scale);
    let s = f32::from_bits(0x3c23_d70a);
    let acc = fma(300.0, 1.0, fma(-125.0, INV1, 0.0));
    assert_eq!(acc.to_bits(), 0x4395_c102);
    let wrong = (acc * s) * scale;
    assert_eq!(wrong.to_bits(), 0x3d8f_c386);
    for tier in tiers() {
        let q = quantise_row(tier, Precision::I8x2, &x);
        assert_eq!(q.q0(), [127, 127, 46, 0, 0, 0, 0, 0], "the premise: q0");
        assert_eq!(q.q1(), [0, -125, 0, 0, 0, 0, 0, 0], "the premise: q1");
        assert_eq!(q.scales()[0].to_bits(), s.to_bits(), "the premise: s");
        let y = project(tier, &q, &w);
        assert_eq!(y[0].to_bits(), 0x3d8f_c387, "on {}", tier.name());
        assert_ne!(y[0].to_bits(), wrong.to_bits());
    }
}

/// `I8x2`, combining the components: two fused steps from `+0`, not one fused `fma(d1, INV1, d0)`. With `m = 127`
/// (`s = 1`) and `scale = 1`, `y` is `acc`; codes `-1, +1, +1` make `d0 = -127 + 127 + 8 = 8` and `d1 = 125`.
#[test]
fn misreading_the_combination_of_components() {
    let x = [127.0, 127.0, 8.0 + 125.0 / 254.0, 0.0, 0.0, 0.0, 0.0, 0.0];
    let w = one_output(&[0b0000_0110], 1.0);
    let wrong = fma(125.0, INV1, 8.0);
    assert_eq!(wrong.to_bits(), 0x4107_dfbf);
    for tier in tiers() {
        let q = quantise_row(tier, Precision::I8x2, &x);
        assert_eq!(q.q0(), [127, 127, 8, 0, 0, 0, 0, 0], "the premise: q0");
        assert_eq!(q.q1(), [0, 0, 125, 0, 0, 0, 0, 0], "the premise: q1");
        assert_eq!(q.scales()[0], 1.0, "the premise: s");
        let y = project(tier, &q, &w);
        assert_eq!(y[0].to_bits(), 0x4107_dfc0, "on {}", tier.name());
        assert_ne!(y[0].to_bits(), wrong.to_bits());
    }
}

/// Both precisions: the first component multiplies by `inv`, never divides by `s`.
#[test]
fn misreading_the_first_component_as_a_division() {
    let rows: [([u32; 2], [i8; 2], i8); 2] = [
        ([0x3ff6_3d1c, 0xbfa3_d604], [127, -85], -84),
        ([0x3f93_c2dc, 0x3e8d_f19d], [127, 30], 31),
    ];
    for (row, q0, wrong) in rows {
        let x = row.map(f32::from_bits);
        let s = x[0].abs() / 127.0;
        assert_eq!(rne(x[1] / s) as i8, wrong, "the misreading");
        for precision in PRECISIONS {
            for tier in tiers() {
                let q = quantise_row(tier, precision, &x);
                assert_eq!(q.q0(), q0, "at {precision:?} on {}", tier.name());
            }
        }
    }
    // The too-small row of 8.4 at `I8x1` tells them apart too.
    let x = [f32::from_bits(0x0554_ad2e), f32::from_bits(0x84d4_ad2e)];
    let s = f32::from_bits(0x01d6_59e2);
    assert_eq!(rne(x[1] / s) as i8, -64, "the misreading");
    for tier in tiers() {
        assert_eq!(quantise_row(tier, Precision::I8x1, &x).q0(), [127, -63]);
    }
}

/// Both precisions: `s` is `m / 127`, not `1 / inv`.
#[test]
fn misreading_the_scale_as_a_reciprocal() {
    let m = f32::from_bits(0x4061_a92e);
    assert_eq!((1.0 / (127.0 / m)).to_bits(), 0x3ce3_700d, "the misreading");
    for precision in PRECISIONS {
        for tier in tiers() {
            for x in [[m, 1.0], [-m, -0.5]] {
                let q = quantise_row(tier, precision, &x);
                assert_eq!(
                    q.scales()[0].to_bits(),
                    0x3ce3_700e,
                    "at {precision:?} on {}",
                    tier.name()
                );
            }
        }
    }
}

/// `I8x1`: the too-small test multiplies by `WLAST = 1`. Testing with `* 254`, as at `I8x2`, zeroes this row.
#[test]
fn misreading_the_too_small_threshold_at_i8x1() {
    let x = [f32::from_bits(0x0554_ad2e), f32::from_bits(0x84d4_ad2e)];
    assert!(((127.0 / x[0]) * 254.0_f32).is_infinite(), "the misreading");
    assert_quantises("WLAST", Precision::I8x1, &x, &[127, -63], &[], 0x01d6_59e2);
}

/// `I8x2`: the residual is fused, `fma(-q0, s, x)`, not `x - q0 * s`.
#[test]
fn misreading_the_residual_as_unfused() {
    let x = [f32::from_bits(0x3f98_f75c), f32::from_bits(0x3f5e_86ae)];
    let inv = 127.0 / x[0];
    let s = x[0] / 127.0;
    let mult1 = inv * 254.0;
    assert_eq!(
        [inv.to_bits(), s.to_bits(), mult1.to_bits()],
        [0x42d4_8b2b, 0x3c1a_2bb3, 0x46d2_e215]
    );
    assert_eq!(fma(-92.0, s, x[1]).to_bits(), 0x3b67_dcb0, "the residual");
    let unfused = x[1] - 92.0 * s;
    assert_eq!(unfused.to_bits(), 0x3b67_dd00, "the misreading");
    assert_eq!(rne(unfused * mult1), 96.0, "the misreading");
    assert_quantises(
        "fused residual",
        Precision::I8x2,
        &x,
        &[127, 92],
        &[0, 95],
        s.to_bits(),
    );
}

/// `I8x2`: the second component is `rne(r * mult1)` with `mult1 = inv * 254` computed once, not `(r * inv) * 254`.
#[test]
fn misreading_the_second_multiplier() {
    let x = [f32::from_bits(0x3f07_2bb8), f32::from_bits(0xbe38_c01c)];
    let inv = 127.0 / x[0];
    let s = x[0] / 127.0;
    let mult1 = inv * 254.0;
    assert_eq!(
        [inv.to_bits(), s.to_bits(), mult1.to_bits()],
        [0x4370_867e, 0x3b88_3c30, 0x476e_a571]
    );
    let r = fma(43.0, s, x[1]);
    assert_eq!(r.to_bits(), 0xbad7_9dc0, "the residual");
    assert_eq!(rne((r * inv) * 254.0), -101.0, "the misreading");
    assert_eq!(
        rne((x[1] - -43.0 * s) * mult1),
        -101.0,
        "the unfused misreading"
    );
    assert_quantises(
        "mult1",
        Precision::I8x2,
        &x,
        &[127, -43],
        &[0, -100],
        s.to_bits(),
    );
}

// ---------------------------------------------------------------------------------------------------------------
// The too-small rule and WLAST

/// A row whose maximum lies between about 3.73e-37 and 9.5e-35 is quantised normally at `I8x1`, its subnormal `s`
/// kept, and is all zeros at `I8x2`; below 3.73e-37 it is all zeros at both.
#[test]
fn wlast_separates_the_precisions() {
    for m in [1.0e-36_f32, 5.0e-36, 2.0e-35, 9.0e-35] {
        let x = [m * 0.25, -m, m * 0.4];
        let (q0, _, s) = reference_quantise(Precision::I8x1, &x).expect("finite");
        assert_eq!(q0, [32, -127, 51]);
        for tier in tiers() {
            let one = quantise_row(tier, Precision::I8x1, &x);
            assert_eq!(one.q0(), q0, "m = {m:e} at I8x1 on {}", tier.name());
            assert_eq!(one.scales()[0].to_bits(), s.to_bits());
            assert_eq!(s.to_bits(), (m / 127.0).to_bits());
            let two = quantise_row(tier, Precision::I8x2, &x);
            assert_eq!(
                observe(&two),
                Quantisation {
                    q0: vec![0; 3],
                    q1: vec![0; 3],
                    scales: vec![0],
                }
            );
        }
    }
    let one = quantise_row(Tier::SCALAR, Precision::I8x1, &[1.0e-36]);
    assert!(one.scales()[0].is_subnormal(), "s is kept subnormal");
    for m in [3.7e-37_f32, 1.0e-37, 1.0e-40, f32::from_bits(1)] {
        for precision in PRECISIONS {
            for tier in tiers() {
                let q = quantise_row(tier, precision, &[m, -m * 0.5]);
                assert!(q.q0().iter().chain(q.q1()).all(|&v| v == 0), "m = {m:e}");
                assert_eq!(q.scales()[0].to_bits(), 0, "m = {m:e}: s is +0");
            }
        }
    }
}

/// Exactly at each threshold, over the 200 floats either side of it: a row is all zeros with `s = +0` exactly when
/// `(127 / m) * WLAST` is infinite.
#[test]
fn the_too_small_threshold_is_exact() {
    for (precision, wlast) in [(Precision::I8x1, 1.0_f32), (Precision::I8x2, 254.0)] {
        let edge = 127.0 / (f32::MAX / wlast);
        for step in -200_i32..=200 {
            let m = f32::from_bits((edge.to_bits() as i32 + step) as u32);
            let zero = ((127.0 / m) * wlast).is_infinite();
            for tier in tiers() {
                let q = quantise_row(tier, precision, &[-m, m * 0.75]);
                let all_zero =
                    q.q0().iter().chain(q.q1()).all(|&v| v == 0) && q.scales()[0].to_bits() == 0;
                assert_eq!(all_zero, zero, "m = {:#010x} at {precision:?}", m.to_bits());
                if !zero {
                    assert_eq!(q.q0()[0], -127);
                }
            }
        }
    }
}

/// A too-small row projects to `+0` where the output's scale is positive and `-0` where it is negative, at both
/// precisions.
#[test]
fn a_too_small_row_projects_to_signed_zeros() {
    let cols = 16;
    let w = BinaryMatrix::new(
        4,
        cols,
        random_bytes(4 * cols / 8, 3),
        vec![0.5, -0.25, 3.0e-41, -7.0],
    )
    .expect("a valid matrix");
    let rows = [
        vec![0.0; cols],
        vec![-0.0; cols],
        (0..cols).map(|i| i as f32 * 1.0e-39).collect(),
    ];
    for precision in PRECISIONS {
        for row in &rows {
            for tier in tiers() {
                let q = quantise_row(tier, precision, row);
                assert_bits(
                    &format!("too small at {precision:?} on {}", tier.name()),
                    &[0.0, -0.0, 0.0, -0.0],
                    &project(tier, &q, &w),
                );
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Failures and shapes

/// A NaN or an infinity anywhere, in any row, fails the call, on every tier and at both precisions.
#[test]
fn a_non_finite_value_fails_the_call() {
    for cols in [1, 3, 4, 8, 15, 16, 17, 31, 32, 33, 63, 64, 65, 128, 1024] {
        for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            for row in 0..3 {
                for at in [0, cols / 2, cols - 1] {
                    let mut x = activations(3, cols, 5);
                    x[row * cols + at] = bad;
                    for precision in PRECISIONS {
                        for tier in tiers() {
                            assert_eq!(
                                quantise(tier, precision, &x, 3, cols).err(),
                                Some(QuantiseError::NonFinite),
                                "{bad} in row {row} at {at} of {cols}, {precision:?} on {}",
                                tier.name()
                            );
                        }
                    }
                }
            }
        }
    }
    // Checked first: a row that would otherwise be all zeros still fails.
    for tier in tiers() {
        let x = [0.0, 0.0, f32::NAN, 0.0];
        assert_eq!(
            quantise(tier, Precision::I8x2, &x, 1, 4).err(),
            Some(QuantiseError::NonFinite)
        );
    }
}

/// The extremes of the finite range quantise: `m = f32::MAX` is not too small and nothing overflows.
#[test]
fn the_largest_finite_values_quantise() {
    let x = [f32::MAX, f32::MIN, 1.0, f32::MAX / 254.0];
    for precision in PRECISIONS {
        let expected = reference_quantise(precision, &x).expect("finite");
        for tier in tiers() {
            let q = quantise_row(tier, precision, &x);
            assert_eq!(q.q0(), expected.0);
            assert_eq!(q.q1(), expected.1);
            assert_eq!(q.scales()[0].to_bits(), expected.2.to_bits());
            assert_eq!(&q.q0()[..2], [127, -127]);
        }
    }
}

#[test]
fn a_binary_matrix_refuses_bad_sizes() {
    assert!(BinaryMatrix::new(1, 8, vec![0], vec![1.0]).is_ok());
    assert!(BinaryMatrix::new(0, 8, vec![], vec![]).is_err(), "no rows");
    assert!(
        BinaryMatrix::new(1, 0, vec![], vec![1.0]).is_err(),
        "no columns"
    );
    assert!(
        BinaryMatrix::new(1, 12, vec![0, 0], vec![1.0]).is_err(),
        "not a multiple of 8"
    );
    assert!(
        BinaryMatrix::new(2, 16, vec![0; 3], vec![1.0; 2]).is_err(),
        "too few bytes"
    );
    assert!(
        BinaryMatrix::new(2, 16, vec![0; 5], vec![1.0; 2]).is_err(),
        "too many bytes"
    );
    assert!(
        BinaryMatrix::new(2, 16, vec![0; 4], vec![1.0]).is_err(),
        "too few scales"
    );
    assert!(
        BinaryMatrix::new(2, 16, vec![0; 4], vec![1.0; 3]).is_err(),
        "too many scales"
    );
    assert!(
        BinaryMatrix::new(usize::MAX, 16, vec![], vec![]).is_err(),
        "the size overflows"
    );
    let w = BinaryMatrix::new(3, 16, vec![0; 6], vec![1.0; 3]).expect("valid");
    assert_eq!((w.rows(), w.cols()), (3, 16));
    assert_eq!(w.outputs(1..3).map(|rows| rows.rows()), Some(2));
    assert_eq!(w.outputs(3..3).map(|rows| rows.rows()), Some(0));
    assert!(w.outputs(2..4).is_none());
}

/// The widest matrix is [`binary::MAX_COLS`] inputs, where every dot product still converts to `f32` exactly: at
/// that width a row of `127`s against codes of `+1` gives `d = 127 * MAX_COLS`, and one value of `126` makes `d`
/// odd, both exact on every tier at both precisions. One step wider is refused.
#[test]
fn the_widest_matrix_converts_exactly_and_a_wider_one_is_refused() {
    let cols = binary::MAX_COLS;
    assert!(
        127 * cols <= 1 << 24,
        "the premise: every d of this width converts exactly"
    );
    assert!(
        127 * (cols + 8) > 1 << 24,
        "the premise: one step wider would not"
    );
    assert!(
        BinaryMatrix::new(1, cols + 8, vec![0xff; cols / 8 + 1], vec![1.0]).is_err(),
        "one step wider"
    );
    let w = BinaryMatrix::new(1, cols, vec![0xff; cols / 8], vec![1.0]).expect("the widest matrix");
    let mut x = vec![127.0f32; cols];
    for (case, expected) in [(0, 127 * cols), (1, 127 * cols - 1)] {
        if case == 1 {
            x[cols / 2] = 126.0;
        }
        assert!(expected < 1 << 24);
        for precision in PRECISIONS {
            for tier in tiers() {
                let q = quantise(tier, precision, &x, 1, cols).expect("a finite row");
                assert_eq!(q.scales()[0], 1.0, "the premise: s = 1");
                let y = project(tier, &q, &w);
                assert_eq!(
                    y[0],
                    expected as f32,
                    "d = {expected} at {precision:?} on {}",
                    tier.name()
                );
                assert_eq!(y[0] as usize, expected, "exact");
            }
        }
    }
}

#[test]
fn quantised_rows_refuse_bad_sizes() {
    // Buffers no allocation can hold are refused, not panicked on: `rows` scales of four bytes each.
    assert!(Quantised::new(Precision::I8x1, usize::MAX, 0).is_err());
    assert!(Quantised::new(Precision::I8x1, usize::MAX / 4, 0).is_err());
    assert!(Quantised::new(Precision::I8x2, 1, usize::MAX / 2 + 1).is_err());
    assert!(Quantised::new(Precision::I8x2, usize::MAX, 2).is_err());
    let q = Quantised::new(Precision::I8x2, 3, 8).expect("valid");
    assert_eq!(
        (q.rows(), q.cols(), q.q0().len(), q.q1().len()),
        (3, 8, 24, 24)
    );
    let q1 = Quantised::new(Precision::I8x1, 3, 8).expect("valid");
    assert_eq!((q1.q0().len(), q1.q1().len()), (24, 0));
    assert!(q.rows_range(1..4).is_none());
    assert_eq!(q.rows_range(3..3).map(|rows| rows.rows()), Some(0));
}

#[test]
fn quantise_and_project_refuse_mismatched_shapes() {
    let x = vec![1.0; 6 * 8];
    for tier in tiers() {
        let mut out = Quantised::new(Precision::I8x1, 6, 16).expect("valid");
        let matrix = Matrix::new(&x, 6, 8).expect("valid");
        assert!(matches!(
            binary::quantise(tier, matrix, out.as_mut()),
            Err(QuantiseError::Shape(_))
        ));
        let mut out = Quantised::new(Precision::I8x1, 5, 8).expect("valid");
        assert!(matches!(
            binary::quantise(tier, matrix, out.as_mut()),
            Err(QuantiseError::Shape(_))
        ));

        let q = Quantised::new(Precision::I8x2, 2, 16).expect("valid");
        let w = BinaryMatrix::new(3, 16, vec![0; 6], vec![1.0; 3]).expect("valid");
        let narrow = BinaryMatrix::new(3, 8, vec![0; 3], vec![1.0; 3]).expect("valid");
        let mut y = vec![0.0; 2 * 3];
        let all = || q.rows_range(0..2).expect("rows");
        let good = binary::project(tier, all(), w.all(), MatrixMut::new(&mut y, 2, 3).unwrap());
        assert!(good.is_ok());
        assert!(
            binary::project(
                tier,
                all(),
                narrow.all(),
                MatrixMut::new(&mut y, 2, 3).unwrap()
            )
            .is_err()
        );
        assert!(
            binary::project(tier, all(), w.all(), MatrixMut::new(&mut y, 3, 2).unwrap()).is_err()
        );
        assert!(
            binary::project(
                tier,
                all(),
                w.outputs(0..2).unwrap(),
                MatrixMut::new(&mut y, 2, 3).unwrap()
            )
            .is_err()
        );
        let mut empty: Vec<f32> = vec![];
        assert!(
            binary::project(
                tier,
                q.rows_range(1..1).unwrap(),
                w.all(),
                MatrixMut::new(&mut empty, 0, 3).unwrap()
            )
            .is_ok(),
            "no rows is no work"
        );
        assert!(
            binary::project(
                tier,
                all(),
                w.outputs(2..2).unwrap(),
                MatrixMut::new(&mut empty, 2, 0).unwrap()
            )
            .is_ok(),
            "no outputs is no work"
        );
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Every tier against the specification, and against each other

/// Quantises and projects `rows` by `outputs` by `cols` on every tier at `precision`; asserts every tier gives the
/// reference's components, scales and outputs, bit for bit.
fn check(precision: Precision, rows: usize, cols: usize, outputs: usize, seed: u64) {
    let what = format!("{precision:?}, R = {rows}, K = {cols}, O = {outputs}");
    let x = activations(rows, cols, seed);
    let codes = random_bytes(outputs * cols / 8, seed ^ 0x5eed);
    let scale = scales(outputs, seed + 1);
    let w = BinaryMatrix::new(outputs, cols, codes.clone(), scale.clone()).expect("valid");

    let (quantised, y) = across_tiers(&what, |tier| {
        let q = quantise(tier, precision, &x, rows, cols).expect("finite");
        let y = bits(&project(tier, &q, &w));
        (observe(&q), y)
    });
    let q = quantise(Tier::SCALAR, precision, &x, rows, cols).expect("finite");
    for t in 0..rows {
        let (q0, q1, s) =
            reference_quantise(precision, &x[t * cols..(t + 1) * cols]).expect("finite");
        assert_eq!(
            &quantised.q0[t * cols..(t + 1) * cols],
            q0,
            "{what}: row {t} q0"
        );
        if precision == Precision::I8x2 {
            assert_eq!(
                &quantised.q1[t * cols..(t + 1) * cols],
                q1,
                "{what}: row {t} q1"
            );
        }
        assert_eq!(quantised.scales[t], s.to_bits(), "{what}: row {t} s");
    }
    assert!(precision == Precision::I8x2 || quantised.q1.is_empty());
    let expected = reference_project(&q, &codes, &scale);
    let got: Vec<f32> = y.into_iter().map(f32::from_bits).collect();
    assert_bits(&what, &expected, &got);
}

/// Every `K` from 8 to 256 in steps of 8 (every tail of the code layout), every `R` from 1 to 9 and 23, and output
/// counts cycling through 1 to 67.
#[test]
fn every_tier_matches_the_specification_on_small_shapes() {
    for precision in PRECISIONS {
        let mut outputs = 1;
        for cols in (8..=256).step_by(8) {
            for rows in (1..=9).chain([23]) {
                check(precision, rows, cols, outputs, (cols * 31 + rows) as u64);
                outputs = outputs % 67 + 1;
            }
        }
    }
}

/// Every output count from 1 to 67, past one block of 128 inputs and inside one.
#[test]
fn every_tier_matches_the_specification_on_every_output_count() {
    for precision in PRECISIONS {
        for outputs in 1..=67 {
            for (rows, cols) in [(5, 136), (4, 64), (6, 256)] {
                check(
                    precision,
                    rows,
                    cols,
                    outputs,
                    outputs as u64 * 7 + cols as u64,
                );
            }
        }
    }
}

/// The engine's sizes: `K` of 1024 and 4096, `R` up to 188, and 1024 to 4096 outputs.
#[test]
fn every_tier_matches_the_specification_on_the_engines_shapes() {
    for precision in PRECISIONS {
        for (rows, cols, outputs) in [
            (188, 1024, 12),
            (2, 4096, 4096),
            (9, 1024, 1024),
            (5, 1024, 2048),
            (23, 4096, 67),
        ] {
            check(
                precision,
                rows,
                cols,
                outputs,
                (rows + cols + outputs) as u64,
            );
        }
    }
}

/// A sub-range of rows and of outputs, written into a strided view, gives exactly those rows and columns of the
/// whole product, and writes nothing outside the view.
#[test]
fn sub_ranges_give_the_same_bits_as_the_whole() {
    let (rows, cols, outputs) = (11, 136, 29);
    let x = activations(rows, cols, 77);
    let w = BinaryMatrix::new(
        outputs,
        cols,
        random_bytes(outputs * cols / 8, 78),
        scales(outputs, 79),
    )
    .expect("valid");
    for precision in PRECISIONS {
        for (row_range, output_range) in [
            (0..11, 0..29),
            (3..10, 5..17),
            (10..11, 28..29),
            (1..5, 0..13),
        ] {
            let what = format!("{precision:?}, rows {row_range:?}, outputs {output_range:?}");
            across_tiers(&what, |tier| {
                let q = quantise(tier, precision, &x, rows, cols).expect("finite");
                let whole = project(tier, &q, &w);
                let (r, o) = (row_range.len(), output_range.len());
                let stride = o + 3;
                let sentinel = f32::from_bits(0x7fc0_1234);
                let mut data = vec![sentinel; (r - 1) * stride + o + 2];
                let view = MatrixMut::strided(&mut data, r, o, stride).expect("fits");
                binary::project(
                    tier,
                    q.rows_range(row_range.clone()).expect("rows"),
                    w.outputs(output_range.clone()).expect("outputs"),
                    view,
                )
                .expect("shapes");
                for (i, value) in data.iter().enumerate() {
                    let (t, j) = (i / stride, i % stride);
                    if j < o && t < r {
                        let expected =
                            whole[(row_range.start + t) * outputs + output_range.start + j];
                        assert_eq!(value.to_bits(), expected.to_bits(), "{what}: [{t}][{j}]");
                    } else {
                        assert_eq!(
                            value.to_bits(),
                            sentinel.to_bits(),
                            "{what}: wrote outside at {i}"
                        );
                    }
                }
                bits(&data)
            });
        }
    }
}

/// Quantising rows in parts, as the engine's threads do ([`Split`]), from a strided view, gives the same bits as
/// quantising them together.
#[test]
fn quantising_in_parts_gives_the_same_bits() {
    let (rows, cols, stride) = (13, 72, 80);
    let x: Vec<f32> = activations(rows, stride, 41);
    let view = Matrix::strided(&x, rows, cols, stride).expect("fits");
    for precision in PRECISIONS {
        across_tiers(&format!("parts at {precision:?}"), |tier| {
            let mut whole = Quantised::new(precision, rows, cols).expect("valid");
            binary::quantise(tier, view, whole.as_mut()).expect("finite");
            for at in [0, 1, 6, 12, 13] {
                let mut parts = Quantised::new(precision, rows, cols).expect("valid");
                let (first, second) = parts.as_mut().split_at(at);
                assert_eq!((first.rows(), second.rows()), (at, rows - at));
                binary::quantise(tier, view.rows_range(0..at).expect("rows"), first)
                    .expect("finite");
                binary::quantise(tier, view.rows_range(at..rows).expect("rows"), second)
                    .expect("finite");
                assert_eq!(observe(&parts), observe(&whole), "split at {at}");
            }
            let compact: Vec<f32> = (0..rows)
                .flat_map(|t| x[t * stride..t * stride + cols].to_vec())
                .collect();
            let contiguous = quantise(tier, precision, &compact, rows, cols).expect("finite");
            assert_eq!(
                observe(&contiguous),
                observe(&whole),
                "the stride is respected"
            );
            observe(&whole)
        });
    }
}

// ---------------------------------------------------------------------------------------------------------------
// The rounding decisions in the vector body

/// Values of `x`, in a row whose maximum magnitude is `m`, that sit on one of quantisation's rounding decisions,
/// found with section 4.2's own operations: `x * inv` rounding to exactly half way between integers (a tie for
/// `q0`); `r * mult1` doing so (a tie for `q1`); `r * mult1` and the misread `(r * inv) * 254` rounding to
/// different integers; and the fused residual and the unfused `x - q0 * s` doing so. Each kind is counted, so a
/// test can insist it found some of every kind.
fn rounding_decisions(m: f32) -> (Vec<f32>, [usize; 4]) {
    let inv = 127.0 / m;
    let s = m / 127.0;
    let mult1 = inv * 254.0;
    let half = |v: f32| (v - rne(v)).abs() == 0.5;
    let mut found = Vec::new();
    let mut counts = [0; 4];
    let mut keep = |x: f32, kinds: [bool; 4]| {
        if kinds.iter().any(|&kind| kind) && x.abs() <= m {
            found.push(x);
            for (count, kind) in counts.iter_mut().zip(kinds) {
                *count += usize::from(kind);
            }
        }
    };
    // The neighbourhood of each place the first component's product is a half.
    for n in -127..127 {
        let target = n as f32 + 0.5;
        let mut x = target / inv;
        for _ in 0..64 {
            x = x.next_down();
        }
        for _ in 0..129 {
            keep(x, [half(x * inv), false, false, false]);
            x = x.next_up();
        }
    }
    // The neighbourhood of each place the second component's product is a half, for several first components.
    for q0 in [-126, -100, -37, -2, -1, 0, 1, 3, 64, 125] {
        for n in [-126, -90, -64, -17, -3, -1, 0, 2, 31, 63, 100, 126] {
            let target = n as f32 + 0.5;
            let mut x = q0 as f32 * s + target / mult1;
            for _ in 0..64 {
                x = x.next_down();
            }
            for _ in 0..129 {
                let c0 = rne(x * inv);
                let r = fma(-c0, s, x);
                let p = r * mult1;
                keep(
                    x,
                    [
                        false,
                        half(p),
                        rne(p) != rne((r * inv) * 254.0),
                        rne(p) != rne((x - c0 * s) * mult1),
                    ],
                );
                x = x.next_up();
            }
        }
    }
    (found, counts)
}

/// Every tier gives the specification's components on values that sit on a rounding decision, with each value in
/// a vector lane as well as in a tail. The worked examples' rows are 2 to 16 values long, so on a tier that works
/// 16 at a time most of them only ever reach its scalar tail; here the decisions are made by the vector body:
/// rows of 37 (two blocks of 16 and a tail of 5), each holding `m` once and 36 of the found values.
#[test]
fn rounding_decisions_in_the_vector_body_follow_the_specification() {
    let maxima = [
        127.0,
        1.0,
        3.0,
        f32::from_bits(0x3f07_2bb8),
        f32::from_bits(0x3f98_f75c),
        f32::from_bits(0x4061_a92e),
        0.013,
        2.5e4,
    ];
    let mut totals = [0usize; 4];
    for (k, &m) in maxima.iter().enumerate() {
        let (found, counts) = rounding_decisions(m);
        for (total, count) in totals.iter_mut().zip(counts) {
            *total += count;
        }
        for (r, chunk) in found.chunks(36).enumerate() {
            let mut row = chunk.to_vec();
            row.resize(36, 0.0);
            // `m` (or `-m`) moves through every position, so each value visits lanes and the tail.
            let sign = if r % 2 == 0 { 1.0 } else { -1.0 };
            row.insert((r + k) % 37, sign * m);
            for precision in PRECISIONS {
                let (q0, q1, s) = reference_quantise(precision, &row).expect("a finite row");
                for tier in tiers() {
                    let got = observe(&quantise_row(tier, precision, &row));
                    let expected = Quantisation {
                        q0: q0.clone(),
                        q1: q1.clone(),
                        scales: vec![s.to_bits()],
                    };
                    assert_eq!(
                        got,
                        expected,
                        "m = {m:e}, row {r}, at {precision:?} on {}",
                        tier.name()
                    );
                }
            }
        }
    }
    // The search must find every kind of decision, or this test would prove nothing about it.
    for (total, kind) in totals.iter().zip([
        "q0 ties",
        "q1 ties",
        "mult1 misreadings",
        "unfused residuals",
    ]) {
        assert!(*total >= 20, "only {total} {kind} found");
    }
}

/// The worked examples' rows (8.4 and 8.12), short as they are, moved into the vector body: each row is placed at
/// every offset of a row of 37 filled with zeros (zeros change neither `m` nor any other value's components), and
/// every tier must give the specification's components there too.
#[test]
fn the_worked_rows_quantise_the_same_in_the_vector_body() {
    let rows: [&[u32]; 6] = [
        &[0x3f98_f75c, 0x3f5e_86ae],
        &[0x3f07_2bb8, 0xbe38_c01c],
        &[0x3ff6_3d1c, 0xbfa3_d604],
        &[0x3f93_c2dc, 0x3e8d_f19d],
        &[0x0554_ad2e, 0x84d4_ad2e],
        &[0x0100_0000, 0x8080_0000],
    ];
    for worked in rows {
        let values: Vec<f32> = worked.iter().map(|&bits| f32::from_bits(bits)).collect();
        for offset in 0..=37 - values.len() {
            let mut row = vec![0.0f32; 37];
            row[offset..offset + values.len()].copy_from_slice(&values);
            for precision in PRECISIONS {
                let (q0, q1, s) = reference_quantise(precision, &row).expect("a finite row");
                for tier in tiers() {
                    let got = observe(&quantise_row(tier, precision, &row));
                    assert_eq!(
                        got,
                        Quantisation {
                            q0: q0.clone(),
                            q1: q1.clone(),
                            scales: vec![s.to_bits()],
                        },
                        "{worked:x?} at {offset}, {precision:?} on {}",
                        tier.name()
                    );
                }
            }
        }
    }
}
