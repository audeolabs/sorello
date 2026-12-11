//! The voice level, from the audio thread to the pill, never through the session or the app's state.

use std::sync::{Arc, Mutex, PoisonError};

use sorello_design::meter::{BLOCK_SIZE, LevelMeter};

/// How loud the voice is now. `sorello-app`'s `LevelSink` writes it from the audio path (`heard`, `rest`); the
/// pill reads it once a frame. Clones share one feed.
///
/// A `heard` after a `rest` (or the first ever) is a new capture: the meter starts from silence and the pill's
/// wave from rest, so one dictation's voice never runs into the next's. `heard` sums squares into a fixed block
/// and allocates nothing.
#[derive(Clone, Debug, Default)]
pub struct LevelFeed {
    state: Arc<Mutex<FeedState>>,
}

#[derive(Debug, Default)]
struct FeedState {
    meter: LevelMeter,
    capture: u64,
    resting: bool,
    started: bool,
    sum: f32,
    count: usize,
    level: f32,
    /// Counts the blocks measured, so the reader can tell a feed that has gone quiet from one that is steady.
    blocks: u64,
}

/// One reading of the feed.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct Reading {
    pub level: f32,
    pub capture: Option<u64>,
    pub blocks: u64,
}

impl LevelFeed {
    /// A feed that has heard nothing.
    pub fn new() -> Self {
        Self::default()
    }

    /// Hears samples of the newest dictation's capture, 16 kHz mono.
    pub fn heard(&self, samples: &[f32]) {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        if !state.started || state.resting {
            let capture = if state.started { state.capture + 1 } else { 1 };
            *state = FeedState {
                capture,
                started: true,
                blocks: state.blocks,
                ..FeedState::default()
            };
        }
        for &sample in samples {
            state.sum += sample * sample;
            state.count += 1;
            if state.count == BLOCK_SIZE {
                let mean_square = state.sum / BLOCK_SIZE as f32;
                state.meter.update_mean_square(mean_square, BLOCK_SIZE);
                state.sum = 0.0;
                state.count = 0;
                state.level = state.meter.level();
                state.blocks = state.blocks.wrapping_add(1);
            }
        }
    }

    /// The capture ended or was discarded: the level falls to rest.
    pub fn rest(&self) {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        state.resting = true;
        state.level = 0.0;
    }

    pub(crate) fn read(&self) -> Reading {
        let state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        Reading {
            level: if state.resting { 0.0 } else { state.level },
            capture: state.started.then_some(state.capture),
            blocks: state.blocks,
        }
    }
}
