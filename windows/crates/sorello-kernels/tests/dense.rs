//! The `dense` group's contract: the blocked dense product `DG` (part 1, section 5; part 2, 5.1) and the decoder's
//! one- and two-chain products (part 3, 8.1) on a packed matrix. The specifications' worked values on every tier, the
//! reference engine's vector, the definitions written out here and compared bit for bit on many shapes (strided views
//! included), matrices that pack into binary16 and matrices that do not, the cross-tier identity on edge values, and
//! the refusals of sizes that do not fit.

mod support;

use sorello_kernels::dense::{self, BLOCK, Chains, PackedMatrix};
use sorello_kernels::math;
use sorello_kernels::{Matrix, MatrixMut, ShapeError, Tier};
use support::{
    GoldenKernels, Lcg, across_tiers, assert_bits, awkward, bits, finite_awkward, hex_f32, random,
    tiers,
};

/// What the kernel must not touch in an output buffer: anything it writes there is caught.
const SENTINEL: f32 = -12345.5;

// ---------------------------------------------------------------------------------------------------------------
// The definitions, written out literally from the specifications, one output element at a time.

/// `DG` of part 2, 5.1 for one element: blocks of 512, each a fused chain from `+0` in increasing `k`; the first
/// block's sum plus the bias (or `+0`), each later one's sum plus `+0`, plus what is stored. With `K = 0` there is
/// one empty block, so the result is `+0 + bias`.
fn dg(a: &[f32], b_column: &[f32], bias: Option<f32>) -> f32 {
    let mut c = 0.0f32;
    let mut start = 0;
    loop {
        let end = (start + BLOCK).min(a.len());
        let mut acc = 0.0f32;
        for k in start..end {
            acc = math::fma(b_column[k], a[k], acc);
        }
        c = if start == 0 {
            acc + bias.unwrap_or(0.0)
        } else {
            (acc + 0.0) + c
        };
        start = end;
        if start >= a.len() {
            return c;
        }
    }
}

/// `dot1` of part 3, 8.1: one fused chain from `+0` over every `k` in increasing order.
fn dot1(w_column: &[f32], x: &[f32]) -> f32 {
    let mut acc = 0.0f32;
    for k in 0..x.len() {
        acc = math::fma(w_column[k], x[k], acc);
    }
    acc
}

/// `dot2` of part 3, 8.1: the even `k` in one chain, the odd in another, each from `+0`, then even + odd.
fn dot2(w_column: &[f32], x: &[f32]) -> f32 {
    let (mut even, mut odd) = (0.0f32, 0.0f32);
    for k in 0..x.len() {
        if k % 2 == 0 {
            even = math::fma(w_column[k], x[k], even);
        } else {
            odd = math::fma(w_column[k], x[k], odd);
        }
    }
    even + odd
}

/// Column `n` of a row-major `[rows][cols]` matrix.
fn column(data: &[f32], cols: usize, n: usize) -> Vec<f32> {
    data.iter().skip(n).step_by(cols.max(1)).copied().collect()
}

/// `C` by the definition, row-major `[M][N]`.
fn dg_matrix(a: &[f32], b: &[f32], bias: Option<&[f32]>, m: usize, k: usize, n: usize) -> Vec<f32> {
    let columns: Vec<Vec<f32>> = (0..n).map(|col| column(b, n, col)).collect();
    let mut c = Vec::with_capacity(m * n);
    for row in 0..m {
        for (col, b_column) in columns.iter().enumerate() {
            c.push(dg(
                &a[row * k..row * k + k],
                b_column,
                bias.map(|bias| bias[col]),
            ));
        }
    }
    c
}

// ---------------------------------------------------------------------------------------------------------------
// Running the kernels on contiguous or strided views.

/// How the views of one product are laid out in memory.
#[derive(Clone, Copy, Debug)]
enum Layout {
    /// Every matrix contiguous.
    Contiguous,
    /// Every matrix a window of a larger one: rows and columns cut from both sides, so every row stride is wider
    /// than the row and the first value is not at the start of the data.
    Strided,
}

/// `[rows][cols]` values placed in a buffer for `layout`, and the view of them in it.
struct Placed {
    data: Vec<f32>,
    offset: usize,
    stride: usize,
}

impl Placed {
    fn new(values: &[f32], rows: usize, cols: usize, layout: Layout, fill: f32) -> Placed {
        let (offset, stride, total_rows) = match layout {
            Layout::Contiguous => (0, cols, rows),
            // Two rows above, three columns to the left, five to the right, one row below.
            Layout::Strided => (2 * (cols + 8) + 3, cols + 8, rows + 3),
        };
        let mut data = vec![fill; total_rows * stride.max(1)];
        for r in 0..rows {
            data[offset + r * stride..offset + r * stride + cols]
                .copy_from_slice(&values[r * cols..r * cols + cols]);
        }
        Placed {
            data,
            offset,
            stride,
        }
    }

