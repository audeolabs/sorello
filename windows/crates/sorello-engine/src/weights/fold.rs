//! Load-time transformations: layouts the kernels want, and the constants folded once (part 2, 2.3; part 3, 2.2).
//! Each is a pure function of the export's values, and its result is part of the contract.

use std::num::NonZeroUsize;
use std::sync::{Mutex, PoisonError};

use super::names;
use crate::dims::{CONV_TAPS, GATES, HIDDEN, SUB_CHANNELS, SUB_FREQ, TOKEN_ROWS, VOCABULARY};
use crate::error::{LoadError, TensorProblem};

/// A row-major `[outputs][inputs]` matrix laid out `k`-major, `[inputs][outputs]`, as `dense` and `matvec` take it.
/// Only the layout changes, never a value.
pub(super) fn k_major(row_major: Vec<f32>, outputs: usize, inputs: usize) -> Vec<f32> {
    debug_assert_eq!(row_major.len(), outputs * inputs);
    let mut transposed = vec![0.0; row_major.len()];
    for (output, row) in row_major.chunks_exact(inputs).enumerate() {
        for (input, &value) in row.iter().enumerate() {
            transposed[input * outputs + output] = value;
        }
    }
    transposed
}

/// A 3x3 kernel `[C][1][3][3]` (out, in, time, frequency) as tap-major `[9][C]`, tap `3 * kt + kf`
/// (part 2, 2.3 item 2).
pub(super) fn taps_3x3(weight: Vec<f32>, channels: usize) -> Vec<f32> {
    // Each channel's nine values are already in tap order (`kt` outer, `kf` inner), so this is a transpose.
    k_major(weight, channels, 9)
}

/// The subsampling's output weight `[1024][4096]`, whose input `channel * 16 + frequency`, permuted to input
/// `frequency * 256 + channel` (part 2, 2.3 item 4) and laid out `k`-major, `[4096][1024]`.
pub(super) fn subsampling_out(weight: Vec<f32>) -> Vec<f32> {
    let inputs = SUB_CHANNELS * SUB_FREQ;
    let outputs = weight.len() / inputs;
    let mut permuted = vec![0.0; weight.len()];
    for (output, row) in weight.chunks_exact(inputs).enumerate() {
        for channel in 0..SUB_CHANNELS {
            for frequency in 0..SUB_FREQ {
                let input = frequency * SUB_CHANNELS + channel;
                permuted[input * outputs + output] = row[channel * SUB_FREQ + frequency];
            }
        }
    }
    permuted
}

/// The batch norm folded into the depthwise time convolution, in `f64` (part 2, 2.3 item 1): from the weight
/// `[1024][1][9]` and the norm's `gamma`, `beta`, running mean and variance (`[1024]` each), the tap-major taps
/// `[9][1024]` and the bias `[1024]`.
pub(super) fn batch_norm(
    weight: &[f32],
    gamma: &[f32],
    beta: &[f32],
    mean: &[f32],
    variance: &[f32],
) -> (Vec<f32>, Vec<f32>) {
    /// The batch norm's epsilon, the `f64` literal (part 2, 2.3 item 1).
    const EPSILON: f64 = 1e-5;
    let channels = gamma.len();
    let mut taps = vec![0.0; CONV_TAPS * channels];
    let mut bias = vec![0.0; channels];
    for channel in 0..channels {
        // Each operation separately rounded in `f64`; Rust never fuses `a * b + c` on its own.
        let s = f64::from(gamma[channel]) / (f64::from(variance[channel]) + EPSILON).sqrt();
        for tap in 0..CONV_TAPS {
            taps[tap * channels + channel] =
                (f64::from(weight[channel * CONV_TAPS + tap]) * s) as f32;
        }
        let shift = f64::from(mean[channel]) * s;
        bias[channel] = (f64::from(beta[channel]) - shift) as f32;
    }
    (taps, bias)
}

