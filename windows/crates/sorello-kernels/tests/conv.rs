//! The `conv` group's contract: the subsampling's 3x3 stride-2 convolutions (part 2, 5.2) and the conformer's
//! depthwise time convolution (part 2, 5.3). Hand cases at the edges against the specification's formula written
//! out here, the cross-tier identity on random grids of odd and even sizes and the encoder's own shapes, every
//! division of the output rows, strided views, and the refusals of sizes that do not fit.

mod support;

use std::ops::Range;

use sorello_kernels::conv::{self, Grid};
use sorello_kernels::math;
use sorello_kernels::{Matrix, MatrixMut, ShapeError, Tier};
use support::{across_tiers, assert_bits, bits, mixed, random, tiers};

/// Part 2, 5.2, written out one element at a time: output `(t, f, ch)` of a 3x3, stride-2, padding-1 convolution
/// whose input is `input` on `grid`. `depthwise` reads input channel `ch`; otherwise the input has one channel.
/// Taps outside the input are skipped.
fn spec_3x3(
    input: &[f32],
    grid: Grid,
    taps: &[f32],
    bias: &[f32],
    depthwise: bool,
    (t, f, ch): (usize, usize, usize),
) -> f32 {
    let channels = bias.len();
    let mut acc = bias[ch];
    for kt in 0..3 {
        for kf in 0..3 {
            let (Some(ti), Some(fi)) = ((2 * t + kt).checked_sub(1), (2 * f + kf).checked_sub(1))
            else {
                continue;
            };
            if ti >= grid.time || fi >= grid.freq {
                continue;
            }
            let value = if depthwise {
                input[(ti * grid.freq + fi) * grid.channels + ch]
            } else {
                input[ti * grid.freq + fi]
            };
            acc = math::fma(taps[(3 * kt + kf) * channels + ch], value, acc);
        }
    }
    acc
}

/// The whole output of [`spec_3x3`] for output rows `rows`, with `RELU` when `relu`.
fn spec_3x3_rows(
    input: &[f32],
    grid: Grid,
    taps: &[f32],
    bias: &[f32],
    depthwise: bool,
    relu: bool,
    rows: Range<usize>,
) -> Vec<f32> {
    let output = grid.halved(bias.len());
    let mut out = Vec::new();
    for t in rows {
        for f in 0..output.freq {
            for ch in 0..output.channels {
                let acc = spec_3x3(input, grid, taps, bias, depthwise, (t, f, ch));
                out.push(if relu { math::relu(acc) } else { acc });
            }
        }
    }
    out
}

/// Part 2, 5.3, written out: row `t`, channel `c` of `DWTIME` then `SILU`, over `g` (`[T][C]`, contiguous).
fn spec_time9(g: &[f32], channels: usize, taps: &[f32], bias: &[f32], t: usize, c: usize) -> f32 {
    let time = g.len() / channels;
    let mut acc = bias[c];
    for j in 0..9 {
        let Some(row) = (t + j).checked_sub(4) else {
            continue;
        };
        if row >= time {
            continue;
        }
        acc = math::fma(taps[j * channels + c], g[row * channels + c], acc);
    }
    math::silu(acc)
}

/// Runs the first convolution on `tier` for output rows `rows`, into a new buffer.
fn conv0(
    tier: Tier,
    input: &[f32],
    grid: Grid,
    taps: &[f32],
    bias: &[f32],
    rows: Range<usize>,
) -> Vec<f32> {
    let output = grid.halved(bias.len());
    let mut out = vec![f32::NAN; rows.len() * output.freq * output.channels];
    conv::conv3x3_s2_relu(tier, input, grid, taps, bias, rows, &mut out).expect("conv3x3_s2_relu");
    out
}

/// Runs a depthwise 3x3 convolution on `tier` for output rows `rows`, into a new buffer.
fn depthwise(
    tier: Tier,
    input: &[f32],
    grid: Grid,
    taps: &[f32],
    bias: &[f32],
    rows: Range<usize>,
) -> Vec<f32> {
    let output = grid.halved(grid.channels);
    let mut out = vec![f32::NAN; rows.len() * output.freq * output.channels];
    conv::depthwise3x3_s2(tier, input, grid, taps, bias, rows, &mut out).expect("depthwise3x3_s2");
    out
}

