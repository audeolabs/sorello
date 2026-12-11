//! The level meter (contract: "The level meter"): it follows the speaker's own range. Every buffer is 100 ms of
//! invented tone or hiss.

use sorello_design::Rect;
use sorello_design::choreography::{Dots, PillMotion, Showing};
use sorello_design::meter::{BLOCK_SIZE, LevelMeter};
use sorello_design::pill::{Display, PillForm};
use sorello_design::wave;

fn tone(count: usize, amplitude: f32) -> Vec<f32> {
    (0..count)
        .map(|i| amplitude * (i as f32 * 0.2).sin())
        .collect()
}

/// 100 ms of a tone whose RMS is `dbfs`.
fn buffer(dbfs: f64) -> Vec<f32> {
    tone(BLOCK_SIZE, (2f64.sqrt() * 10f64.powf(dbfs / 20.0)) as f32)
}

/// 100 ms of invented room noise (a fixed pseudo-random hiss) whose RMS is `dbfs`.
fn noise(dbfs: f64, seed: &mut u64) -> Vec<f32> {
    let amplitude = (3f64.sqrt() * 10f64.powf(dbfs / 20.0)) as f32;
    (0..BLOCK_SIZE)
        .map(|_| {
            *seed = seed
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            amplitude * (((*seed >> 40) as f32) / ((1u32 << 24) as f32) * 2.0 - 1.0)
        })
        .collect()
}

/// Invented speech at `dbfs`: syllables a little above it with 100 ms gaps 18 dB down between them, for `seconds`.
/// The level after each buffer.
fn speak(meter: &mut LevelMeter, dbfs: f64, seconds: f64) -> Vec<f32> {
    let pattern = [dbfs + 3.0, dbfs + 1.0, dbfs - 18.0];
    (0..(seconds * 10.0) as usize)
        .map(|i| {
            meter.update(&buffer(pattern[i % 3]));
            meter.level()
        })
        .collect()
}

fn max(levels: &[f32]) -> f32 {
    levels.iter().copied().fold(f32::MIN, f32::max)
}

fn min(levels: &[f32]) -> f32 {
    levels.iter().copied().fold(f32::MAX, f32::min)
}

/// How far a level swells the wave, 0 to 1, read from the dots the pill draws for a voice held at it (with Reduce
/// Motion the wave stands still at the level heard).
fn swell(level: f32) -> f64 {
    let display = Display {
        work_area: Rect::new(0.0, 0.0, 1000.0, 600.0),
        scale: 2.0,
    };
    let mut motion = PillMotion::new();
    let form = PillForm::Listening {
        trailing: 30.0,
        cancel: false,
    };
    motion.place(Showing::Shown { key: 0, form }, display, true, 0.0);
    motion.hear(f64::from(level), Some(1), 0.0);
    let frame = motion.frame(0.0);
    let Dots::Wave(wave) = &frame.contents[0].dots else {
        panic!("no wave")
    };
    let largest = wave.dots.iter().map(|d| d.radius).fold(0.0, f64::max);
    (largest - wave::REST_RADIUS) / (wave::FULL_RADIUS - wave::REST_RADIUS)
}

#[test]
fn the_constants_are_the_contracts() {
    assert_eq!(BLOCK_SIZE, 1_600);
    assert_eq!(sorello_design::meter::SAMPLE_RATE, 16_000.0);
    assert_eq!(sorello_design::meter::GATE_DB, -45.0);
    assert_eq!(sorello_design::meter::PEAK_FLOOR_DB, -30.0);
    assert_eq!(sorello_design::meter::PEAK_HOLD, 1.2);
    assert_eq!(sorello_design::meter::PEAK_DECAY_DB_PER_SECOND, 6.0);
    assert_eq!(sorello_design::meter::RANGE_DB, 27.0);
    assert_eq!(LevelMeter::default(), LevelMeter::new());
}

#[test]
fn level_tracks_speech_and_stays_in_range() {
    let mut meter = LevelMeter::new();
    meter.update(&vec![0.0; BLOCK_SIZE]);
    assert_eq!(meter.level(), 0.0);
    let mut previous = 0.0;
    for _ in 0..6 {
        meter.update(&tone(BLOCK_SIZE, 0.3));
        assert!(meter.level() > previous && meter.level() <= 1.0);
        previous = meter.level();
    }
    assert!(previous > 0.8);
    meter.update(&tone(BLOCK_SIZE, 0.001));
    assert!(meter.level() < previous && meter.level() > 0.0);
    let before = meter.clone();
    meter.update(&[f32::NAN; 160]);
    meter.update(&[f32::INFINITY; 160]);
    meter.update(&[]);
    meter.update_mean_square(0.1, 0);
    meter.update_mean_square(-1.0, 1_600);
    meter.update_mean_square(f32::NAN, 1_600);
    assert_eq!(
        meter, before,
        "a block that is not a number, or empty, changed the meter"
    );
    meter.update(&[10.0; 160]);
    assert!(meter.level() <= 1.0);
}

