//! The `norm` group's contract: the striped sum, layer norm and softmax (part 2, 5.4 and 5.7). The specification's
//! worked values on every tier, the reference engine's vectors, the cross-tier identity at every length and on every
//! edge value (strided views included), and the refusals of sizes that do not fit.

mod support;

use sorello_kernels::{Matrix, MatrixMut, ShapeError, Tier};
use sorello_kernels::{math, norm};
use support::{
    GoldenKernels, across_tiers, assert_bits, awkward, bits, hex_f32, hex_list, lengths, mixed,
    random, tiers,
};

/// Part 2, 8.5's 37 values, each computed in `f32` as the example writes it.
fn example_8_5() -> Vec<f32> {
    (0..37)
        .map(|i| {
            let k = if i % 3 == 0 { -3.0f32 } else { 7.0 };
            let a = if i == 5 { 1e7f32 } else { 0.0 };
            let b = if i == 21 { 1e7f32 } else { 0.0 };
            ((1.0 + ((i as f32 * 1e-7) * k)) + a) - b
        })
        .collect()
}

/// Part 2, 8.5: `S16` of the 37 values is `0x4214003e`, which is not the plain left-to-right sum (`0x42140027`).
#[test]
fn striped_sum_gives_example_8_5() {
    let values = example_8_5();
    let sequential = values.iter().fold(0.0f32, |sum, value| sum + value);
    assert_eq!(
        sequential.to_bits(),
        0x4214_0027,
        "the example's sequential sum"
    );
    for tier in tiers() {
        let sum = norm::striped_sum(tier, &values);
        assert_eq!(
            sum.to_bits(),
            0x4214_003e,
            "S16 on {}: got {sum} ({:#010x})",
            tier.name(),
            sum.to_bits()
        );
    }
}

/// `S16` of nothing is `+0`, the value every stripe starts from.
#[test]
fn striped_sum_of_nothing_is_positive_zero() {
    for tier in tiers() {
        assert_eq!(norm::striped_sum(tier, &[]).to_bits(), 0, "{}", tier.name());
        assert_eq!(
            norm::striped_sum(tier, &[-0.0]).to_bits(),
            0,
            "{}",
            tier.name()
        );
    }
}

/// `S16` places element `i` in stripe `i mod 16` and reduces by `R16`: checked against the definition written out
/// here, on values chosen so that any other grouping rounds differently.
#[test]
fn striped_sum_is_sixteen_stripes_and_the_r16_tree() {
    for length in [1usize, 15, 16, 17, 31, 32, 33, 100, 1024] {
        let values: Vec<f32> = random(length, 11 + length as u64, 1.0)
            .iter()
            .enumerate()
            .map(|(i, value)| value * if i % 5 == 0 { 1e6 } else { 1.0 })
            .collect();
        let mut stripes = [0.0f32; 16];
        for (i, value) in values.iter().enumerate() {
            stripes[i % 16] += value;
        }
        let w: Vec<f32> = (0..8).map(|j| stripes[j] + stripes[j + 8]).collect();
        let u: Vec<f32> = (0..4).map(|j| w[j] + w[j + 4]).collect();
        let expected = (u[0] + u[2]) + (u[1] + u[3]);
        for tier in tiers() {
            let sum = norm::striped_sum(tier, &values);
            assert_eq!(
                sum.to_bits(),
                expected.to_bits(),
                "S16 of {length} values on {}",
                tier.name()
            );
        }
    }
}

/// Every tier gives the scalar reference's bits at every length, edge values (infinities and NaN) included.
#[test]
fn striped_sum_is_the_same_on_every_tier() {
    for length in lengths() {
        for (seed, scale) in [(3u64, 1.0f32), (5, 1e30)] {
            let input = mixed(length, seed + length as u64, scale);
            across_tiers(&format!("striped_sum, {length} values"), |tier: Tier| {
                norm::striped_sum(tier, &input).to_bits()
            });
        }
    }
}

/// Part 2, 8.7's inputs, `d = 32`: `x`, `gamma`, `beta`.
fn example_8_7() -> (Vec<f32>, Vec<f32>, Vec<f32>) {
    let x = (0..32)
        .map(|i| (i as f32 - 10.0) * 0.37 + if i == 7 { 5.0 } else { 0.0 })
        .collect();
    let gamma = (0..32).map(|i| 1.0 + (i % 5) as f32 * 0.125).collect();
    let beta = (0..32).map(|i| (i % 3) as f32 * 0.5 - 0.5).collect();
    (x, gamma, beta)
}