/// Runs the time convolution on `tier` for rows `rows` of `g` (`[T][C]`, contiguous), into a new buffer.
fn time9(
    tier: Tier,
    g: &[f32],
    channels: usize,
    taps: &[f32],
    bias: &[f32],
    rows: Range<usize>,
) -> Vec<f32> {
    let time = g.len() / channels;
    let mut out = vec![f32::NAN; rows.len() * channels];
    let count = rows.len();
    conv::depthwise_time9_silu(
        tier,
        Matrix::new(g, time, channels).expect("g"),
        taps,
        bias,
        rows,
        MatrixMut::new(&mut out, count, channels).expect("out"),
    )
    .expect("depthwise_time9_silu");
    out
}

/// Taps whose skipped positions are poison: an infinity times the zero a padded input would hold is NaN, so an
/// implementation that multiplies by zero instead of skipping is caught.
fn poisoned_taps(channels: usize, used: &[usize], seed: u64) -> Vec<f32> {
    let mut taps = random(9 * channels, seed, 1.0);
    for tap in 0..9 {
        if !used.contains(&tap) {
            for value in &mut taps[tap * channels..(tap + 1) * channels] {
                *value = f32::INFINITY;
            }
        }
    }
    taps
}

/// A 2x2 input: the one output position reads only taps 4, 5, 7 and 8 (the input's four values, in that order);
/// the other five fall outside and are skipped.
#[test]
fn conv0_on_a_two_by_two_input_skips_the_outside_taps() {
    let grid = Grid {
        time: 2,
        freq: 2,
        channels: 1,
    };
    let input = [0.75f32, -1.25, 2.5, 0.125];
    let channels = 6;
    let taps = poisoned_taps(channels, &[4, 5, 7, 8], 1);
    // A negative bias on some channels, so RELU has something to clamp.
    let bias = [0.5f32, -20.0, -0.0, 1e-3, -1e-3, 3.0];
    let expected: Vec<f32> = (0..channels)
        .map(|ch| {
            let mut acc = bias[ch];
            for (tap, value) in [(4, input[0]), (5, input[1]), (7, input[2]), (8, input[3])] {
                acc = math::fma(taps[tap * channels + ch], value, acc);
            }
            math::relu(acc)
        })
        .collect();
    assert!(expected.iter().all(|value| value.is_finite()));
    assert_eq!(expected[1].to_bits(), 0, "RELU of a negative sum is +0");
    for tier in tiers() {
        let out = conv0(tier, &input, grid, &taps, &bias, 0..1);
        assert_bits(&format!("conv0 2x2 on {}", tier.name()), &expected, &out);
    }
}

/// A 2x2 input with several channels: each output channel reads its own input channel through taps 4, 5, 7, 8.
#[test]
fn depthwise_on_a_two_by_two_input_skips_the_outside_taps() {
    let channels = 5;
    let grid = Grid {
        time: 2,
        freq: 2,
        channels,
    };
    let input = random(4 * channels, 2, 4.0);
    let taps = poisoned_taps(channels, &[4, 5, 7, 8], 3);
    let bias = random(channels, 4, 1.0);
    let expected: Vec<f32> = (0..channels)
        .map(|ch| {
            let mut acc = bias[ch];
            for (tap, position) in [(4, 0), (5, 1), (7, 2), (8, 3)] {
                acc = math::fma(
                    taps[tap * channels + ch],
                    input[position * channels + ch],
                    acc,
                );
            }
            acc
        })
        .collect();
    assert!(expected.iter().all(|value| value.is_finite()));
    for tier in tiers() {
        let out = depthwise(tier, &input, grid, &taps, &bias, 0..1);
        assert_bits(
            &format!("depthwise 2x2 on {}", tier.name()),
            &expected,
            &out,
        );
    }
}

