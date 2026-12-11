//! How loud the voice is, 0 to 1, for the wave (the Mac's ARCHITECTURE.md, section 8, "Listening").
//!
//! A real voice at arm's length often sits at -35 to -25 dBFS, where a fixed window topping out at -12 dBFS would
//! leave a quiet phrase flat. So the window follows the speaker: its top is the recording's recent loudest moment,
//! a peak that holds a moment and then sinks slowly, never below a floor; its bottom is a fixed depth under that,
//! never below a noise gate. Soft, normal and loud speakers alike reach the top on their syllables, and a quiet room
//! stays at 0.

/// The rate of the audio the meter is fed, in samples a second.
pub const SAMPLE_RATE: f32 = 16_000.0;
/// The block the meter's blends are tuned for: 100 ms at 16 kHz.
pub const BLOCK_SIZE: usize = 1_600;
/// Below this the input is the room, not a voice: 0.
pub const GATE_DB: f32 = -45.0;
/// The peak never sinks below this, so a murmur just above the gate is never stretched to the top.
pub const PEAK_FLOOR_DB: f32 = -30.0;
/// How long, in seconds, the peak holds after the loudest moment.
pub const PEAK_HOLD: f32 = 1.2;
/// How fast the peak sinks once it has held.
pub const PEAK_DECAY_DB_PER_SECOND: f32 = 6.0;
/// The window's depth under the peak at most, so a loud speaker's gaps between syllables still read as gaps.
pub const RANGE_DB: f32 = 27.0;

/// How far towards a louder place the level moves per block, and towards a quieter one: a fast attack, and a
/// release that still falls between syllables (in about 0.2 s).
const ATTACK: f32 = 0.8;
const RELEASE: f32 = 0.55;
/// The quietest RMS heard, so silence has a level in dB.
const QUIETEST_RMS: f32 = 0.000_01;

/// Follows 16 kHz mono audio, a block at a time, and says how loud the voice is now.
#[derive(Clone, Debug, PartialEq)]
pub struct LevelMeter {
    level: f32,
    peak_db: f32,
    since_peak: f32,
}

impl Default for LevelMeter {
    fn default() -> Self {
        Self::new()
    }
}

impl LevelMeter {
    /// A meter that has heard nothing: level 0, its peak at the floor.
    pub fn new() -> Self {
        Self {
            level: 0.0,
            peak_db: PEAK_FLOOR_DB,
            since_peak: 0.0,
        }
    }

    /// The level now, 0 to 1.
    pub fn level(&self) -> f32 {
        self.level
    }

    /// Hears one block of samples (`BLOCK_SIZE` is what the blends are tuned for). An empty block, or one whose RMS
    /// is not finite, changes nothing.
    pub fn update(&mut self, samples: &[f32]) {
        let sum: f32 = samples.iter().map(|s| s * s).sum();
        self.update_mean_square(sum / samples.len() as f32, samples.len());
    }

    /// Hears one block given as the mean of its squared samples and its length, so a caller that sums as audio
    /// arrives need not keep the samples. It reads exactly as the samples would. A length of 0, or a mean square
    /// whose root is not finite (negative, or not a number), changes nothing.
    pub fn update_mean_square(&mut self, mean_square: f32, count: usize) {
        let rms = mean_square.sqrt();
        if count == 0 || !rms.is_finite() {
            return;
        }
        let level_db = 20.0 * rms.max(QUIETEST_RMS).log10();
        let duration = count as f32 / SAMPLE_RATE;
        self.since_peak += duration;
        if self.since_peak > PEAK_HOLD {
            self.peak_db -= PEAK_DECAY_DB_PER_SECOND * (self.since_peak - PEAK_HOLD).min(duration);
        }
        if level_db >= self.peak_db {
            self.peak_db = level_db;
            self.since_peak = 0.0;
        }
        self.peak_db = self.peak_db.max(PEAK_FLOOR_DB);
        let low = GATE_DB.max(self.peak_db - RANGE_DB);
        let target = ((level_db - low) / (self.peak_db - low)).clamp(0.0, 1.0);
        let blend = if target > self.level { ATTACK } else { RELEASE };
        self.level += (target - self.level) * blend;
    }
}