/// Layer norm of the rows of `x` (`[rows][cols]`, contiguous) on `tier`, into a new contiguous output.
fn layer_norm(tier: Tier, x: &[f32], cols: usize, gamma: &[f32], beta: &[f32]) -> Vec<f32> {
    let rows = x.len() / cols;
    let mut out = vec![f32::NAN; x.len()];
    norm::layer_norm(
        tier,
        Matrix::new(x, rows, cols).expect("x"),
        gamma,
        beta,
        MatrixMut::new(&mut out, rows, cols).expect("out"),
    )
    .expect("layer_norm");
    out
}

/// Part 2, 8.7: `out[0]`, `out[1]`, `out[7]` and `out[31]` of the `d = 32` example, on every tier.
#[test]
fn layer_norm_gives_example_8_7() {
    let (x, gamma, beta) = example_8_7();
    for tier in tiers() {
        let out = layer_norm(tier, &x, 32, &gamma, &beta);
        for (index, expected) in [
            (0, 0xc00f_7378u32),
            (1, 0xbfeb_03fb),
            (7, 0x3f20_af6f),
            (31, 0x3fed_768c),
        ] {
            assert_eq!(
                out[index].to_bits(),
                expected,
                "layer norm out[{index}] on {}: got {} ({:#010x})",
                tier.name(),
                out[index],
                out[index].to_bits()
            );
        }
    }
}

/// The reference engine's own layer norm of 32 values.
#[test]
fn layer_norm_matches_the_reference_engine() {
    let Some(golden) = GoldenKernels::load("layer_norm_matches_the_reference_engine") else {
        return;
    };
    let case = golden.output("layer_norm_32");
    let x = hex_list(&case["x"]);
    let gamma = hex_list(&case["gamma"]);
    let beta = hex_list(&case["beta"]);
    let expected = hex_list(&case["out"]);
    // The vectors are the specification's example: a check that the two documents agree.
    let (spec_x, spec_gamma, spec_beta) = example_8_7();
    assert_eq!(bits(&x), bits(&spec_x), "the golden x is example 8.7's");
    assert_eq!(
        bits(&gamma),
        bits(&spec_gamma),
        "the golden gamma is example 8.7's"
    );
    assert_eq!(
        bits(&beta),
        bits(&spec_beta),
        "the golden beta is example 8.7's"
    );
    for tier in tiers() {
        let out = layer_norm(tier, &x, 32, &gamma, &beta);
        assert_bits(&format!("layer norm on {}", tier.name()), &expected, &out);
    }
}

/// `rows` rows of `cols` values: plain draws at two scales, then rows that mix in every edge value, then a constant
/// row (variance exactly zero) and a row of zeros.
fn layer_norm_rows(rows: usize, cols: usize, seed: u64) -> Vec<f32> {
    let mut x = Vec::with_capacity(rows * cols);
    for row in 0..rows {
        let values = match row % 6 {
            0 => random(cols, seed + row as u64, 1.0),
            1 => random(cols, seed + row as u64, 1000.0),
            2 => mixed(cols, seed + row as u64, 3.0),
            3 => {
                // Every edge value, rotated so each lands in a different stripe from row to row.
                let edges = awkward();
                (0..cols).map(|i| edges[(i + row) % edges.len()]).collect()
            }
            4 => vec![2.5; cols],
            _ => vec![0.0; cols],
        };
        x.extend(values);
    }
    x
}