/// A 1x1 input: only the centre tap (4) is inside. No activation on the depthwise step, so a negative sum stays.
#[test]
fn a_one_by_one_input_reads_only_the_centre_tap() {
    let channels = 9;
    let taps = poisoned_taps(channels, &[4], 5);
    let bias = random(channels, 6, 1.0);
    let single = [-3.0f32];
    let grid = Grid {
        time: 1,
        freq: 1,
        channels: 1,
    };
    let many = random(channels, 7, 3.0);
    let depthwise_grid = Grid {
        time: 1,
        freq: 1,
        channels,
    };
    for tier in tiers() {
        let expected: Vec<f32> = (0..channels)
            .map(|ch| math::relu(math::fma(taps[4 * channels + ch], single[0], bias[ch])))
            .collect();
        assert_bits(
            &format!("conv0 1x1 on {}", tier.name()),
            &expected,
            &conv0(tier, &single, grid, &taps, &bias, 0..1),
        );
        let expected: Vec<f32> = (0..channels)
            .map(|ch| math::fma(taps[4 * channels + ch], many[ch], bias[ch]))
            .collect();
        assert!(expected.iter().any(|value| *value < 0.0));
        assert_bits(
            &format!("depthwise 1x1 on {}", tier.name()),
            &expected,
            &depthwise(tier, &many, depthwise_grid, &taps, &bias, 0..1),
        );
    }
}

/// A time convolution over one row reads only the centre tap (`j = 4`): `SILU(fma(w[4][c], g[0][c], b[c]))`.
#[test]
fn time_convolution_of_one_row_reads_only_the_centre_tap() {
    let channels = 7;
    let taps = poisoned_taps(channels, &[4], 8);
    let bias = random(channels, 9, 1.0);
    let g = random(channels, 10, 5.0);
    let expected: Vec<f32> = (0..channels)
        .map(|c| math::silu(math::fma(taps[4 * channels + c], g[c], bias[c])))
        .collect();
    assert!(expected.iter().all(|value| value.is_finite()));
    for tier in tiers() {
        let out = time9(tier, &g, channels, &taps, &bias, 0..1);
        assert_bits(
            &format!("time conv, one row, on {}", tier.name()),
            &expected,
            &out,
        );
    }
}

/// Over three rows, row 0 reads `j = 4, 5, 6`, row 1 reads `j = 3..=5`, row 2 reads `j = 2..=4`, in increasing `j`.
#[test]
fn time_convolution_at_the_edges_follows_the_formula() {
    let channels = 6;
    let g = random(3 * channels, 11, 2.0);
    let taps = poisoned_taps(channels, &[2, 3, 4, 5, 6], 12);
    let bias = random(channels, 13, 1.0);
    let expected: Vec<f32> = (0..3)
        .flat_map(|t| {
            let (g, taps, bias) = (&g, &taps, &bias);
            (0..channels).map(move |c| {
                let mut acc = bias[c];
                for j in 0..9usize {
                    let row = t as isize + j as isize - 4;
                    if (0..3).contains(&row) {
                        acc =
                            math::fma(taps[j * channels + c], g[row as usize * channels + c], acc);
                    }
                }
                math::silu(acc)
            })
        })
        .collect();
    assert!(expected.iter().all(|value| value.is_finite()));
    for tier in tiers() {
        let out = time9(tier, &g, channels, &taps, &bias, 0..3);
        assert_bits(
            &format!("time conv, three rows, on {}", tier.name()),
            &expected,
            &out,
        );
    }
}

/// The random grids of the cross-tier tests: odd and even sizes, and channel counts on every side of a vector.
fn small_grids() -> Vec<(usize, usize)> {
    vec![
        (1, 1),
        (1, 2),
        (2, 1),
        (2, 2),
        (3, 5),
        (4, 6),
        (5, 3),
        (7, 7),
        (8, 9),
        (13, 10),
    ]
}

/// The channel counts the small grids run at.
fn channel_counts() -> Vec<usize> {
    vec![1, 2, 3, 4, 5, 7, 8, 9, 15, 16, 17, 33]
}

/// Every way of dividing output rows `0..n` into `a..b` and `b..c`, for every `a <= b <= c <= n`.
fn every_split(n: usize) -> Vec<(usize, usize, usize)> {
    let mut splits = Vec::new();
    for a in 0..=n {
        for b in a..=n {
            for c in b..=n {
                splits.push((a, b, c));
            }
        }
    }
    splits
}

