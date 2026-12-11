//! A band-limited resampler from any rate in 8–384 kHz to 16 kHz.
//!
//! Output sample `k` is the input's band-limited value at time `k / 16000` s after the first input sample:
//! `y[k] = s · Σᵢ x[i] · g((k·rate/16000 − i) · s)`, where `s = min(rate, 16000) / rate` and `g` is a low-pass
//! kernel whose cut-off is [`CUTOFF`] of the lower of the two rates' Nyquist band. Input before the first sample
//! and after the last counts as zero. The kernel is a Kaiser-windowed sinc read from a table with
//! [`OVERSAMPLING`] entries per unit and linear interpolation between them.
//!
//! Every position is computed in integers (`k·rate` and `i·16000` are exact), so each output sample is a fixed
//! function of `k` and the input samples: how the input is split into calls cannot change a bit of it. The table
//! is built with `+ − × ÷` and `sqrt` alone (no C-runtime `sin` or `exp`), so it is the same on every machine.

use std::fmt;

use crate::format::{FormatError, MAX_RATE, MIN_RATE};

/// The output rate.
pub const OUTPUT_RATE: u32 = 16_000;

/// The kernel's cut-off, as a fraction of the lower rate: halfway between the pass band's edge (0.4) and the
/// Nyquist frequency (0.5).
pub const CUTOFF: f64 = 0.45;
/// The kernel's half-width, in samples at the lower of the two rates.
pub const HALF_WIDTH: u32 = 32;
/// Table entries per unit of the kernel's argument.
pub const OVERSAMPLING: u32 = 512;
/// The Kaiser window's shape parameter.
pub const KAISER_BETA: f64 = 9.0;

/// Resamples one stream to 16 kHz. Keeps the input it still needs between calls. Its `Debug` shows the rate and
/// how far it has got, never the audio it holds.
#[derive(Clone)]
pub struct Resampler {
    rate: u32,
    kind: Kind,
}

#[derive(Clone)]
enum Kind {
    /// 16 kHz in: the output is the input, bit for bit.
    Identity,
    Filter(Box<Filter>),
}

#[derive(Clone)]
struct Filter {
    table: Vec<f64>,
    /// `min(rate, 16000)`.
    lower: u64,
    /// `s`, the gain that keeps the pass band at unity when the kernel is stretched.
    scale: f64,
    /// `HALF_WIDTH · rate · 16000`. Input `i` is inside output `k`'s kernel when
    /// `|k · rate − i · 16000| · lower < reach`.
    reach: u128,
    /// The input still needed, starting at absolute input index `base`.
    pending: Vec<f32>,
    base: u64,
    /// Input frames received so far.
    received: u64,
    /// The next output sample's index.
    next: u64,
}

impl fmt::Debug for Resampler {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut out = f.debug_struct("Resampler");
        out.field("input_rate", &self.rate);
        if let Kind::Filter(filter) = &self.kind {
            out.field("received", &filter.received)
                .field("produced", &filter.next)
                .field("pending", &filter.pending.len());
        }
        out.finish()
    }
}

impl Resampler {
    /// A resampler from `input_rate` frames per second. Refuses a rate outside 8 000–384 000.
    pub fn new(input_rate: u32) -> Result<Self, FormatError> {
        if (MIN_RATE..=MAX_RATE).contains(&input_rate) {
            Ok(Self::in_range(input_rate))
        } else {
            Err(FormatError::RateOutOfRange(input_rate))
        }
    }

    /// A resampler for a rate already known to be in range, as every [`MixFormat`](crate::MixFormat)'s is.
    pub(crate) fn in_range(input_rate: u32) -> Self {
        let kind = if input_rate == OUTPUT_RATE {
            Kind::Identity
        } else {
            let lower = u64::from(input_rate.min(OUTPUT_RATE));
            Kind::Filter(Box::new(Filter {
                table: kernel_table(),
                lower,
                scale: lower as f64 / f64::from(input_rate),
                reach: u128::from(HALF_WIDTH) * u128::from(input_rate) * u128::from(OUTPUT_RATE),
                pending: Vec::new(),
                base: 0,
                received: 0,
                next: 0,
            }))
        };
        Self {
            rate: input_rate,
            kind,
        }
    }

