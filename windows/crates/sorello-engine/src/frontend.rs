//! The audio front end: samples to normalised log-mel features (part 1, section 4).
//!
//! Every value is computed in the specification's order of operations, so the features are the reference engine's bit
//! for bit. Three steps run on the pool, each output row computed whole by one thread: the frames' spectra and powers
//! (framing, the DFT product with `K = 400`, the power), the mel product (`K = 257`), and the log. The normalisation is
//! one serial pass in `f64`.

use std::f64::consts::PI;
use std::ops::Range;

use sorello_kernels::dense::dense;
use sorello_kernels::math::logf;
use sorello_kernels::{Matrix, MatrixMut};

use crate::dims::{BINS, HOP, MELS, WINDOW};
use crate::error::Failure;
use crate::model::{Compute, Features, MAX_CHUNK_SAMPLES};
use crate::probe::{Point, Probe, Value};
use crate::weights::FrontEndWeights;

/// The DFT's length: the basis's angles are multiples of `2 pi / 512` (part 1, 4.3).
const FFT: usize = 512;
/// The basis's width: the 257 cosines, then the 257 sines.
const SPECTRUM: usize = 2 * BINS;
/// How far before frame `t`'s hop the window's first tap sits: the 256 samples of centring padding less the
/// window's offset of 56 within the 512-sample frame (part 1, 4.2).
const LEAD: usize = 200;
/// The pre-emphasis coefficient, `0.97` as `f32` (part 1, 4.1).
const PRE_EMPHASIS: f32 = f32::from_bits(0x3F78_51EC);
/// The guard added to every mel energy before the log, `2^-24` (part 1, 4.5).
const LOG_GUARD: f32 = f32::from_bits(0x3380_0000);
/// The normalisation's epsilon: `1e-5` as `f32`, widened to `f64` (part 1, 4.6). Not the `f64` nearest `1e-5`.
const EPSILON: f64 = f64::from_bits(0x3EE4_F8B5_8000_0000);

/// The real DFT's basis, `[400][514]` `f32`, `k`-major: for window tap `m`, the 257 cosines then the 257 sines of
/// `2 pi ((j m) mod 512) / 512`, each the platform's `f64` cosine or sine rounded to `f32` (part 1, 4.3). Built once
/// per model; its SHA-256 is fixed by the specification, which proves the platform's `f64` trigonometry.
#[derive(Debug)]
pub(crate) struct DftBasis {
    values: Vec<f32>,
}

impl DftBasis {
    /// Builds the basis.
    pub(crate) fn new() -> DftBasis {
        DftBasis { values: basis() }
    }
}

/// The basis's values, `WINDOW * 2 * BINS` of them. The `f64` cosine and sine are the one library call the front
/// end makes; every real `libm` gives the same `f32` table (part 1, 4.3), and a test checks its hash.
fn basis() -> Vec<f32> {
    let mut values = vec![0.0f32; WINDOW * SPECTRUM];
    for (m, row) in values.as_chunks_mut::<SPECTRUM>().0.iter_mut().enumerate() {
        let (cosines, sines) = row.split_at_mut(BINS);
        for (j, (cosine, sine)) in cosines.iter_mut().zip(sines).enumerate() {
            let q = (j * m) % FFT;
            let angle = ((2.0 * PI) * q as f64) / FFT as f64;
            *cosine = angle.cos() as f32;
            *sine = angle.sin() as f32;
        }
    }
    values
}