/// The decoder's two bias tables (part 3, 2.2): `table0` `[1025][2560]`, the whole input side of LSTM layer 0
/// per token, summed in `f64` in ascending order and rounded once; and `b1` `[2560]`, `b_ih1 + b_hh1` in `f32`.
/// Fails with `BlankRowNotZero` when the embedding's row 1024 is not all zero.
pub(super) fn decoder_tables(
    embed: &[f32],
    w_ih0: &[f32],
    b_ih0: &[f32],
    b_hh0: &[f32],
    b_ih1: &[f32],
    b_hh1: &[f32],
) -> Result<(Vec<f32>, Vec<f32>), LoadError> {
    // `-0.0 == 0.0`: a negative zero is zero (part 3, 2.1 asks for zero values, not for their bits).
    if !embed[VOCABULARY * HIDDEN..]
        .iter()
        .all(|&value| value == 0.0)
    {
        return Err(LoadError::Tensor {
            name: names::EMBED.to_owned(),
            problem: TensorProblem::BlankRowNotZero,
        });
    }
    // Widening to `f64` is exact, so doing it once changes no value.
    let embed: Vec<f64> = embed.iter().map(|&value| f64::from(value)).collect();
    let weight: Vec<f64> = w_ih0.iter().map(|&value| f64::from(value)).collect();
    let bias: Vec<f64> = (0..GATES)
        .map(|row| f64::from(b_ih0[row]) + f64::from(b_hh0[row]))
        .collect();
    let mut table0 = vec![0.0; TOKEN_ROWS * GATES];
    let (tokens, rows) = (
        embed.as_chunks::<HIDDEN>().0,
        weight.as_chunks::<HIDDEN>().0,
    );
    // 1.7 billion multiply-adds, shared among the machine's cores: each takes whole blocks of tokens from one queue
    // and fills them alone, so no value depends on how many threads there are. The calling thread works too, so a
    // thread that cannot be started only makes it slower.
    let blocks = Mutex::new(table0.chunks_mut(TOKEN_BLOCK * GATES).enumerate());
    let work = || {
        loop {
            let next = blocks.lock().unwrap_or_else(PoisonError::into_inner).next();
            let Some((block, out)) = next else {
                break;
            };
            fill_tokens(tokens, rows, &bias, block * TOKEN_BLOCK, out);
        }
    };
    let threads = std::thread::available_parallelism().map_or(1, NonZeroUsize::get);
    std::thread::scope(|scope| {
        for _ in 1..threads {
            // A thread that cannot be started is no loss: the work it would have taken stays in the queue.
            let _ = std::thread::Builder::new().spawn_scoped(scope, work);
        }
        work();
    });
    let b1 = b_ih1.iter().zip(b_hh1).map(|(&a, &b)| a + b).collect();
    Ok((table0, b1))
}

/// Tokens computed together by [`fill`].
const TOKEN_BLOCK: usize = 4;
/// Gate rows computed together by [`fill`]; divides [`GATES`].
const ROW_BLOCK: usize = 4;

/// `table0`'s rows for the tokens from `first` on that `out` holds, a whole number of rows of [`GATES`].
fn fill_tokens(
    tokens: &[[f64; HIDDEN]],
    rows: &[[f64; HIDDEN]],
    bias: &[f64],
    first: usize,
    out: &mut [f32],
) {
    if out.len() == TOKEN_BLOCK * GATES {
        fill::<TOKEN_BLOCK>(tokens, rows, bias, first, out);
    } else {
        for (t, out) in out.as_chunks_mut::<GATES>().0.iter_mut().enumerate() {
            fill::<1>(tokens, rows, bias, first + t, out);
        }
    }
}

/// `table0`'s rows for tokens `first..first + T`, into `out` (`T` rows of [`GATES`]). Each value is its own running
/// `f64` sum, from 0, over the inputs in ascending order, then plus its bias and rounded once; computing several
/// at a time only interleaves independent sums, so no value changes.
fn fill<const T: usize>(
    tokens: &[[f64; HIDDEN]],
    rows: &[[f64; HIDDEN]],
    bias: &[f64],
    first: usize,
    out: &mut [f32],
) {
    let embed: [&[f64; HIDDEN]; T] = std::array::from_fn(|t| &tokens[first + t]);
    for row in (0..GATES).step_by(ROW_BLOCK) {
        let weight: [&[f64; HIDDEN]; ROW_BLOCK] = std::array::from_fn(|r| &rows[row + r]);
        let mut sums = [[0.0_f64; ROW_BLOCK]; T];
        for input in 0..HIDDEN {
            for (t, sums) in sums.iter_mut().enumerate() {
                let e = embed[t][input];
                for (r, sum) in sums.iter_mut().enumerate() {
                    *sum += weight[r][input] * e;
                }
            }
        }
        for (t, sums) in sums.iter().enumerate() {
            for (r, &sum) in sums.iter().enumerate() {
                out[t * GATES + row + r] = (sum + bias[row + r]) as f32;
            }
        }
    }
}