    /// The input rate.
    pub const fn input_rate(&self) -> u32 {
        self.rate
    }

    /// Appends to `out` every output sample whose kernel the input so far covers.
    pub fn process(&mut self, input: &[f32], out: &mut Vec<f32>) {
        match &mut self.kind {
            Kind::Identity => out.extend_from_slice(input),
            Kind::Filter(filter) => {
                filter.pending.extend_from_slice(input);
                filter.received += input.len() as u64;
                filter.produce(self.rate, false, out);
            }
        }
    }

    /// Appends the rest of the output, reading silence after the last input sample. After it, everything this
    /// resampler appended is exactly `ceil(n · 16000 / rate)` samples for `n` input frames.
    pub fn finish(mut self, out: &mut Vec<f32>) {
        if let Kind::Filter(filter) = &mut self.kind {
            filter.produce(self.rate, true, out);
        }
    }
}

impl Filter {
    fn produce(&mut self, rate: u32, finishing: bool, out: &mut Vec<f32>) {
        let rate = u64::from(rate);
        let output_rate = u64::from(OUTPUT_RATE);
        // Output k exists while its time is before the end of the input: k · rate < n · 16000.
        while u128::from(self.next) * u128::from(rate)
            < u128::from(self.received) * u128::from(output_rate)
        {
            let (first, last) = self.support(rate);
            if !finishing && last >= i128::from(self.received) {
                break;
            }
            out.push(self.sample(rate, first, last));
            self.next += 1;
        }
        // Keep only what the next output can read.
        let (first, _) = self.support(rate);
        let keep_from = u64::try_from(first.max(0)).unwrap_or(0);
        if keep_from > self.base {
            let drop = usize::try_from(keep_from - self.base)
                .unwrap_or(usize::MAX)
                .min(self.pending.len());
            self.pending.drain(..drop);
            self.base += drop as u64;
        }
    }

    /// The input indices `first..=last` inside the kernel of the next output sample. Index `i` is inside when
    /// `|k·rate − i·16000| · lower < HALF_WIDTH · rate · 16000`.
    fn support(&self, rate: u64) -> (i128, i128) {
        let centre = i128::from(self.next) * i128::from(rate) * i128::from(self.lower);
        let reach = self.reach as i128;
        let step = i128::from(OUTPUT_RATE) * i128::from(self.lower);
        // first: the least i with (centre − reach) < i · step; last: the greatest i with i · step < centre + reach.
        let first = (centre - reach).div_euclid(step) + 1;
        let last = (centre + reach - 1).div_euclid(step);
        (first, last)
    }

    fn sample(&self, rate: u64, first: i128, last: i128) -> f32 {
        let units = u64::from(OVERSAMPLING) * self.lower;
        let denominator = rate * u64::from(OUTPUT_RATE);
        let centre = i128::from(self.next) * i128::from(rate);
        let mut sum = 0.0_f64;
        for index in first..=last {
            // Inside the kernel, distance · lower < HALF_WIDTH · rate · 16000, so distance · units stays below
            // HALF_WIDTH · OVERSAMPLING · 384000 · 16000 ≈ 1.0e17: it fits in a u64.
            let distance = (centre - index * i128::from(OUTPUT_RATE)).unsigned_abs() as u64;
            // The kernel's argument times OVERSAMPLING, as a whole part and a fraction of `denominator`.
            let position = distance * units;
            let whole = (position / denominator) as usize;
            let fraction = (position % denominator) as f64 / denominator as f64;
            let below = self.table[whole];
            let weight = below + (self.table[whole + 1] - below) * fraction;
            sum += f64::from(self.input(index)) * weight;
        }
        (sum * self.scale) as f32
    }