/// Part 1, sections 4.1 to 4.6: pre-emphasis, framing with the window, the spectrum as a dense product with the
/// basis (`K = 400`), power, the mel product (`K = 257`), `logf` with its guard, and per-feature normalisation in
/// `f64`. `samples` must be at least 160 and at most `MAX_CHUNK_SAMPLES` long, all finite (checked first), and the
/// features computed from them must be finite (checked last, ruling E25; both fail with `NonFiniteAudio`). Records
/// `Power`, `Mel`, `LogMel`, `NormMean`, `NormInvStd` and `Features`, in that order, once all are computed; a refusal
/// records nothing.
pub(crate) fn features(
    compute: Compute<'_>,
    weights: &FrontEndWeights,
    basis: &DftBasis,
    samples: &[f32],
    probe: &mut dyn Probe,
) -> Result<Features, Failure> {
    if !samples.iter().all(|sample| sample.is_finite()) {
        return Err(Failure::NonFiniteAudio);
    }
    if samples.len() < HOP {
        return Err(Failure::AudioTooShort);
    }
    if samples.len() > MAX_CHUNK_SAMPLES {
        return Err(Failure::AudioTooLong);
    }
    let frames = samples.len() / HOP;
    let basis = Matrix::new(&basis.values, WINDOW, SPECTRUM)?;
    let filterbank = Matrix::new(&weights.filterbank, BINS, MELS)?;

    let mut power = vec![0.0f32; frames * BINS];
    compute
        .pool
        .split(MatrixMut::new(&mut power, frames, BINS)?, |rows, part| {
            spectral_power(compute, samples, &weights.window, basis, rows, part)
        })?;

    let mut mel = vec![0.0f32; frames * MELS];
    let power_rows = Matrix::new(&power, frames, BINS)?;
    compute
        .pool
        .split(MatrixMut::new(&mut mel, frames, MELS)?, |rows, part| {
            let input = power_rows.rows_range(rows).ok_or(OUTSIDE)?;
            Ok::<(), Failure>(dense(compute.tier, input, filterbank, None, part)?)
        })?;

    // The log goes into a buffer of its own: the energies are recorded only once the features are known to be
    // finite, so that a refusal records nothing.
    let mut log_mel = mel.clone();
    compute.pool.split(
        MatrixMut::new(&mut log_mel, frames, MELS)?,
        |_, mut part| {
            for row in 0..part.rows() {
                for value in part.row_mut(row).into_iter().flatten() {
                    *value = logf(*value + LOG_GUARD);
                }
            }
            Ok::<(), Failure>(())
        },
    )?;

    let (mean, inverse) = statistics(&log_mel, frames);
    let normalised: Vec<f32> = log_mel
        .as_chunks::<MELS>()
        .0
        .iter()
        .flat_map(|row| {
            row.iter()
                .zip(mean.iter().zip(&inverse))
                .map(|(&value, (&mean, &inverse))| ((f64::from(value) - mean) * inverse) as f32)
        })
        .collect();
    // Ruling E25: samples so large that the spectrum overflows give features that are not finite, which the
    // subsampling's RELU would quietly turn into zeros. They are refused as audio that is not finite.
    if !normalised.iter().all(|value| value.is_finite()) {
        return Err(Failure::NonFiniteAudio);
    }
    probe.record(Point::Power, Value::F32(&power));
    probe.record(Point::Mel, Value::F32(&mel));
    probe.record(Point::LogMel, Value::F32(&log_mel));
    probe.record(Point::NormMean, Value::F64(&mean));
    probe.record(Point::NormInvStd, Value::F64(&inverse));
    probe.record(Point::Features, Value::F32(&normalised));
    Ok(Features::new(normalised)?)
}

/// A row range the pool gave that is not in the output: a broken invariant of the pool.
const OUTSIDE: Failure = Failure::Internal(sorello_kernels::ShapeError {
    what: "front end: a part's rows lie outside the frames",
});

/// The power spectra of frames `rows` into `part` (`[rows][257]`): each frame windowed (4.1, 4.2), its spectrum
/// as one dense product with the basis (4.3), then each bin's power (4.4). The framed waveform and the spectrum
/// are this part's own, and the waveform is zeroed once the spectrum is computed.
fn spectral_power(
    compute: Compute<'_>,
    samples: &[f32],
    window: &[f32],
    basis: Matrix<'_>,
    rows: Range<usize>,
    mut part: MatrixMut<'_>,
) -> Result<(), Failure> {
    let count = rows.len();
    let mut framed = vec![0.0f32; count * WINDOW];
    for (frame, t) in framed.as_chunks_mut::<WINDOW>().0.iter_mut().zip(rows) {
        windowed(samples, window, t, frame);
    }
    let mut spectrum = vec![0.0f32; count * SPECTRUM];
    let product = dense(
        compute.tier,
        Matrix::new(&framed, count, WINDOW)?,
        basis,
        None,
        MatrixMut::new(&mut spectrum, count, SPECTRUM)?,
    );
    // Privacy, as the reference engine: the waveform's copy is cleared as soon as the spectrum exists. `black_box`
    // keeps the compiler from dropping the stores as dead before the buffer is freed.
    framed.fill(0.0);
    std::hint::black_box(&mut framed);
    product?;
    for (row, bins) in spectrum.as_chunks::<SPECTRUM>().0.iter().enumerate() {
        let (re, im) = bins.split_at(BINS);
        let out = part.row_mut(row).ok_or(OUTSIDE)?;
        for ((out, &re), &im) in out.iter_mut().zip(re).zip(im) {
            *out = power(re, im);
        }
    }
    Ok(())
}