    /// The view: for the strided layout, cut from the larger matrix with `rows_range` and `cols_range`.
    fn view(&self, rows: usize, cols: usize, layout: Layout) -> Matrix<'_> {
        match layout {
            Layout::Contiguous => Matrix::new(&self.data, rows, cols).expect("contiguous view"),
            Layout::Strided => {
                let whole = Matrix::new(&self.data, self.data.len() / self.stride, self.stride)
                    .expect("whole matrix");
                whole
                    .rows_range(2..2 + rows)
                    .and_then(|m| m.cols_range(3..3 + cols))
                    .expect("window")
            }
        }
    }
}

/// Runs `dense` on `tier` and returns the bits of the whole output buffer, padding included, so a write outside
/// `C` shows up as well as a wrong value.
fn run_dense(
    tier: Tier,
    a: &[f32],
    b: &[f32],
    bias: Option<&[f32]>,
    (m, k, n): (usize, usize, usize),
    layout: Layout,
) -> Vec<u32> {
    let a_placed = Placed::new(a, m, k, layout, f32::NAN);
    let b_placed = Placed::new(b, k, n, layout, f32::NAN);
    let mut c_placed = Placed::new(&vec![SENTINEL; m * n], m, n, layout, SENTINEL);
    let a_view = a_placed.view(m, k, layout);
    let b_view = b_placed.view(k, n, layout);
    let (offset, stride) = (c_placed.offset, c_placed.stride);
    let c_view = MatrixMut::strided(&mut c_placed.data[offset..], m, n, stride).expect("C view");
    dense::dense(tier, a_view, b_view, bias, c_view).expect("sizes fit");
    bits(&c_placed.data)
}

/// The bits a `dense` output buffer must hold: the expected values in `C`, the sentinel everywhere else.
fn expected_buffer(expected: &[f32], m: usize, n: usize, layout: Layout) -> Vec<u32> {
    bits(&Placed::new(expected, m, n, layout, SENTINEL).data)
}

/// Runs `matvec` on `tier` with `w` laid out per `layout`, then packed, and `out` inside a padded buffer; returns its
/// bits.
fn run_matvec(
    tier: Tier,
    chains: Chains,
    w: &[f32],
    x: &[f32],
    (k, n): (usize, usize),
    layout: Layout,
) -> Vec<u32> {
    let w_placed = Placed::new(w, k, n, layout, f32::NAN);
    let mut out = vec![SENTINEL; n + 6];
    let packed = PackedMatrix::new(w_placed.view(k, n, layout));
    dense::matvec(tier, chains, &packed, x, &mut out[3..3 + n]).expect("sizes fit");
    bits(&out)
}

/// `bits` with every NaN replaced by one quiet NaN, so that tiers compare equal exactly when they give the same
/// bits for every value that is not a NaN and a NaN for the same values: a NaN's sign and payload are not promised
/// (ruling E22).
fn any_nan_alike(bits: Vec<u32>) -> Vec<u32> {
    bits.into_iter()
        .map(|bits| {
            if f32::from_bits(bits).is_nan() {
                f32::NAN.to_bits()
            } else {
                bits
            }
        })
        .collect()
}

/// What `run_matvec` must give: the definition's values between three sentinels on each side.
fn expected_matvec(chains: Chains, w: &[f32], x: &[f32], n: usize) -> Vec<u32> {
    let mut out = vec![SENTINEL; n + 6];
    for col in 0..n {
        let w_column = column(w, n, col);
        out[3 + col] = match chains {
            Chains::One => dot1(&w_column, x),
            Chains::Two => dot2(&w_column, x),
        };
    }
    bits(&out)
}

// ---------------------------------------------------------------------------------------------------------------
// The specifications' worked values.

/// Part 2, 8.6's inputs: `a[0..1030)` drawn first from `Lcg(7)`, then `b[0..1030)`.
fn example_8_6() -> (Vec<f32>, Vec<f32>) {
    let mut lcg = Lcg(7);
    let a: Vec<f32> = (0..1030).map(|_| lcg.next_f32()).collect();
    let b: Vec<f32> = (0..1030).map(|_| lcg.next_f32()).collect();
    (a, b)
}