/// Holds a 3x3 kernel to the formula on `tier`, and every division of its output rows to the whole.
fn check_3x3(what: &str, depthwise_kind: bool, grid: Grid, channels: usize, seed: u64) {
    let input = mixed(grid.len().expect("grid"), seed, 4.0);
    let taps = mixed(9 * channels, seed + 1, 1.0);
    let bias = random(channels, seed + 2, 1.0);
    let output = grid.halved(channels);
    let row = output.freq * channels;
    let run = |tier: Tier, rows: Range<usize>| {
        if depthwise_kind {
            depthwise(tier, &input, grid, &taps, &bias, rows)
        } else {
            conv0(tier, &input, grid, &taps, &bias, rows)
        }
    };
    let whole = across_tiers(what, |tier| bits(&run(tier, 0..output.time)));
    let expected = spec_3x3_rows(
        &input,
        grid,
        &taps,
        &bias,
        depthwise_kind,
        !depthwise_kind,
        0..output.time,
    );
    assert_eq!(
        whole,
        bits(&expected),
        "{what}: not the specification's formula"
    );
    for tier in tiers() {
        for (a, b, c) in every_split(output.time) {
            let mut parts = run(tier, a..b);
            parts.extend(run(tier, b..c));
            assert_eq!(
                bits(&parts),
                whole[a * row..c * row],
                "{what} on {}: rows {a}..{b} and {b}..{c} differ from {a}..{c}",
                tier.name()
            );
        }
    }
}

/// The first convolution, on every small grid and channel count: the formula, every tier, every row division.
#[test]
fn conv0_is_the_formula_on_every_tier_and_every_row_division() {
    for (time, freq) in small_grids() {
        for channels in channel_counts() {
            let grid = Grid {
                time,
                freq,
                channels: 1,
            };
            check_3x3(
                &format!("conv0 {time}x{freq} to {channels} channels"),
                false,
                grid,
                channels,
                (time * 100 + freq * 10 + channels) as u64,
            );
        }
    }
}

/// The depthwise convolution, likewise.
#[test]
fn depthwise_is_the_formula_on_every_tier_and_every_row_division() {
    for (time, freq) in small_grids() {
        for channels in channel_counts() {
            let grid = Grid {
                time,
                freq,
                channels,
            };
            check_3x3(
                &format!("depthwise {time}x{freq}x{channels}"),
                true,
                grid,
                channels,
                (time * 100 + freq * 10 + channels) as u64 + 7,
            );
        }
    }
}

/// The encoder's three 3x3 convolutions at their real sizes for a 15 s chunk: 1500x128 to 750x64x256, then
/// 750x64x256 to 375x32x256, then 375x32x256 to 188x16x256. Every tier gives the scalar bits, and output rows
/// computed in parts (as the engine's threads take them) equal the whole.
#[test]
fn the_encoder_shapes_are_the_same_on_every_tier() {
    let channels = 256;
    let first = Grid {
        time: 1500,
        freq: 128,
        channels: 1,
    };
    let second = first.halved(channels);
    let third = second.halved(channels);
    assert_eq!((third.time, third.freq), (375, 32));
    assert_eq!(
        (third.halved(channels).time, third.halved(channels).freq),
        (188, 16)
    );

    let cases = [(false, first, 31u64), (true, second, 32), (true, third, 33)];
    for (depthwise_kind, grid, seed) in cases {
        let input = mixed(grid.len().expect("grid"), seed, 4.0);
        let taps = random(9 * channels, seed + 1, 0.5);
        let bias = random(channels, seed + 2, 0.5);
        let output = grid.halved(channels);
        let row = output.freq * channels;
        let run = |tier: Tier, rows: Range<usize>| {
            if depthwise_kind {
                depthwise(tier, &input, grid, &taps, &bias, rows)
            } else {
                conv0(tier, &input, grid, &taps, &bias, rows)
            }
        };
        let what = format!(
            "{}x{}x{} to {}x{}",
            grid.time, grid.freq, grid.channels, output.time, output.freq
        );
        let whole = across_tiers(&what, |tier| bits(&run(tier, 0..output.time)));
        // The formula, on the first and last two rows and one in the middle.
        for t in [0, 1, output.time / 2, output.time - 2, output.time - 1] {
            let expected = spec_3x3_rows(
                &input,
                grid,
                &taps,
                &bias,
                depthwise_kind,
                !depthwise_kind,
                t..t + 1,
            );
            assert_eq!(
                bits(&expected),
                whole[t * row..(t + 1) * row],
                "{what}: row {t}"
            );
        }
        let cuts = [
            0,
            1,
            output.time / 3,
            output.time / 2 + 1,
            output.time - 1,
            output.time,
        ];
        for tier in tiers() {
            let mut parts = Vec::new();
            for pair in cuts.windows(2) {
                parts.extend(run(tier, pair[0]..pair[1]));
            }
            assert_eq!(
                bits(&parts),
                whole,
                "{what} on {}: rows in parts",
                tier.name()
            );
        }
    }
}