/// Frame `t` of the pre-emphasised signal, windowed (part 1, 4.1 and 4.2): tap `m` reads sample
/// `160 t - 200 + m`, and taps outside the samples are `+0`. Pre-emphasis is computed per tap from the samples, so
/// the filtered signal is never stored whole; each value is the same two `f32` operations either way.
fn windowed(samples: &[f32], window: &[f32], t: usize, frame: &mut [f32]) {
    let start = t * HOP;
    for (m, (out, &weight)) in frame.iter_mut().zip(window).enumerate() {
        *out = match (start + m).checked_sub(LEAD) {
            Some(i) => pre_emphasised(samples, i).map_or(0.0, |sample| sample * weight),
            None => 0.0,
        };
    }
}

/// Sample `i` after pre-emphasis (part 1, 4.1), or `None` past the end: `x[0]` itself, then
/// `x[i] - f32(0.97 x[i-1])`, a separate multiply and subtraction (Rust never fuses them).
fn pre_emphasised(samples: &[f32], i: usize) -> Option<f32> {
    let sample = *samples.get(i)?;
    Some(
        match i.checked_sub(1).and_then(|previous| samples.get(previous)) {
            Some(&previous) => {
                let product = PRE_EMPHASIS * previous;
                sample - product
            }
            None => sample,
        },
    )
}

/// One bin's power (part 1, 4.4): the magnitude as PyTorch computes it, then squared, every step rounded to `f32`.
fn power(re: f32, im: f32) -> f32 {
    let a = re * re;
    let b = im * im;
    let magnitude = (a + b).sqrt();
    magnitude * magnitude
}

/// Each band's mean and `1 / (std + eps)` over the `frames` frames of `log_mel` (part 1, 4.6 steps 1 to 4), in
/// `f64`, summing frames in order. The deviation is the unbiased one; with one frame it is `0`.
fn statistics(log_mel: &[f32], frames: usize) -> (Vec<f64>, Vec<f64>) {
    let count = frames as f64;
    let mut sums = vec![0.0f64; MELS];
    for row in log_mel.as_chunks::<MELS>().0 {
        for (sum, &value) in sums.iter_mut().zip(row) {
            *sum += f64::from(value);
        }
    }
    let mean: Vec<f64> = sums.iter().map(|sum| sum / count).collect();
    let mut squares = vec![0.0f64; MELS];
    for row in log_mel.as_chunks::<MELS>().0 {
        for ((square, &value), &mean) in squares.iter_mut().zip(row).zip(&mean) {
            let d = f64::from(value) - mean;
            *square += d * d;
        }
    }
    let inverse = squares
        .iter()
        .map(|&square| {
            let deviation = if frames > 1 {
                (square / (count - 1.0)).sqrt()
            } else {
                0.0
            };
            1.0 / (deviation + EPSILON)
        })
        .collect();
    (mean, inverse)
}

/// The basis is crate-private, so its checks are here rather than in `tests/frontend.rs`: the table's SHA-256
/// (part 1, 4.3), which proves the platform's `f64` cosine and sine (checked on Windows: `VERIFICATION.md`), the values
/// the specification names, and the reference engine's table when the golden data is present.
#[cfg(test)]
mod tests {
    use super::*;

