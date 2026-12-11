//! The scalar reference of the convolutions. Shapes are checked by the caller.
//!
//! Each output position's channels are accumulated in place in the output: the channel loop is innermost and every
//! channel is its own chain from its bias, taken through the taps in the specification's order, so the compiler may
//! vectorise across channels without changing a bit.

use std::ops::Range;

use super::Grid;
use crate::math;
use crate::{Matrix, MatrixMut};

/// The taps of a 3x3, stride-2, padding-1 convolution that fall inside the input for output position `(t, f)`, in
/// the specification's order (`kt` outer, `kf` inner): each as the tap's index `3 kt + kf` and the input position's
/// index `ti * F + fi`. At most nine.
pub(super) fn taps_inside(grid: Grid, t: usize, f: usize) -> impl Iterator<Item = (usize, usize)> {
    (0..3usize).flat_map(move |kt| {
        (0..3usize).filter_map(move |kf| {
            let ti = (2 * t + kt).checked_sub(1).filter(|&ti| ti < grid.time)?;
            let fi = (2 * f + kf).checked_sub(1).filter(|&fi| fi < grid.freq)?;
            Some((3 * kt + kf, ti * grid.freq + fi))
        })
    })
}

/// The rows of `DWTIME` that fall inside `0..time` for output row `t`, in increasing `j`: each as the tap `j` and
/// the input row `t + j - 4`.
pub(super) fn rows_inside(time: usize, t: usize) -> impl Iterator<Item = (usize, usize)> {
    (0..9usize).filter_map(move |j| {
        let row = (t + j).checked_sub(4).filter(|&row| row < time)?;
        Some((j, row))
    })
}

/// The first subsampling convolution, then `RELU`.
pub(super) fn conv3x3_s2_relu(
    input: &[f32],
    grid: Grid,
    taps: &[f32],
    bias: &[f32],
    rows: Range<usize>,
    out: &mut [f32],
) {
    let channels = bias.len();
    let freq = grid.halved(channels).freq;
    for (t, out_row) in rows.zip(out.chunks_exact_mut(freq * channels)) {
        for (f, acc) in out_row.chunks_exact_mut(channels).enumerate() {
            conv0_position(input, grid, taps, bias, (t, f), 0..channels, acc);
        }
    }
}

/// Channels `range` of the first convolution and its `RELU` at output position `(t, f)`, into `acc` (one value per
/// channel of `range`). The NEON tier finishes the channels after its last whole vector with it.
pub(super) fn conv0_position(
    input: &[f32],
    grid: Grid,
    taps: &[f32],
    bias: &[f32],
    (t, f): (usize, usize),
    range: Range<usize>,
    acc: &mut [f32],
) {
    let channels = bias.len();
    acc.copy_from_slice(&bias[range.clone()]);
    for (tap, at) in taps_inside(grid, t, f) {
        let value = input[at];
        let weights = &taps[tap * channels + range.start..tap * channels + range.end];
        for (acc, weight) in acc.iter_mut().zip(weights) {
            *acc = math::fma(*weight, value, *acc);
        }
    }
    for acc in acc {
        *acc = math::relu(*acc);
    }
}

/// A depthwise 3x3 stride-2 convolution.
pub(super) fn depthwise3x3_s2(
    input: &[f32],
    grid: Grid,
    taps: &[f32],
    bias: &[f32],
    rows: Range<usize>,
    out: &mut [f32],
) {
    let channels = grid.channels;
    let freq = grid.halved(channels).freq;
    for (t, out_row) in rows.zip(out.chunks_exact_mut(freq * channels)) {
        for (f, acc) in out_row.chunks_exact_mut(channels).enumerate() {
            depthwise_position(input, grid, taps, bias, (t, f), 0..channels, acc);
        }
    }
}

/// Channels `range` of the depthwise convolution at output position `(t, f)`, into `acc` (one value per channel
/// of `range`). The NEON tier finishes the channels after its last whole vector with it.
pub(super) fn depthwise_position(
    input: &[f32],
    grid: Grid,
    taps: &[f32],
    bias: &[f32],
    (t, f): (usize, usize),
    range: Range<usize>,
    acc: &mut [f32],
) {
    let channels = grid.channels;
    acc.copy_from_slice(&bias[range.clone()]);
    for (tap, at) in taps_inside(grid, t, f) {
        let values = &input[at * channels + range.start..at * channels + range.end];
        let weights = &taps[tap * channels + range.start..tap * channels + range.end];
        for ((acc, weight), value) in acc.iter_mut().zip(weights).zip(values) {
            *acc = math::fma(*weight, *value, *acc);
        }
    }
}

/// The depthwise time convolution, then `SILU`.
pub(super) fn depthwise_time9_silu(
    g: Matrix<'_>,
    taps: &[f32],
    bias: &[f32],
    rows: Range<usize>,
    mut out: MatrixMut<'_>,
) {
    let channels = g.cols();
    for (r, t) in rows.enumerate() {
        let Some(acc) = out.row_mut(r) else {
            return;
        };
        time9_row(g, taps, bias, t, 0..channels, acc);
    }
}

/// Channels `range` of `DWTIME` then `SILU` at row `t`, into `acc` (one value per channel of `range`). The NEON
/// tier finishes the channels after its last whole vector with it.
pub(super) fn time9_row(
    g: Matrix<'_>,
    taps: &[f32],
    bias: &[f32],
    t: usize,
    range: Range<usize>,
    acc: &mut [f32],
) {
    let channels = g.cols();
    acc.copy_from_slice(&bias[range.clone()]);
    for (j, row) in rows_inside(g.rows(), t) {
        let Some(values) = g.row(row) else {
            continue;
        };
        let values = &values[range.clone()];
        let weights = &taps[j * channels + range.start..j * channels + range.end];
        for ((acc, weight), value) in acc.iter_mut().zip(weights).zip(values) {
            *acc = math::fma(*weight, *value, *acc);
        }
    }
    for acc in acc {
        *acc = math::silu(*acc);
    }
}