/// Holds the time convolution on `g` (`[T][C]`) to the formula on every tier, as contiguous and as strided views,
/// and every division of its rows (all of them when `T` is small) to the whole.
fn check_time9(time: usize, channels: usize, seed: u64) {
    let g = mixed(time * channels, seed, 6.0);
    let taps = mixed(9 * channels, seed + 1, 1.0);
    let bias = random(channels, seed + 2, 1.0);
    let what = format!("time conv {time}x{channels}");
    let whole = across_tiers(&what, |tier| {
        bits(&time9(tier, &g, channels, &taps, &bias, 0..time))
    });
    let expected: Vec<f32> = (0..time)
        .flat_map(|t| (0..channels).map(move |c| (t, c)))
        .map(|(t, c)| spec_time9(&g, channels, &taps, &bias, t, c))
        .collect();
    assert_eq!(
        whole,
        bits(&expected),
        "{what}: not the specification's formula"
    );

    // `g` as columns 2.. of a wider matrix, and the output as a strided view; nothing outside it is written.
    let g_stride = channels + 3;
    let mut wide_g = vec![f32::NAN; time * g_stride];
    for t in 0..time {
        wide_g[t * g_stride + 2..t * g_stride + 2 + channels]
            .copy_from_slice(&g[t * channels..(t + 1) * channels]);
    }
    let out_stride = channels + 2;
    let sentinel = f32::from_bits(0x7fc0_beef);
    let strided = across_tiers(&format!("{what}, strided"), |tier| {
        let mut wide_out = vec![sentinel; time * out_stride];
        let view = Matrix::new(&wide_g, time, g_stride)
            .expect("wide g")
            .cols_range(2..2 + channels)
            .expect("g view");
        let out = MatrixMut::strided(&mut wide_out, time, channels, out_stride).expect("out view");
        conv::depthwise_time9_silu(tier, view, &taps, &bias, 0..time, out).expect("time conv");
        let mut inside = Vec::new();
        for (i, value) in wide_out.iter().enumerate() {
            if i % out_stride < channels {
                inside.push(value.to_bits());
            } else {
                assert_eq!(
                    value.to_bits(),
                    sentinel.to_bits(),
                    "{what} on {} wrote outside its view",
                    tier.name()
                );
            }
        }
        inside
    });
    assert_eq!(strided, whole, "{what}: a view changes the result");

    let splits = if time <= 12 {
        every_split(time)
    } else {
        vec![
            (0, 1, time),
            (0, time / 2, time),
            (3, 4, time - 1),
            (0, time - 1, time),
        ]
    };
    for tier in tiers() {
        for (a, b, c) in &splits {
            let mut parts = time9(tier, &g, channels, &taps, &bias, *a..*b);
            parts.extend(time9(tier, &g, channels, &taps, &bias, *b..*c));
            assert_eq!(
                bits(&parts),
                whole[a * channels..c * channels],
                "{what} on {}: rows {a}..{b} and {b}..{c} differ from {a}..{c}",
                tier.name()
            );
        }
    }
}

/// The time convolution on every short length (each edge case of the nine taps) and several channel counts.
#[test]
fn time_convolution_is_the_formula_on_every_tier_and_every_row_division() {
    for time in 1..=12 {
        for channels in channel_counts() {
            check_time9(time, channels, (time * 1000 + channels) as u64);
        }
    }
}

/// The time convolution at the encoder's size for a 15 s chunk: 188 rows of 1024 channels.
#[test]
fn time_convolution_at_the_encoder_size_is_the_same_on_every_tier() {
    check_time9(188, 1024, 77);
}