    /// Part 1, 4.3's whole-table check.
    const BASIS_SHA256: &str = "b6ee99c70feca5ba452436355ed4521d481e19314659145f2cfba9cf9ab4112b";

    /// The basis as 822 400 little-endian bytes, `m`-major.
    fn basis_bytes() -> Vec<u8> {
        DftBasis::new()
            .values
            .iter()
            .flat_map(|value| value.to_le_bytes())
            .collect()
    }

    #[test]
    fn the_basis_has_the_specified_hash() {
        let bytes = basis_bytes();
        assert_eq!(bytes.len(), 822_400);
        assert_eq!(hex(&sha256(&bytes)), BASIS_SHA256);
    }

    /// The examples of part 1, 4.3, each at a tap `m` and bin `j` with `(j m) mod 512 = q`.
    #[test]
    fn the_basis_holds_the_specified_values() {
        let basis = DftBasis::new();
        let at = |m: usize, column: usize| basis.values[m * SPECTRUM + column].to_bits();
        // q = 1: m = 1, j = 1.
        assert_eq!(at(1, 1), 0x3F7F_FB11);
        assert_eq!(at(1, BINS + 1), 0x3C49_0E90);
        // q = 64: m = 1, j = 64.
        assert_eq!(at(1, 64), 0x3F35_04F3);
        assert_eq!(at(1, BINS + 64), 0x3F35_04F3);
        // q = 511: m = 511 is past the window, so m = 7, j = 73 (7 * 73 = 511).
        assert_eq!(at(7, 73), 0x3F7F_FB11);
        assert_eq!(at(7, BINS + 73), 0xBC49_0E90);
        // No exact zeros: cos at q = 128, sin at q = 256, cos at q = 384 (m = 1, 2, 3 with j = 128).
        assert_eq!(at(1, 128), 0x248D_3132);
        assert_eq!(at(2, BINS + 128), 0x250D_3132);
        assert_eq!(at(3, 128), 0xA553_C9CA);
        // q = 0 everywhere in row 0: cosine 1, sine +0.
        assert!((0..BINS).all(|j| at(0, j) == 0x3F80_0000 && at(0, BINS + j) == 0));
    }

    /// The constants are the bits part 1, section 4 gives.
    #[test]
    fn the_constants_have_the_specified_bits() {
        assert_eq!(PRE_EMPHASIS, 0.97f32);
        assert_eq!(LOG_GUARD, 1.0 / 16_777_216.0);
        assert_eq!(EPSILON, f64::from(1e-5f32));
        assert_ne!(EPSILON, 1e-5f64);
    }

    /// The table equals the reference engine's (`oracle-a/i8x2/model/dft_basis`), when `SORELLO_GOLDEN_DIR` is set.
    /// Skipped loudly without it, and failed instead when `SORELLO_REQUIRE_GOLDEN` is set, as the contract tests do.
    #[test]
    fn the_basis_is_the_reference_engines() {
        use std::io::Write;
        let Some(golden) = std::env::var_os("SORELLO_GOLDEN_DIR") else {
            assert!(
                std::env::var_os("SORELLO_REQUIRE_GOLDEN").is_none(),
                "SORELLO_REQUIRE_GOLDEN is set but SORELLO_GOLDEN_DIR is not"
            );
            let _ = writeln!(
                std::io::stderr(),
                "\n*** SKIPPED the_basis_is_the_reference_engines: SORELLO_GOLDEN_DIR is not set ***\n"
            );
            return;
        };
        let path = std::path::Path::new(&golden).join("oracle-a/i8x2/model/dft_basis.f32");
        let expected = std::fs::read(&path)
            .unwrap_or_else(|error| panic!("cannot read the golden basis: {error}"));
        assert!(
            expected == basis_bytes(),
            "the basis differs from the reference engine's"
        );
    }

    fn hex(bytes: &[u8]) -> String {
        bytes.iter().map(|byte| format!("{byte:02x}")).collect()
    }

    /// SHA-256 (FIPS 180-4), from `sha2`, the crate that checks the model.
    fn sha256(message: &[u8]) -> [u8; 32] {
        use sha2::Digest;
        sha2::Sha256::digest(message).into()
    }
}