/// Every tier gives the scalar reference's bits for every width 1 to 67 and 1024, several rows each, with the
/// input and the output as strided views into wider matrices; nothing outside the output view is written.
#[test]
fn layer_norm_is_the_same_on_every_tier() {
    let widths: Vec<usize> = (1..=67).chain([1024]).collect();
    for cols in widths {
        let rows = 7;
        let seed = 100 + cols as u64;
        let x = layer_norm_rows(rows, cols, seed);
        let gamma = mixed(cols, seed + 1, 2.0);
        let beta = random(cols, seed + 2, 2.0);
        // The input sits at columns 3.. of a matrix 5 wider; the output at columns 1.. of one 4 wider.
        let x_stride = cols + 5;
        let mut wide_x = vec![f32::NAN; rows * x_stride];
        for row in 0..rows {
            wide_x[row * x_stride + 3..row * x_stride + 3 + cols]
                .copy_from_slice(&x[row * cols..(row + 1) * cols]);
        }
        let contiguous = across_tiers(&format!("layer_norm, {cols} wide"), |tier| {
            bits(&layer_norm(tier, &x, cols, &gamma, &beta))
        });
        let strided = across_tiers(&format!("layer_norm, {cols} wide, strided"), |tier| {
            let out_stride = cols + 4;
            let sentinel = f32::from_bits(0x7fc0_dead);
            let mut wide_out = vec![sentinel; rows * out_stride];
            let input = Matrix::new(&wide_x, rows, x_stride)
                .expect("wide x")
                .cols_range(3..3 + cols)
                .expect("x view");
            let output =
                MatrixMut::strided(&mut wide_out[1..], rows, cols, out_stride).expect("out view");
            norm::layer_norm(tier, input, &gamma, &beta, output).expect("layer_norm");
            let mut inside = Vec::new();
            for (i, value) in wide_out.iter().enumerate() {
                let column = i % out_stride;
                if (1..=cols).contains(&column) {
                    inside.push(value.to_bits());
                } else {
                    assert_eq!(
                        value.to_bits(),
                        sentinel.to_bits(),
                        "layer_norm on {} wrote outside its output view at {i}",
                        tier.name()
                    );
                }
            }
            inside
        });
        assert_eq!(
            contiguous, strided,
            "{cols} wide: a view changes the result"
        );
    }
}

/// Layer norm writes a row of `D` from that row alone: rows computed one call at a time equal one call over all.
#[test]
fn layer_norm_rows_are_independent() {
    let cols = 40;
    let rows = 6;
    let x = layer_norm_rows(rows, cols, 9);
    let gamma = random(cols, 10, 1.0);
    let beta = random(cols, 11, 1.0);
    for tier in tiers() {
        let whole = layer_norm(tier, &x, cols, &gamma, &beta);
        for row in 0..rows {
            let one = layer_norm(tier, &x[row * cols..(row + 1) * cols], cols, &gamma, &beta);
            assert_bits(
                &format!("layer norm row {row} on {}", tier.name()),
                &whole[row * cols..(row + 1) * cols],
                &one,
            );
        }
    }
}

/// Part 2, 8.8's inputs, `n = 37`: `x`, the addend and the scale `1 / sqrt(128)`.
fn example_8_8() -> (Vec<f32>, Vec<f32>, f32) {
    let x = (0..37)
        .map(|j| ((13 * j) % 37) as f32 * 0.25 - 4.0)
        .collect();
    let add = (0..37).map(|j| (j % 4) as f32 * 0.5).collect();
    let scale = 1.0 / 128.0f32.sqrt();
    (x, add, scale)
}

/// Softmax of `x` on `tier`, into a new row.
fn softmax(tier: Tier, x: &[f32], add: &[f32], scale: f32) -> Vec<f32> {
    let mut out = vec![f32::NAN; x.len()];
    norm::softmax(tier, x, add, scale, &mut out).expect("softmax");
    out
}

/// Part 2, 8.8: `out[0]`, `out[1]`, `out[17]` and `out[36]`, on every tier.
#[test]
fn softmax_gives_example_8_8() {
    let (x, add, scale) = example_8_8();
    assert_eq!(scale.to_bits(), 0x3db5_04f3, "SCALE");
    for tier in tiers() {
        let out = softmax(tier, &x, &add, scale);
        for (index, expected) in [
            (0, 0x3c87_67bdu32),
            (1, 0x3cbc_9e6c),
            (17, 0x3d1c_c680),
            (36, 0x3ce6_1eca),
        ] {
            assert_eq!(
                out[index].to_bits(),
                expected,
                "softmax out[{index}] on {}: got {} ({:#010x})",
                tier.name(),
                out[index],
                out[index].to_bits()
            );
        }
    }
}

