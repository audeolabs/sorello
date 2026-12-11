//! The resampler's six rules, with synthetic sines. `examples/measure_resampler.rs` prints the margins.

use sorello_win_capture::{MAX_RATE, MIN_RATE, Resampler};

const COMMON_RATES: [u32; 11] = [
    8_000, 16_000, 22_050, 24_000, 32_000, 44_100, 48_000, 88_200, 96_000, 176_400, 192_000,
];
/// Rates whose ratio to 16 000 does not reduce to small numbers, and the ends of the range.
const ODD_RATES: [u32; 6] = [8_001, 11_025, 15_999, 44_101, 47_999, 383_999];

fn resample(rate: u32, input: &[f32]) -> Vec<f32> {
    let mut resampler = Resampler::new(rate).unwrap();
    let mut out = Vec::new();
    resampler.process(input, &mut out);
    resampler.finish(&mut out);
    out
}

fn sine(rate: u32, hz: f64, frames: usize) -> Vec<f32> {
    (0..frames)
        .map(|n| {
            (0.5 * (2.0 * std::f64::consts::PI * hz * n as f64 / f64::from(rate)).sin()) as f32
        })
        .collect()
}

/// The least-squares fit of `a·sin + b·cos` at `hz` (sample `k` of `samples` at time `(k + offset) / 16000`):
/// the amplitude, the phase delay in seconds, and the RMS of what is left.
fn fit(samples: &[f32], hz: f64, offset: usize) -> (f64, f64, f64) {
    let phase = |k: usize| 2.0 * std::f64::consts::PI * hz * (k + offset) as f64 / 16_000.0;
    let (mut ss, mut sc, mut cc, mut ys, mut yc) = (0.0, 0.0, 0.0, 0.0, 0.0);
    for (k, &y) in samples.iter().enumerate() {
        let (s, c) = phase(k).sin_cos();
        ss += s * s;
        sc += s * c;
        cc += c * c;
        ys += f64::from(y) * s;
        yc += f64::from(y) * c;
    }
    let det = ss * cc - sc * sc;
    let a = (ys * cc - yc * sc) / det;
    let b = (yc * ss - ys * sc) / det;
    let residual = samples
        .iter()
        .enumerate()
        .map(|(k, &y)| {
            let (s, c) = phase(k).sin_cos();
            (f64::from(y) - a * s - b * c).powi(2)
        })
        .sum::<f64>()
        / samples.len() as f64;
    let delay = (-b).atan2(a) / (2.0 * std::f64::consts::PI * hz);
    ((a * a + b * b).sqrt(), delay, residual.sqrt())
}

fn db(ratio: f64) -> f64 {
    20.0 * ratio.log10()
}

/// The output away from the first and last filter lengths (the kernel spans at most 64 output samples).
const MARGIN: usize = 200;

#[test]
fn rule_1_at_16_khz_the_output_is_the_input_bit_for_bit() {
    let input: Vec<f32> = (0..10_000)
        .map(|n| ((n * 7_919) % 2_001) as f32 / 1_000.0 - 1.0)
        .collect();
    let mut resampler = Resampler::new(16_000).unwrap();
    let mut out = Vec::new();
    for piece in input.chunks(333) {
        resampler.process(piece, &mut out);
    }
    resampler.finish(&mut out);
    assert_eq!(out.len(), input.len());
    assert!(
        out.iter()
            .zip(&input)
            .all(|(a, b)| a.to_bits() == b.to_bits())
    );
}

#[test]
fn rule_2_the_output_count_is_exactly_ceil_n_times_16000_over_rate() {
    let mut rates: Vec<u32> = COMMON_RATES.iter().chain(&ODD_RATES).copied().collect();
    rates.extend((MIN_RATE..=MAX_RATE).step_by(9_973));
    rates.extend([MIN_RATE, MAX_RATE]);
    for rate in rates {
        for frames in [0_usize, 1, 2, 3, 47, 160, 481, 4_801] {
            let out = resample(rate, &vec![0.25; frames]);
            let expected = (frames as u64 * 16_000).div_ceil(u64::from(rate));
            assert_eq!(out.len() as u64, expected, "rate {rate}, {frames} frames");
        }
    }
}

#[test]
fn rule_2_also_holds_for_a_long_stream_fed_in_packets() {
    for rate in [44_100, 48_000, 8_000, 383_999] {
        let frames = rate as usize * 3 + 17;
        let mut resampler = Resampler::new(rate).unwrap();
        let mut out = Vec::new();
        let input = vec![0.1_f32; frames];
        for packet in input.chunks(rate as usize / 100) {
            resampler.process(packet, &mut out);
        }
        resampler.finish(&mut out);
        assert_eq!(
            out.len() as u64,
            (frames as u64 * 16_000).div_ceil(u64::from(rate))
        );
    }
}