/// Sizes that do not fit are refused with `ShapeError`, on every tier, and nothing is written.
#[test]
fn shapes_that_do_not_fit_are_refused() {
    for tier in tiers() {
        let refused = |result: Result<(), ShapeError>| result.is_err();
        // conv0: a 4x6 single-channel input to 3 channels gives 2x3x3 = 18 values.
        let grid = Grid {
            time: 4,
            freq: 6,
            channels: 1,
        };
        let input = [1.0f32; 24];
        let taps = [1.0f32; 27];
        let bias = [0.0f32; 3];
        let mut out = [7.0f32; 18];
        assert!(conv::conv3x3_s2_relu(tier, &input, grid, &taps, &bias, 0..2, &mut out).is_ok());
        out = [7.0; 18];
        let wrong_grid = Grid {
            channels: 2,
            ..grid
        };
        assert!(refused(conv::conv3x3_s2_relu(
            tier,
            &[1.0; 48],
            wrong_grid,
            &taps,
            &bias,
            0..2,
            &mut out
        )));
        assert!(refused(conv::conv3x3_s2_relu(
            tier,
            &input[..23],
            grid,
            &taps,
            &bias,
            0..2,
            &mut out
        )));
        assert!(refused(conv::conv3x3_s2_relu(
            tier,
            &input,
            grid,
            &taps[..26],
            &bias,
            0..2,
            &mut out
        )));
        assert!(refused(conv::conv3x3_s2_relu(
            tier,
            &input,
            grid,
            &taps,
            &bias[..2],
            0..2,
            &mut out
        )));
        assert!(refused(conv::conv3x3_s2_relu(
            tier,
            &input,
            grid,
            &taps,
            &bias,
            0..3,
            &mut out
        )));
        assert!(refused(conv::conv3x3_s2_relu(
            tier,
            &input,
            grid,
            &taps,
            &bias,
            0..1,
            &mut out
        )));
        #[allow(clippy::reversed_empty_ranges)]
        let backwards = 2..1;
        assert!(refused(conv::conv3x3_s2_relu(
            tier, &input, grid, &taps, &bias, backwards, &mut out
        )));
        assert_eq!(out, [7.0; 18], "a refused conv0 wrote on {}", tier.name());

        // Depthwise: 4x6x3 to 2x3x3.
        let grid = Grid {
            time: 4,
            freq: 6,
            channels: 3,
        };
        let input = [1.0f32; 72];
        assert!(depthwise_fits(tier, &input, grid, &taps, &bias));
        assert!(refused(conv::depthwise3x3_s2(
            tier,
            &input[..71],
            grid,
            &taps,
            &bias,
            0..2,
            &mut out
        )));
        assert!(refused(conv::depthwise3x3_s2(
            tier,
            &input,
            grid,
            &taps[..18],
            &bias,
            0..2,
            &mut out
        )));
        assert!(refused(conv::depthwise3x3_s2(
            tier,
            &input,
            grid,
            &taps,
            &bias[..2],
            0..2,
            &mut out
        )));
        assert!(refused(conv::depthwise3x3_s2(
            tier,
            &input,
            grid,
            &taps,
            &bias,
            1..3,
            &mut out[..9]
        )));
        assert!(refused(conv::depthwise3x3_s2(
            tier,
            &input,
            grid,
            &taps,
            &bias,
            0..2,
            &mut out[..17]
        )));
        assert_eq!(
            out,
            [7.0; 18],
            "a refused depthwise wrote on {}",
            tier.name()
        );

        // Time convolution: g is 5x3.
        let g = [1.0f32; 15];
        let g = Matrix::new(&g, 5, 3).expect("g");
        let mut out = [7.0f32; 15];
        assert!(refused(conv::depthwise_time9_silu(
            tier,
            g,
            &taps[..26],
            &bias,
            0..5,
            MatrixMut::new(&mut out, 5, 3).expect("out")
        )));
        assert!(refused(conv::depthwise_time9_silu(
            tier,
            g,
            &taps,
            &bias[..2],
            0..5,
            MatrixMut::new(&mut out, 5, 3).expect("out")
        )));
        assert!(refused(conv::depthwise_time9_silu(
            tier,
            g,
            &taps,
            &bias,
            0..6,
            MatrixMut::new(&mut [0.0; 18], 6, 3).expect("out")
        )));
        assert!(refused(conv::depthwise_time9_silu(
            tier,
            g,
            &taps,
            &bias,
            1..5,
            MatrixMut::new(&mut out, 5, 3).expect("out")
        )));
        assert!(refused(conv::depthwise_time9_silu(
            tier,
            g,
            &taps,
            &bias,
            0..5,
            MatrixMut::new(&mut out[..10], 5, 2).expect("out")
        )));
        assert_eq!(
            out,
            [7.0; 15],
            "a refused time convolution wrote on {}",
            tier.name()
        );
    }
}