/// The reference engine's own softmax of 37 values with an addend and a scale.
#[test]
fn softmax_matches_the_reference_engine() {
    let Some(golden) = GoldenKernels::load("softmax_matches_the_reference_engine") else {
        return;
    };
    let case = golden.output("softmax_37");
    let x = hex_list(&case["x"]);
    let add = hex_list(&case["add"]);
    let scale = hex_f32(case["scale"].as_str().expect("scale is a hex word"));
    let expected = hex_list(&case["out"]);
    let (spec_x, spec_add, spec_scale) = example_8_8();
    assert_eq!(bits(&x), bits(&spec_x), "the golden x is example 8.8's");
    assert_eq!(
        bits(&add),
        bits(&spec_add),
        "the golden addend is example 8.8's"
    );
    assert_eq!(
        scale.to_bits(),
        spec_scale.to_bits(),
        "the golden scale is example 8.8's"
    );
    for tier in tiers() {
        let out = softmax(tier, &x, &add, scale);
        assert_bits(&format!("softmax on {}", tier.name()), &expected, &out);
    }
}

/// Every tier gives the scalar reference's bits at every length, with ordinary rows, rows of every edge value
/// and of NaNs among finite values (where the order of the maximum decides the result), and a scale that overflows.
#[test]
fn softmax_is_the_same_on_every_tier() {
    for length in lengths() {
        let seed = 200 + length as u64;
        let cases = [
            (
                random(length, seed, 8.0),
                random(length, seed + 1, 8.0),
                0.088_388_35f32,
            ),
            (
                mixed(length, seed + 2, 30.0),
                mixed(length, seed + 3, 30.0),
                1.0,
            ),
            (random(length, seed + 4, 1.0), vec![0.0; length], 1e38),
            // NaNs in an otherwise finite row: which stripe and tree position a NaN reaches decides whether the
            // maximum is NaN, so this holds every tier to the reference's order of `MAX`.
            (
                random(length, seed + 5, 4.0)
                    .into_iter()
                    .enumerate()
                    .map(|(i, value)| {
                        if i % 23 == 5 || i % 37 == 15 {
                            f32::NAN
                        } else {
                            value
                        }
                    })
                    .collect(),
                vec![0.0; length],
                1.0,
            ),
        ];
        for (case, (x, add, scale)) in cases.iter().enumerate() {
            across_tiers(&format!("softmax, {length} values, case {case}"), |tier| {
                bits(&softmax(tier, x, add, *scale))
            });
        }
    }
}