#[test]
fn rule_3_splitting_the_input_differently_gives_bit_identical_output() {
    for rate in [8_000, 22_050, 44_100, 48_000, 47_999, 192_000] {
        let input = sine(rate, 997.0, rate as usize / 4 + 13);
        let whole = resample(rate, &input);
        // Splits of every size from 1 frame up, including empty calls.
        let mut sizes = [0_usize, 1, 7, 480, 0, 1_031, 2, 4_096].iter().cycle();
        let mut resampler = Resampler::new(rate).unwrap();
        let mut split = Vec::new();
        let mut at = 0;
        while at < input.len() {
            let size = (*sizes.next().unwrap()).min(input.len() - at);
            resampler.process(&input[at..at + size], &mut split);
            at += size;
        }
        resampler.finish(&mut split);
        assert_eq!(split.len(), whole.len(), "rate {rate}");
        assert!(
            split
                .iter()
                .zip(&whole)
                .all(|(a, b)| a.to_bits() == b.to_bits()),
            "rate {rate}"
        );
    }
}

#[test]
fn rule_4_a_sine_in_the_pass_band_keeps_its_amplitude_within_a_tenth_of_a_db_and_its_timing() {
    for rate in COMMON_RATES.iter().chain(&ODD_RATES).copied() {
        let lower = f64::from(rate.min(16_000));
        for fraction in [0.01, 0.1, 0.25, 0.33, 0.4] {
            let hz = fraction * lower;
            let out = resample(rate, &sine(rate, hz, rate as usize / 4));
            let steady = &out[MARGIN..out.len() - MARGIN];
            let (amplitude, delay, _) = fit(steady, hz, MARGIN);
            let gain = db(amplitude / 0.5);
            assert!(gain.abs() <= 0.1, "rate {rate}, {hz} Hz: {gain:+.4} dB");
            // No delay: sample k is the input at k / 16 000 s.
            assert!(
                delay.abs() < 1e-6,
                "rate {rate}, {hz} Hz: delay {delay:e} s"
            );
        }
    }
}

#[test]
fn rule_5_a_sine_at_or_above_8_khz_comes_out_at_least_70_db_down() {
    for rate in [
        22_050, 24_000, 32_000, 44_100, 48_000, 96_000, 192_000, 47_999, 383_999,
    ] {
        let nyquist = f64::from(rate) / 2.0;
        let mut hz = 8_000.0;
        while hz < nyquist {
            let out = resample(rate, &sine(rate, hz, rate as usize / 4));
            let steady = &out[MARGIN..out.len() - MARGIN];
            let rms = (steady.iter().map(|&y| f64::from(y).powi(2)).sum::<f64>()
                / steady.len() as f64)
                .sqrt();
            let level = db(rms * std::f64::consts::SQRT_2 / 0.5);
            assert!(level <= -70.0, "rate {rate}, {hz} Hz: {level:.1} dB");
            hz += (nyquist - 8_000.0) / 13.0 + 1.0;
        }
    }
}

#[test]
fn rule_5_when_upsampling_the_images_above_the_input_nyquist_come_out_at_least_70_db_down() {
    for rate in [8_000, 11_025, 15_999] {
        let lower = f64::from(rate);
        for fraction in [0.05, 0.2, 0.33, 0.4] {
            let hz = fraction * lower;
            let out = resample(rate, &sine(rate, hz, rate as usize / 2));
            let steady = &out[MARGIN..out.len() - MARGIN];
            // Everything but the tone itself: its images at rate ± f, and any other error.
            let (_, _, residual) = fit(steady, hz, MARGIN);
            let level = db(residual * std::f64::consts::SQRT_2 / 0.5);
            assert!(level <= -70.0, "rate {rate}, {hz} Hz: {level:.1} dB");
        }
    }
}

#[test]
fn rule_6_every_rate_from_8_to_384_khz_is_accepted_and_no_other() {
    assert_eq!((MIN_RATE, MAX_RATE), (8_000, 384_000));
    for rate in COMMON_RATES
        .iter()
        .chain(&ODD_RATES)
        .chain(&[MIN_RATE, MAX_RATE, 176_400])
    {
        assert!(Resampler::new(*rate).is_ok(), "{rate}");
    }
    for rate in [0, 1, 7_999, 384_001, u32::MAX] {
        assert!(Resampler::new(rate).is_err(), "{rate}");
    }
}

#[test]
fn input_before_the_first_sample_counts_as_zero() {
    // A step at the first sample. Were the input extended with its first value, the output would start at 1.
    // Read as zeros before it, the first output sits on the band-limited step: 0.5 plus half the centre tap,
    // 0.5 + 0.45 · 16 000 / 48 000 = 0.65.
    let out = resample(48_000, &vec![1.0; 4_800]);
    assert!(
        (out[0] - 0.65).abs() < 0.01,
        "the first sample sits on the step: {}",
        out[0]
    );
    let middle = out[out.len() / 2];
    assert!((middle - 1.0).abs() < 1e-4, "{middle}");
}
