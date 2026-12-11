//! Measures the resampler's response at the common rates and a few odd ones, and prints one line per rate:
//! the worst pass-band gain (sines up to 0.4 of the lower rate), the worst stop-band level (sines from 8 kHz to
//! the input's Nyquist frequency when downsampling; everything but the tone, so the images, when upsampling), the
//! worst pass-band residual after removing the fitted tone, the worst delay, and the time to resample one second.
//! The contract tests assert the limits; this shows the margins.
//!
//! `cargo run --release -p sorello-win-capture --example measure_resampler`

use sorello_win_capture::Resampler;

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

/// The least-squares fit of `a·sin + b·cos` at `hz` to `samples` (16 kHz): its amplitude and the residual's RMS.
fn fit(samples: &[f32], hz: f64) -> (f64, f64) {
    let (mut ss, mut sc, mut cc, mut ys, mut yc) = (0.0, 0.0, 0.0, 0.0, 0.0);
    for (k, &y) in samples.iter().enumerate() {
        let phase = 2.0 * std::f64::consts::PI * hz * k as f64 / 16_000.0;
        let (s, c) = phase.sin_cos();
        ss += s * s;
        sc += s * c;
        cc += c * c;
        ys += f64::from(y) * s;
        yc += f64::from(y) * c;
    }
    let det = ss * cc - sc * sc;
    let a = (ys * cc - yc * sc) / det;
    let b = (yc * ss - ys * sc) / det;
    let mut residual = 0.0;
    for (k, &y) in samples.iter().enumerate() {
        let phase = 2.0 * std::f64::consts::PI * hz * k as f64 / 16_000.0;
        let e = f64::from(y) - a * phase.sin() - b * phase.cos();
        residual += e * e;
    }
    (
        (a * a + b * b).sqrt(),
        (residual / samples.len() as f64).sqrt(),
    )
}

/// The fitted tone's phase relative to `sin`, as a delay in microseconds; `offset` is the first sample's index.
fn delay_us(samples: &[f32], hz: f64, offset: usize) -> f64 {
    let (mut ys, mut yc, mut ss, mut sc, mut cc) = (0.0, 0.0, 0.0, 0.0, 0.0);
    for (k, &y) in samples.iter().enumerate() {
        let phase = 2.0 * std::f64::consts::PI * hz * (k + offset) as f64 / 16_000.0;
        let (s, c) = phase.sin_cos();
        ss += s * s;
        sc += s * c;
        cc += c * c;
        ys += f64::from(y) * s;
        yc += f64::from(y) * c;
    }
    let det = ss * cc - sc * sc;
    let a = (ys * cc - yc * sc) / det;
    let b = (yc * ss - ys * sc) / det;
    // y = A sin(phase - delay·2πf): a = A cos, b = -A sin.
    (-b).atan2(a) / (2.0 * std::f64::consts::PI * hz) * 1e6
}

fn rms(samples: &[f32]) -> f64 {
    (samples
        .iter()
        .map(|&y| f64::from(y) * f64::from(y))
        .sum::<f64>()
        / samples.len() as f64)
        .sqrt()
}

fn main() {
    let rates = [
        8_000, 11_025, 22_050, 24_000, 32_000, 44_100, 48_000, 88_200, 96_000, 176_400, 192_000,
        384_000, 44_101, 47_999,
    ];
    println!(
        "rate | worst pass dB (f <= 0.4 min) | worst stop dB | at f | worst pass residual dB | worst delay us | ms per s"
    );
    for rate in rates {
        let lower = f64::from(rate.min(16_000));
        let frames = rate as usize; // 1 s
        let mut worst_pass: f64 = 0.0;
        let mut worst_residual = f64::NEG_INFINITY;
        let mut worst_delay: f64 = 0.0;
        let mut f = 20.0;
        while f <= 0.4 * lower {
            let out = resample(rate, &sine(rate, f, frames));
            let steady = &out[800..out.len() - 800];
            let (amplitude, residual) = fit(steady, f);
            let db = 20.0 * (amplitude / 0.5).log10();
            if db.abs() > worst_pass.abs() {
                worst_pass = db;
            }
            worst_residual =
                worst_residual.max(20.0 * (residual * std::f64::consts::SQRT_2 / 0.5).log10());
            let delay = delay_us(steady, f, 800);
            if delay.abs() > worst_delay.abs() {
                worst_delay = delay;
            }
            f += 0.4 * lower / 97.0;
        }
        let mut worst_stop = f64::NEG_INFINITY;
        let mut worst_f = 0.0;
        if rate > 16_000 {
            let mut f = 8_000.0;
            while f < 0.5 * f64::from(rate) {
                let out = resample(rate, &sine(rate, f, frames));
                let steady = &out[800..out.len() - 800];
                let db = 20.0 * (rms(steady) * std::f64::consts::SQRT_2 / 0.5).log10();
                if db > worst_stop {
                    worst_stop = db;
                    worst_f = f;
                }
                f += (0.5 * f64::from(rate) - 8_000.0) / 211.0;
            }
        } else {
            // Upsampling: the images of passband tones, at rate - f.
            let mut f = 20.0;
            while f <= 0.4 * lower {
                let out = resample(rate, &sine(rate, f, frames));
                let steady = &out[800..out.len() - 800];
                // Everything but the tone itself: the images and any other error.
                let db = 20.0 * (fit(steady, f).1 * std::f64::consts::SQRT_2 / 0.5).log10();
                if db > worst_stop {
                    worst_stop = db;
                    worst_f = f64::from(rate) - f;
                }
                f += 0.4 * lower / 97.0;
            }
        }
        let noise = sine(rate, 1_000.0, 10 * rate as usize);
        let started = std::time::Instant::now();
        let _ = resample(rate, &noise);
        let per_second = started.elapsed().as_secs_f64() * 1e3 / 10.0;
        println!(
            "{rate} | {worst_pass:+.5} | {worst_stop:.1} | {worst_f:.0} | {worst_residual:.1} | {worst_delay:+.4} | {per_second:.2}"
        );
    }
}