    fn input(&self, index: i128) -> f32 {
        let Ok(index) = u64::try_from(index) else {
            return 0.0;
        };
        index
            .checked_sub(self.base)
            .and_then(|offset| self.pending.get(usize::try_from(offset).ok()?))
            .copied()
            .unwrap_or(0.0)
    }
}

/// `g(j / OVERSAMPLING)` for `j` in `0..=HALF_WIDTH · OVERSAMPLING`, then one zero so interpolation can read past
/// the last entry.
fn kernel_table() -> Vec<f64> {
    let entries = (HALF_WIDTH * OVERSAMPLING) as usize;
    let window_scale = 1.0 / bessel_i0(KAISER_BETA);
    let mut table = Vec::with_capacity(entries + 2);
    for j in 0..=entries {
        let u = j as f64 / f64::from(OVERSAMPLING);
        let x = u / f64::from(HALF_WIDTH);
        let window = bessel_i0(KAISER_BETA * (1.0 - x * x).max(0.0).sqrt()) * window_scale;
        table.push(2.0 * CUTOFF * sinc(2.0 * CUTOFF * u) * window);
    }
    table.push(0.0);
    table
}

/// `sin(πx) / (πx)`, and 1 at 0.
fn sinc(x: f64) -> f64 {
    if x == 0.0 {
        1.0
    } else {
        sin_pi(x) / (core::f64::consts::PI * x)
    }
}

/// `sin(πx)` for `x ≥ 0`, from its Taylor series after reducing `x` to `[-0.5, 0.5]`. Only `+ − × ÷` and `floor`,
/// which IEEE 754 rounds the same way everywhere.
fn sin_pi(x: f64) -> f64 {
    // sin(π(x + 2)) = sin(πx); then sin(π(1 − y)) = sin(πy) folds [0.5, 1.5] onto [-0.5, 0.5].
    let mut y = x - 2.0 * (x / 2.0).floor();
    if y > 1.5 {
        y -= 2.0;
    } else if y > 0.5 {
        y = 1.0 - y;
    }
    let t = core::f64::consts::PI * y;
    let t2 = t * t;
    // |t| ≤ π/2: the 12th term is below 1e-19.
    let mut term = t;
    let mut sum = t;
    for n in 1..12_u32 {
        let k = f64::from(2 * n);
        term *= -t2 / (k * (k + 1.0));
        sum += term;
    }
    sum
}

/// The modified Bessel function of the first kind, order 0, from its power series.
fn bessel_i0(x: f64) -> f64 {
    let half = x / 2.0;
    let mut term = 1.0_f64;
    let mut sum = 1.0_f64;
    for k in 1..64_u32 {
        let ratio = half / f64::from(k);
        term *= ratio * ratio;
        sum += term;
        if term < sum * 1e-18 {
            break;
        }
    }
    sum
}

#[cfg(test)]
mod tests {
    // These check the table's own maths against the platform's, so far run only on the Mac. The contract tests check
    // the resampler.
    use super::*;

    #[test]
    fn own_sine_matches_the_platform_sine() {
        for step in 0..20_000 {
            let x = f64::from(step) * 0.004_1;
            let ours = sin_pi(x);
            let platform = (core::f64::consts::PI * x).sin();
            assert!(
                (ours - platform).abs() < 1e-13,
                "x = {x}: {ours} vs {platform}"
            );
        }
    }

    #[test]
    fn bessel_matches_known_values() {
        // I0(0) = 1; I0(1) = 1.2660658777520082; I0(9) = 1093.5883545113745 (Abramowitz and Stegun, table 9.8).
        assert_eq!(bessel_i0(0.0), 1.0);
        assert!((bessel_i0(1.0) - 1.266_065_877_752_008_2).abs() < 1e-15);
        assert!((bessel_i0(9.0) / 1_093.588_354_511_374_5 - 1.0).abs() < 1e-14);
    }
}