/// The level falls with a syllable's end, within two buffers; ordinary speech sits clearly below the top, so a
/// louder word still shows louder.
#[test]
fn level_follows_syllables() {
    let mut meter = LevelMeter::new();
    for _ in 0..8 {
        meter.update(&tone(BLOCK_SIZE, 0.3));
    }
    let speaking = meter.level();
    meter.update(&tone(BLOCK_SIZE, 0.001));
    meter.update(&tone(BLOCK_SIZE, 0.001));
    assert!(meter.level() <= 0.25 * speaking);
    for _ in 0..8 {
        meter.update(&tone(BLOCK_SIZE, 0.2));
    }
    let ordinary = meter.level();
    assert!(ordinary < 0.92);
    for _ in 0..8 {
        meter.update(&tone(BLOCK_SIZE, 0.5));
    }
    assert!(meter.level() > ordinary + 0.05);
}

/// A soft, a normal and a loud speaker (-32, -22 and -12 dBFS) all look clearly active from the first second.
#[test]
fn soft_normal_and_loud_voices_all_look_active() {
    let mut peaks = vec![];
    for dbfs in [-32.0, -22.0, -12.0] {
        let mut meter = LevelMeter::new();
        let levels = speak(&mut meter, dbfs, 3.0);
        let first = &levels[..10];
        let all = &levels[3..];
        assert!(max(first) >= 0.85, "a voice at {dbfs} dBFS starts flat");
        assert!(max(all) >= 0.85, "a voice at {dbfs} dBFS reads quiet");
        assert!(
            max(all) - min(all) >= 0.35,
            "syllables at {dbfs} dBFS blur together"
        );
        assert!(swell(max(all)) >= 0.75);
        peaks.push(max(all));
    }
    assert!(min(&peaks) >= 0.85 * max(&peaks));
}

/// Silence and a quiet room (hiss at -55 and -50 dBFS) rest flat: before anyone speaks, in a pause after a soft
/// speaker, and long after a loud one. The wave draws nothing for them.
#[test]
fn room_noise_and_pauses_rest_flat() {
    let mut seed = 7u64;
    for room in [-55.0, -50.0] {
        for speaker in [None, Some(-32.0), Some(-12.0)] {
            let mut meter = LevelMeter::new();
            for _ in 0..20 {
                meter.update(&noise(room, &mut seed));
                if speaker.is_none() {
                    assert!(meter.level() <= 0.03);
                }
            }
            let Some(speaker) = speaker else { continue };
            speak(&mut meter, speaker, 2.0);
            let mut pause = vec![];
            for _ in 0..60 {
                meter.update(&noise(room, &mut seed));
                pause.push(meter.level());
            }
            assert!(pause[3..].iter().all(|&l| swell(l) == 0.0));
            assert!(pause[3..].iter().all(|&l| l <= 0.08));
            assert!(pause[40..].iter().all(|&l| l <= 0.03));
        }
    }
}

/// One loud moment shrinks what follows for a moment, but ordinary words look active again within 3 s.
#[test]
fn a_loud_moment_does_not_silence_the_next_words() {
    let mut meter = LevelMeter::new();
    speak(&mut meter, -22.0, 1.0);
    meter.update(&buffer(-6.0));
    meter.update(&buffer(-6.0));
    let next = speak(&mut meter, -22.0, 3.6);
    assert!(max(&next[..4]) < 0.95);
    assert!(max(&next[next.len() - 6..]) >= 0.85);
}

/// Fed as a mean square and a length, a block reads exactly as the same samples do.
#[test]
fn a_mean_square_is_the_same_block() {
    let mut by_samples = LevelMeter::new();
    let mut by_sums = LevelMeter::new();
    for amplitude in [0.3, 0.01, 0.2, 0.5, 0.001] {
        let block = tone(BLOCK_SIZE, amplitude);
        by_samples.update(&block);
        by_sums.update_mean_square(
            block.iter().map(|s| s * s).sum::<f32>() / BLOCK_SIZE as f32,
            BLOCK_SIZE,
        );
        assert!((by_samples.level() - by_sums.level()).abs() < 1e-6);
    }
}