/// Part 2, 8.6: `K = 1030`, bias 0.25. The blocked product is `0x40b988c1` on every tier; one fused chain over all
/// 1030 terms gives `0x40b988b7`, so a kernel that ignored the blocks would fail here. The column is repeated in
/// every column of a wider `B` and the row in every row of a taller `A`, so every vector lane and every tail of
/// every tier computes it.
#[test]
fn dense_gives_example_8_6_and_its_blocks_matter() {
    let (a, b) = example_8_6();
    let long_chain = dot1(&b, &a) + 0.25;
    assert_eq!(
        long_chain.to_bits(),
        0x40b9_88b7,
        "the example's one long chain"
    );
    assert_eq!(
        dg(&a, &b, Some(0.25)).to_bits(),
        0x40b9_88c1,
        "the definition"
    );

    for (m, n) in [(1, 1), (7, 37), (23, 21)] {
        let a_rows: Vec<f32> = (0..m).flat_map(|_| a.iter().copied()).collect();
        let b_cols: Vec<f32> = b.iter().flat_map(|&value| vec![value; n]).collect();
        let bias = vec![0.25f32; n];
        for layout in [Layout::Contiguous, Layout::Strided] {
            for tier in tiers() {
                let got = run_dense(tier, &a_rows, &b_cols, Some(&bias), (m, 1030, n), layout);
                let expected =
                    expected_buffer(&vec![f32::from_bits(0x40b9_88c1); m * n], m, n, layout);
                assert_eq!(
                    got,
                    expected,
                    "example 8.6 as [{m}][1030]x[1030][{n}], {layout:?}, on {}",
                    tier.name()
                );
            }
        }
    }
}

/// The reference engine's own blocked product on example 8.6's inputs.
#[test]
fn dense_matches_the_reference_engine() {
    let Some(golden) = GoldenKernels::load("dense_matches_the_reference_engine") else {
        return;
    };
    let expected = golden.output("dense_1030")["out"]
        .as_str()
        .map(hex_f32)
        .expect("dense_1030.out is a hex word");
    let (a, b) = example_8_6();
    for tier in tiers() {
        let mut c = [SENTINEL];
        dense::dense(
            tier,
            Matrix::new(&a, 1, 1030).expect("A"),
            Matrix::new(&b, 1030, 1).expect("B"),
            Some(&[0.25]),
            MatrixMut::new(&mut c, 1, 1).expect("C"),
        )
        .expect("sizes fit");
        assert_bits(&format!("dense_1030 on {}", tier.name()), &[expected], &c);
    }
}