/// Whether the well-formed depthwise call of the refusal test is accepted (so its refusals are about one size).
fn depthwise_fits(tier: Tier, input: &[f32], grid: Grid, taps: &[f32], bias: &[f32]) -> bool {
    let mut out = [0.0f32; 18];
    conv::depthwise3x3_s2(tier, input, grid, taps, bias, 0..2, &mut out).is_ok()
}

/// Sizes that fit but leave nothing to compute (no channels, no frequencies, no rows, no time) are answered with
/// `Ok` and write nothing, on every tier: never a panic.
#[test]
fn empty_outputs_are_computed_as_nothing() {
    for tier in tiers() {
        let what = |case: &str| format!("{case} on {}", tier.name());
        // conv0 with no frequencies: the input is empty, the output rows hold no values.
        let no_freq = Grid {
            time: 2,
            freq: 0,
            channels: 1,
        };
        let result =
            conv::conv3x3_s2_relu(tier, &[], no_freq, &[0.0; 36], &[0.0; 4], 0..1, &mut []);
        assert_eq!(result, Ok(()), "{}", what("conv0, no frequencies"));
        // conv0 with no output channels.
        let grid = Grid {
            time: 2,
            freq: 2,
            channels: 1,
        };
        let result = conv::conv3x3_s2_relu(tier, &[1.0; 4], grid, &[], &[], 0..1, &mut []);
        assert_eq!(result, Ok(()), "{}", what("conv0, no channels"));
        // The depthwise convolution with no channels, and with no frequencies.
        let no_channels = Grid {
            time: 2,
            freq: 2,
            channels: 0,
        };
        let result = conv::depthwise3x3_s2(tier, &[], no_channels, &[], &[], 0..1, &mut []);
        assert_eq!(result, Ok(()), "{}", what("depthwise, no channels"));
        let no_freq = Grid {
            time: 2,
            freq: 0,
            channels: 4,
        };
        let result =
            conv::depthwise3x3_s2(tier, &[], no_freq, &[0.0; 36], &[0.0; 4], 0..1, &mut []);
        assert_eq!(result, Ok(()), "{}", what("depthwise, no frequencies"));
        // No output rows at all, and no time.
        let mut out = [7.0f32; 0];
        let result = conv::depthwise3x3_s2(
            tier,
            &[1.0; 16],
            Grid {
                time: 2,
                freq: 2,
                channels: 4,
            },
            &[0.0; 36],
            &[0.0; 4],
            1..1,
            &mut out,
        );
        assert_eq!(result, Ok(()), "{}", what("depthwise, no rows"));
        let empty = Grid {
            time: 0,
            freq: 3,
            channels: 1,
        };
        let result = conv::conv3x3_s2_relu(tier, &[], empty, &[0.0; 18], &[0.0; 2], 0..0, &mut []);
        assert_eq!(result, Ok(()), "{}", what("conv0, no time"));
        // The time convolution with no channels, and with no rows.
        let g = Matrix::new(&[], 3, 0).expect("g");
        let result = conv::depthwise_time9_silu(
            tier,
            g,
            &[],
            &[],
            0..3,
            MatrixMut::new(&mut [], 3, 0).expect("out"),
        );
        assert_eq!(result, Ok(()), "{}", what("time9, no channels"));
        let g = Matrix::new(&[], 0, 4).expect("g");
        let result = conv::depthwise_time9_silu(
            tier,
            g,
            &[0.0; 36],
            &[0.0; 4],
            0..0,
            MatrixMut::new(&mut [], 0, 4).expect("out"),
        );
        assert_eq!(result, Ok(()), "{}", what("time9, no rows"));
    }
}