/// Sizes that do not fit are refused with `ShapeError`, on every tier, and nothing is written.
#[test]
fn shapes_that_do_not_fit_are_refused() {
    for tier in tiers() {
        let x = [1.0f32; 12];
        let mut out = [7.0f32; 12];
        let gamma = [1.0f32; 4];
        let beta = [0.0f32; 4];
        let refused = |result: Result<(), ShapeError>| result.is_err();

        let input = Matrix::new(&x, 3, 4).expect("x");
        assert!(refused(norm::layer_norm(
            tier,
            input,
            &gamma[..3],
            &beta,
            MatrixMut::new(&mut out, 3, 4).expect("out")
        )));
        assert!(refused(norm::layer_norm(
            tier,
            input,
            &gamma,
            &beta[..3],
            MatrixMut::new(&mut out, 3, 4).expect("out")
        )));
        assert!(refused(norm::layer_norm(
            tier,
            input,
            &gamma,
            &beta,
            MatrixMut::new(&mut out[..8], 2, 4).expect("out")
        )));
        assert!(refused(norm::layer_norm(
            tier,
            Matrix::new(&x, 4, 3).expect("x"),
            &gamma[..3],
            &beta[..3],
            MatrixMut::new(&mut out, 3, 4).expect("out")
        )));

        assert!(refused(norm::softmax(tier, &x, &x[..11], 1.0, &mut out)));
        assert!(refused(norm::softmax(tier, &x, &x, 1.0, &mut out[..11])));
        assert!(refused(norm::softmax(
            tier,
            &x[..11],
            &x[..11],
            1.0,
            &mut out
        )));

        assert_eq!(out, [7.0; 12], "a refused call wrote on {}", tier.name());
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Layer norm and softmax against the specification's words

/// `S16` as part 2, 5.7 words it: 16 stripes from `+0`, element `i` added to stripe `i mod 16` in increasing `i`,
/// then `R16`.
fn spec_s16(x: &[f32]) -> f32 {
    let mut s = [0.0f32; 16];
    for (i, value) in x.iter().enumerate() {
        s[i % 16] += value;
    }
    let w: [f32; 8] = std::array::from_fn(|j| s[j] + s[j + 8]);
    let u: [f32; 4] = std::array::from_fn(|j| w[j] + w[j + 4]);
    (u[0] + u[2]) + (u[1] + u[3])
}

/// `LN` of one row as part 2, 5.4 writes it, with `d` the row's width in place of 1024.
fn spec_layer_norm(x: &[f32], gamma: &[f32], beta: &[f32]) -> Vec<f32> {
    let d = x.len() as f32;
    let mean = spec_s16(x) / d;
    let mut v = [0.0f32; 16];
    for (i, value) in x.iter().enumerate() {
        let c = value - mean;
        v[i % 16] = math::fma(c, c, v[i % 16]);
    }
    // R16 of the stripes: the striped sum of exactly 16 values is R16 of them.
    let var = spec_s16(&v) / d;
    let inv = 1.0 / (var + f32::from_bits(0x3727_c5ac)).sqrt();
    x.iter()
        .zip(gamma.iter().zip(beta))
        .map(|(value, (gamma, beta))| math::fma((value - mean) * inv, *gamma, *beta))
        .collect()
}

/// `SOFTMAX` of one row as part 2, 5.7 writes it. The maximum is taken left to right with `MAX`; the specification
/// lets it be taken in any order, which for a row without NaN changes nothing.
fn spec_softmax(x: &[f32], y: &[f32], sc: f32) -> Vec<f32> {
    let v: Vec<f32> = x.iter().zip(y).map(|(x, y)| (x + y) * sc).collect();
    let mx = v
        .iter()
        .fold(f32::NEG_INFINITY, |m, &value| math::max(m, value));
    let e: Vec<f32> = v.iter().map(|&value| math::exp(value - mx)).collect();
    let inv = 1.0 / spec_s16(&e);
    e.iter().map(|value| value * inv).collect()
}

/// Every tier gives the specification's layer norm, at every width 1 to 67, around each power of two up to 1024,
/// on rows of ordinary values, wide ranges and every finite edge value. Before this, layer norm was checked against
/// the words only at `d = 32` (example 8.7), and otherwise against the scalar tier.
#[test]
fn layer_norm_is_the_specification_at_every_width() {
    for width in lengths().into_iter().filter(|&w| (1..=1030).contains(&w)) {
        let gamma = random(width, 300 + width as u64, 2.0);
        let beta = random(width, 301 + width as u64, 1.0);
        let rows = [
            random(width, 302 + width as u64, 1.0),
            random(width, 303 + width as u64, 1e4),
            support::finite_awkward()
                .into_iter()
                .cycle()
                .skip(width % 7)
                .take(width)
                .map(|value| value * 1e-3)
                .collect(),
            vec![-0.0; width],
        ];
        for (case, row) in rows.iter().enumerate() {
            let expected = spec_layer_norm(row, &gamma, &beta);
            for tier in tiers() {
                assert_bits(
                    &format!(
                        "layer norm of width {width}, case {case}, on {}",
                        tier.name()
                    ),
                    &expected,
                    &layer_norm(tier, row, width, &gamma, &beta),
                );
            }
        }
    }
}

/// Every tier gives the specification's softmax at every length, with and without an addend, at attention's scale
/// and at one that makes the scores large. Before this, softmax was checked against the words only at `n = 37`
/// (example 8.8), and otherwise against the scalar tier.
#[test]
fn softmax_is_the_specification_at_every_length() {
    for length in lengths().into_iter().filter(|&n| n > 0) {
        let seed = 400 + length as u64;
        let cases = [
            (
                random(length, seed, 8.0),
                random(length, seed + 1, 8.0),
                0.088_388_35f32,
            ),
            (random(length, seed + 2, 100.0), vec![0.0; length], 1.0),
            (random(length, seed + 3, 1.0), vec![-0.0; length], 3e3),
        ];
        for (case, (x, y, sc)) in cases.iter().enumerate() {
            let expected = spec_softmax(x, y, *sc);
            for tier in tiers() {
                assert_bits(
                    &format!("softmax of {length}, case {case}, on {}", tier.name()),
                    &expected,
                    &softmax(tier, x, y, *sc),
                );
            }
        }
    }
}