/// Part 3, 10.3: `w = [1, 1e8, -1e8, 3, 0.5]` against ones. `dot2` gives 0 and `dot1` gives 3.5 for the same
/// products, so the two chain orders are told apart. Repeated across columns so every lane computes it.
#[test]
fn matvec_gives_example_10_3() {
    let w_column = [1.0f32, 1e8, -1e8, 3.0, 0.5];
    let x = [1.0f32; 5];
    for n in [1usize, 4, 5, 16, 19, 67] {
        let w: Vec<f32> = w_column.iter().flat_map(|&v| vec![v; n]).collect();
        for tier in tiers() {
            for (chains, value) in [(Chains::Two, 0.0f32), (Chains::One, 3.5)] {
                let mut out = vec![SENTINEL; n];
                let packed = PackedMatrix::new(Matrix::new(&w, 5, n).expect("W"));
                dense::matvec(tier, chains, &packed, &x, &mut out).expect("sizes fit");
                assert_bits(
                    &format!("example 10.3, {chains:?}, N = {n}, on {}", tier.name()),
                    &vec![value; n],
                    &out,
                );
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Zeros: `acc + 0` turns `-0` into `+0` in `dense`; `matvec` adds nothing.

/// A product that rounds to `-0`: its chain from `+0` ends at `-0`, because the exact sum is negative and tiny.
const TINY: f32 = 1e-30;

/// Without a bias, a chain that ends at `-0` gives `+0` (`acc + 0`); with a bias of `-0` it stays `-0`. Over two
/// blocks, a second block's `-0` sum still gives `+0` (`(acc + 0) + C`, not `acc + C`), whatever the first gave.
/// Every row and column is the same product, at widths that reach every tile of every tier.
#[test]
fn dense_turns_negative_zero_into_positive_zero() {
    for k in [1usize, 3, 512, 513, 1030] {
        let a_row = vec![TINY; k];
        let b_column = vec![-TINY; k];
        for (bias, value) in [
            (None, 0.0f32),
            (Some(-0.0f32), if k > BLOCK { 0.0 } else { -0.0 }),
        ] {
            assert_eq!(
                value.to_bits(),
                dg(&a_row, &b_column, bias).to_bits(),
                "the definition"
            );
            for (m, n) in [(1usize, 1usize), (7, 4), (2, 8), (13, 16), (3, 29)] {
                let a: Vec<f32> = (0..m).flat_map(|_| a_row.iter().copied()).collect();
                let b: Vec<f32> = b_column.iter().flat_map(|&v| vec![v; n]).collect();
                let biases = bias.map(|bias| vec![bias; n]);
                for tier in tiers() {
                    let got = run_dense(
                        tier,
                        &a,
                        &b,
                        biases.as_deref(),
                        (m, k, n),
                        Layout::Contiguous,
                    );
                    assert_eq!(
                        got,
                        bits(&vec![value; m * n]),
                        "[{m}][{k}]x[{k}][{n}], bias {bias:?}, on {}",
                        tier.name()
                    );
                }
            }
        }
    }
}

/// `matvec` adds nothing: a one-chain product that ends at `-0` is `-0`. With two chains the odd chain of a single
/// term is still `+0`, so `-0 + +0 = +0`; with two or more terms both chains end at `-0` and so does their sum.
#[test]
fn matvec_adds_nothing_to_its_chains() {
    for (k, one, two) in [(1usize, -0.0f32, 0.0f32), (2, -0.0, -0.0), (7, -0.0, -0.0)] {
        let w = vec![-TINY; k];
        let x = vec![TINY; k];
        for tier in tiers() {
            for (chains, value) in [(Chains::One, one), (Chains::Two, two)] {
                let mut out = [SENTINEL];
                let packed = PackedMatrix::new(Matrix::new(&w, k, 1).expect("W"));
                dense::matvec(tier, chains, &packed, &x, &mut out).expect("sizes fit");
                assert_bits(
                    &format!("K = {k}, {chains:?}, on {}", tier.name()),
                    &[value],
                    &out,
                );
            }
        }
    }
}

/// With `K = 0` there is one empty block: `C = +0 + bias`, or `+0`. `matvec` of nothing is `+0`.
#[test]
fn empty_reductions_give_the_bias_or_positive_zero() {
    for tier in tiers() {
        let bias = [1.5f32, -2.0, -0.0];
        let mut c = [SENTINEL; 6];
        dense::dense(
            tier,
            Matrix::new(&[], 2, 0).expect("A"),
            Matrix::new(&[], 0, 3).expect("B"),
            Some(&bias),
            MatrixMut::new(&mut c, 2, 3).expect("C"),
        )
        .expect("sizes fit");
        assert_bits(
            &format!("K = 0 with a bias on {}", tier.name()),
            &[1.5, -2.0, 0.0, 1.5, -2.0, 0.0],
            &c,
        );
        dense::dense(
            tier,
            Matrix::new(&[], 2, 0).expect("A"),
            Matrix::new(&[], 0, 3).expect("B"),
            None,
            MatrixMut::new(&mut c, 2, 3).expect("C"),
        )
        .expect("sizes fit");
        assert_bits(&format!("K = 0 on {}", tier.name()), &[0.0; 6], &c);
        for chains in [Chains::One, Chains::Two] {
            let mut out = [SENTINEL; 3];
            let packed = PackedMatrix::new(Matrix::new(&[], 0, 3).expect("W"));
            dense::matvec(tier, chains, &packed, &[], &mut out).expect("sizes fit");
            assert_bits(&format!("matvec K = 0 on {}", tier.name()), &[0.0; 3], &out);
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------
// The definitions on many shapes, every tier, contiguous and strided.

const MS: [usize; 10] = [1, 2, 3, 4, 5, 6, 7, 8, 9, 23];
const KS: [usize; 17] = [
    1, 2, 3, 4, 5, 6, 7, 8, 9, 128, 257, 400, 511, 512, 513, 1024, 1030,
];

/// The `N`s tested: 1 to 67 (every tail of 4-, 8- and 16-lane loops) and three wide ones.
fn ns() -> Vec<usize> {
    let mut ns: Vec<usize> = (1..=67).collect();
    ns.extend([514, 640, 1030]);
    ns
}

/// Values for a product's inputs: random draws scaled so the chains do not overflow, with the finite awkward
/// values (zeros of both signs, subnormals, ties, the extremes) spliced in. Products of the extremes overflow to
/// infinities inside a chain, which is part of what is checked.
fn finite_inputs(count: usize, seed: u64) -> Vec<f32> {
    let edges = finite_awkward();
    let mut values = random(count, seed, 4.0);
    for (i, value) in values.iter_mut().enumerate() {
        if i % 11 == 5 {
            *value = edges[(i / 11) % edges.len()];
        }
    }
    values
}

/// Shapes drawn from those sets so that every `M`, every `N` and every `K` appears, two of each `N`, plus
/// the large `K = 4096` with a few wide and narrow `N`.
fn shapes() -> Vec<(usize, usize, usize)> {
    let ns = ns();
    let mut shapes: Vec<(usize, usize, usize)> = (0..2 * ns.len())
        .map(|i| (MS[i % MS.len()], KS[(i * 7) % KS.len()], ns[i % ns.len()]))
        .collect();
    shapes.extend([
        (3, 4096, 17),
        (23, 4096, 5),
        (2, 4096, 514),
        (1, 4096, 1030),
    ]);
    shapes
}

/// Every tier gives the definition's bits, on every shape, with and without a bias, contiguous and strided, and
/// writes nothing outside `C`.
#[test]
fn dense_is_the_definition_on_every_shape_and_tier() {
    for (i, &(m, k, n)) in shapes().iter().enumerate() {
        let seed = 1000 + i as u64;
        let a = finite_inputs(m * k, seed);
        let b = finite_inputs(k * n, seed + 7919);
        let bias = finite_inputs(n, seed + 104_729);
        // Each shape runs once with a bias and once without, one contiguous and the other strided, alternating.
        let runs = if i % 2 == 0 {
            [
                (Some(bias.as_slice()), Layout::Contiguous),
                (None, Layout::Strided),
            ]
        } else {
            [
                (None, Layout::Contiguous),
                (Some(bias.as_slice()), Layout::Strided),
            ]
        };
        for (bias, layout) in runs {
            let what = format!("[{m}][{k}]x[{k}][{n}], bias {}, {layout:?}", bias.is_some());
            let expected = expected_buffer(&dg_matrix(&a, &b, bias, m, k, n), m, n, layout);
            let scalar = across_tiers(&what, |tier| {
                run_dense(tier, &a, &b, bias, (m, k, n), layout)
            });
            assert_eq!(
                scalar, expected,
                "{what}: scalar differs from the definition"
            );
        }
    }
}

/// One row of `A`, as attention's position scores multiply it (a `[1][128]` row against a window of a wider `B`):
/// every tier gives the definition on every width from one strip to several, across block boundaries, strided and
/// contiguous, with and without a bias.
#[test]
fn dense_of_one_row_is_the_definition() {
    for (i, &k) in [1usize, 128, 513, 1030].iter().enumerate() {
        for (j, &n) in [3usize, 4, 63, 64, 67, 127, 128, 188, 375]
            .iter()
            .enumerate()
        {
            let seed = 7000 + (i * 16 + j) as u64;
            let a = finite_inputs(k, seed);
            let b = finite_inputs(k * n, seed + 7919);
            let bias = finite_inputs(n, seed + 104_729);
            for (bias, layout) in [
                (Some(bias.as_slice()), Layout::Strided),
                (None, Layout::Contiguous),
                (None, Layout::Strided),
            ] {
                let what = format!("[1][{k}]x[{k}][{n}], bias {}, {layout:?}", bias.is_some());
                let expected = expected_buffer(&dg_matrix(&a, &b, bias, 1, k, n), 1, n, layout);
                let scalar = across_tiers(&what, |tier| {
                    run_dense(tier, &a, &b, bias, (1, k, n), layout)
                });
                assert_eq!(
                    scalar, expected,
                    "{what}: scalar differs from the definition"
                );
            }
        }
    }
}

/// Infinities and NaNs (several payloads, quiet and signalling, both signs) in `A`, `B` and the bias: every tier
/// gives the scalar reference's bits wherever it is not a NaN, and a NaN wherever it is. A NaN's sign and payload
/// are not promised (ruling E22).
#[test]
fn dense_is_the_same_on_every_tier_with_infinities_and_nan() {
    let mut edges = awkward();
    edges.extend([
        f32::from_bits(0x7fc0_1234),
        f32::from_bits(0xffc0_0042),
        f32::from_bits(0x7f80_0001),
        f32::from_bits(0xff80_4321),
    ]);
    let spliced = |count: usize, seed: u64, every: usize| -> Vec<f32> {
        let mut values = random(count, seed, 2.0);
        for (i, value) in values.iter_mut().enumerate() {
            if i % every == 1 {
                *value = edges[(i / every + seed as usize) % edges.len()];
            }
        }
        values
    };
    for (i, &(m, k, n)) in [(5, 9, 19), (23, 513, 37), (7, 128, 67), (2, 1030, 21)]
        .iter()
        .enumerate()
    {
        let a = spliced(m * k, 50 + i as u64, 13);
        let b = spliced(k * n, 60 + i as u64, 17);
        let bias = spliced(n, 70 + i as u64, 3);
        for (bias, layout) in [
            (Some(bias.as_slice()), Layout::Strided),
            (None, Layout::Contiguous),
        ] {
            across_tiers(
                &format!("[{m}][{k}]x[{k}][{n}] with infinities and NaN, {layout:?}"),
                |tier| any_nan_alike(run_dense(tier, &a, &b, bias, (m, k, n), layout)),
            );
        }
    }
}

/// Every tier gives the definitions of `dot1` and `dot2` on every `K` (odd ones included) and `N`, contiguous
/// and strided, and writes nothing outside `out`.
#[test]
fn matvec_is_the_definition_on_every_shape_and_tier() {
    let ns = ns();
    let mut shapes: Vec<(usize, usize)> = (0..2 * ns.len())
        .map(|i| (KS[(i * 5) % KS.len()], ns[i % ns.len()]))
        .collect();
    shapes.extend([(640, 2560), (1024, 640), (4096, 33), (641, 130)]);
    for (i, &(k, n)) in shapes.iter().enumerate() {
        let w = finite_inputs(k * n, 3000 + i as u64);
        let x = finite_inputs(k, 4000 + i as u64);
        let layout = if i % 2 == 0 {
            Layout::Strided
        } else {
            Layout::Contiguous
        };
        for chains in [Chains::One, Chains::Two] {
            let what = format!("[{k}][{n}], {chains:?}, {layout:?}");
            let scalar = across_tiers(&what, |tier| {
                run_matvec(tier, chains, &w, &x, (k, n), layout)
            });
            assert_eq!(
                scalar,
                expected_matvec(chains, &w, &x, n),
                "{what}: scalar differs from the definition"
            );
        }
    }
}

/// `matvec` with infinities and NaNs of several payloads: every tier gives scalar's bits wherever it is not a NaN,
/// and a NaN wherever it is (ruling E22).
#[test]
fn matvec_is_the_same_on_every_tier_with_infinities_and_nan() {
    let mut edges = awkward();
    edges.extend([f32::from_bits(0x7fc0_1234), f32::from_bits(0xff80_4321)]);
    for (i, &(k, n)) in [(9usize, 37usize), (640, 70), (1023, 16)]
        .iter()
        .enumerate()
    {
        let mut w = random(k * n, 80 + i as u64, 2.0);
        let mut x = random(k, 90 + i as u64, 2.0);
        for (j, value) in w.iter_mut().enumerate().filter(|(j, _)| j % 13 == 2) {
            *value = edges[j % edges.len()];
        }
        for (j, value) in x.iter_mut().enumerate().filter(|(j, _)| j % 29 == 4) {
            *value = edges[j % edges.len()];
        }
        for chains in [Chains::One, Chains::Two] {
            across_tiers(
                &format!("[{k}][{n}], {chains:?}, with infinities and NaN"),
                |tier| any_nan_alike(run_matvec(tier, chains, &w, &x, (k, n), Layout::Strided)),
            );
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Matrices of binary16 values: on AArch64 they pack into two bytes a value, and the bits are the same everywhere.

/// `count` finite binary16 values as `f32`, drawn from `seed`: both signs, both zeros, subnormals and every exponent
/// up to the largest finite value.
fn binary16_values(count: usize, seed: u64) -> Vec<f32> {
    let mut state = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1;
    (0..count)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            let mut bits = (state >> 24) as u16;
            if (bits >> 10) & 0x1f == 0x1f {
                // An infinity or a NaN: drop the exponent's top bit to keep it finite.
                bits &= !0x4000;
            }
            math::widen_f16(bits)
        })
        .collect()
}

/// A matrix whose every value is a binary16 value gives the definitions on every tier and shape, the decoder's
/// included, contiguous and strided; so does one with a single value that is not, which cannot be held in binary16.
#[test]
fn matvec_is_the_definition_on_matrices_of_binary16_values() {
    let mut shapes: Vec<(usize, usize)> = (0..KS.len())
        .map(|i| (KS[i], ns()[(i * 13) % ns().len()]))
        .collect();
    shapes.extend([
        (640, 2560),
        (640, 640),
        (640, 1030),
        (1024, 640),
        (641, 130),
        (2, 33),
    ]);
    for (i, &(k, n)) in shapes.iter().enumerate() {
        let exact = binary16_values(k * n, 5000 + i as u64);
        let mut one_inexact = exact.clone();
        if let Some(last) = one_inexact.last_mut() {
            // 1 + 2^-20 needs 21 bits of significand; binary16 has 11.
            *last = 1.0 + f32::EPSILON * 8.0;
        }
        let x = finite_inputs(k, 6000 + i as u64);
        let layout = if i % 2 == 0 {
            Layout::Contiguous
        } else {
            Layout::Strided
        };
        for (w, what) in [
            (&exact, "binary16"),
            (&one_inexact, "one value not binary16"),
        ] {
            for chains in [Chains::One, Chains::Two] {
                let what = format!("[{k}][{n}], {what}, {chains:?}, {layout:?}");
                let scalar = across_tiers(&what, |tier| {
                    run_matvec(tier, chains, w, &x, (k, n), layout)
                });
                assert_eq!(
                    scalar,
                    expected_matvec(chains, w, &x, n),
                    "{what}: scalar differs from the definition"
                );
            }
        }
    }
}

/// Every finite binary16 value, as a weight, reaches its multiply-add exactly: a `[1][63488]` matrix of all of them,
/// times one value, gives each value's own product on every tier.
#[test]
fn every_finite_binary16_weight_is_widened_exactly() {
    let w: Vec<f32> = (0..=u16::MAX)
        .filter(|bits| (bits >> 10) & 0x1f != 0x1f)
        .map(math::widen_f16)
        .collect();
    let n = w.len();
    for x in [1.0f32, -3.0, f32::from_bits(1)] {
        for chains in [Chains::One, Chains::Two] {
            let what = format!("every binary16 weight, x = {x:e}, {chains:?}");
            let scalar = across_tiers(&what, |tier| {
                run_matvec(tier, chains, &w, &[x], (1, n), Layout::Contiguous)
            });
            assert_eq!(
                scalar,
                expected_matvec(chains, &w, &[x], n),
                "{what}: scalar differs from the definition"
            );
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Refusals.

/// Sizes that do not fit are a `ShapeError`, and the output is left as it was.
#[test]
fn sizes_that_do_not_fit_are_refused() {
    let a = vec![1.0f32; 6];
    let b = vec![1.0f32; 12];
    for tier in tiers() {
        let a_view = Matrix::new(&a, 2, 3).expect("A [2][3]");
        let b_view = Matrix::new(&b, 3, 4).expect("B [3][4]");
        let b_wrong = Matrix::new(&b, 4, 3).expect("B [4][3]");
        let mut c = vec![SENTINEL; 12];
        let refused: [(&str, Result<(), ShapeError>); 5] = [
            (
                "K differs",
                dense::dense(
                    tier,
                    a_view,
                    b_wrong,
                    None,
                    MatrixMut::new(&mut c[..6], 2, 3).expect("C"),
                ),
            ),
            (
                "C has too few rows",
                dense::dense(
                    tier,
                    a_view,
                    b_view,
                    None,
                    MatrixMut::new(&mut c[..4], 1, 4).expect("C"),
                ),
            ),
            (
                "C has too many columns",
                dense::dense(
                    tier,
                    a_view,
                    b_view,
                    None,
                    MatrixMut::new(&mut c[..10], 2, 5).expect("C"),
                ),
            ),
            (
                "the bias is short",
                dense::dense(
                    tier,
                    a_view,
                    b_view,
                    Some(&[0.0; 3]),
                    MatrixMut::new(&mut c[..8], 2, 4).expect("C"),
                ),
            ),
            (
                "the bias is long",
                dense::dense(
                    tier,
                    a_view,
                    b_view,
                    Some(&[0.0; 5]),
                    MatrixMut::new(&mut c[..8], 2, 4).expect("C"),
                ),
            ),
        ];
        for (what, result) in refused {
            assert!(
                result.is_err(),
                "dense on {}: {what} was accepted",
                tier.name()
            );
        }
        assert_bits("dense refused: C untouched", &[SENTINEL; 12], &c);

        let mut out = vec![SENTINEL; 5];
        let b_packed = PackedMatrix::new(b_view);
        for chains in [Chains::One, Chains::Two] {
            assert!(
                dense::matvec(tier, chains, &b_packed, &[1.0; 2], &mut out[..4]).is_err(),
                "matvec on {}: a short x was accepted",
                tier.name()
            );
            assert!(
                dense::matvec(tier, chains, &b_packed, &[1.0; 4], &mut out[..4]).is_err(),
                "matvec on {}: a long x was accepted",
                tier.name()
            );
            assert!(
                dense::matvec(tier, chains, &b_packed, &[1.0; 3], &mut out[..5]).is_err(),
                "matvec on {}: a long out was accepted",
                tier.name()
            );
            assert!(
                dense::matvec(tier, chains, &b_packed, &[1.0; 3], &mut out[..3]).is_err(),
                "matvec on {}: a short out was accepted",
                tier.name()
            );
        }
        assert_bits("matvec refused: out untouched", &[SENTINEL; 5], &out);
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Speed, measured and printed, not checked. Ignored by default: `cargo test --release --test dense -- --ignored
// --nocapture speed`.

/// Values for a matrix: `count` of them from a seed.
type Draw = dyn Fn(usize, u64) -> Vec<f32>;

/// Prints each tier's fused multiply-adds per second, one thread, on the shapes above.
#[test]
#[ignore = "a measurement, not a check: run it in release with --ignored --nocapture"]
fn speed() {
    use std::time::Instant;
    let report = |what: &str, fmas: usize, run: &mut dyn FnMut()| {
        run();
        let mut repeats = 0usize;
        let start = Instant::now();
        while start.elapsed().as_secs_f64() < 1.0 {
            run();
            repeats += 1;
        }
        let seconds = start.elapsed().as_secs_f64() / repeats as f64;
        println!(
            "{what}: {:.2} G fma/s ({:.3} ms per call)",
            fmas as f64 / seconds / 1e9,
            seconds * 1e3
        );
    };
    for tier in tiers() {
        // Attention's position scores: one row against a window of a `[128][375]` matrix, many times.
        {
            let (k, n, stride) = (128, 188, 375);
            let a = random(k, 6, 1.0);
            let b = random(k * stride, 7, 1.0);
            let mut c = vec![0.0f32; n];
            let window = Matrix::new(&b, k, stride)
                .ok()
                .and_then(|b| b.cols_range(100..100 + n))
                .expect("B window");
            report(
                &format!(
                    "dense [1][{k}]x[{k}][{n}] of a [{k}][{stride}] on {}",
                    tier.name()
                ),
                k * n,
                &mut || {
                    dense::dense(
                        tier,
                        Matrix::new(&a, 1, k).expect("A"),
                        window,
                        None,
                        MatrixMut::new(&mut c, 1, n).expect("C"),
                    )
                    .expect("sizes fit");
                },
            );
        }
        for (m, k, n) in [(1500, 400, 514), (188, 4096, 1024), (188, 128, 188)] {
            let a = random(m * k, 1, 1.0);
            let b = random(k * n, 2, 1.0);
            let bias = random(n, 3, 1.0);
            let mut c = vec![0.0f32; m * n];
            report(
                &format!("dense [{m}][{k}]x[{k}][{n}] on {}", tier.name()),
                m * k * n,
                &mut || {
                    dense::dense(
                        tier,
                        Matrix::new(&a, m, k).expect("A"),
                        Matrix::new(&b, k, n).expect("B"),
                        Some(&bias),
                        MatrixMut::new(&mut c, m, n).expect("C"),
                    )
                    .expect("sizes fit");
                },
            );
        }
        // The decoder's products: one matrix again and again, then the five a step and a decision read in turn
        // (about 24 MB in f32, more than a core's L2 cache holds), each as `f32` values and as binary16 values.
        let (k, n) = (640, 2560);
        let x = random(k, 5, 1.0);
        let mut out = vec![0.0f32; 2560];
        let shapes = [
            (640, 2560),
            (640, 2560),
            (640, 2560),
            (640, 640),
            (640, 1030),
        ];
        let f32_values = |count, seed| random(count, seed, 1.0);
        let draws: [(&Draw, &str); 2] = [
            (&f32_values, "f32 values"),
            (&binary16_values, "binary16 values"),
        ];
        for (values, what) in draws {
            let one = PackedMatrix::new(Matrix::new(&values(k * n, 4), k, n).expect("W"));
            for chains in [Chains::One, Chains::Two] {
                report(
                    &format!("matvec [{k}][{n}] {chains:?}, {what}, on {}", tier.name()),
                    k * n,
                    &mut || {
                        dense::matvec(tier, chains, &one, &x, &mut out).expect("sizes fit");
                    },
                );
            }
            let set: Vec<PackedMatrix> = shapes
                .iter()
                .enumerate()
                .map(|(i, &(k, n))| {
                    PackedMatrix::new(Matrix::new(&values(k * n, 10 + i as u64), k, n).expect("W"))
                })
                .collect();
            report(
                &format!(
                    "matvec, a decoder step's five matrices in turn, Two, {what}, on {}",
                    tier.name()
                ),
                shapes.iter().map(|(k, n)| k * n).sum(),
                &mut || {
                    for w in &set {
                        dense::matvec(tier, Chains::Two, w, &x, &mut out[..w.cols()])
                            .expect("sizes fit");
                    }
                },
            );
        }
    }
}
