use std::collections::VecDeque;
use std::fmt;

/// How much silence the compactor keeps. Valid by construction: a kept pause always holds both edge margins.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Compaction {
    margin: usize,
    interior_pause: usize,
}

/// Why compaction settings were refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CompactionError {
    /// `interior_pause` is less than twice `margin`, so a kept pause could not hold both edge margins.
    PauseShorterThanMargins,
}

impl Compaction {
    /// Every dictation's settings: a 0.3 s margin and a 0.8 s interior pause, chosen on synthetic hesitations.
    pub const DEFAULT: Compaction = Compaction {
        margin: 4800,
        interior_pause: 12_800,
    };

    /// Keeps `margin` samples of silence at each edge of the recording and cuts every pause between speech to at
    /// most `interior_pause` samples. Refused unless `interior_pause >= 2 * margin`.
    pub fn new(margin: usize, interior_pause: usize) -> Result<Compaction, CompactionError> {
        // Trailing silence keeps its first margin out of a pause's first half.
        match margin.checked_mul(2) {
            Some(both) if both <= interior_pause => Ok(Compaction {
                margin,
                interior_pause,
            }),
            _ => Err(CompactionError::PauseShorterThanMargins),
        }
    }

    /// Samples of silence kept before the first speech and after the last.
    pub fn margin(&self) -> usize {
        self.margin
    }

    /// The longest pause between speech that is kept whole; a longer one is cut to exactly this.
    pub fn interior_pause(&self) -> usize {
        self.interior_pause
    }
}

impl fmt::Display for CompactionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CompactionError::PauseShorterThanMargins => {
                f.write_str("the kept pause is shorter than the two edge margins it must hold")
            }
        }
    }
}

impl std::error::Error for CompactionError {}

/// Shortens silence in 16 kHz mono audio before chunking, so pauses cost no encoder time.
///
/// Leading silence keeps its last `margin`, trailing silence its first. A pause between speech longer than
/// `interior_pause` becomes exactly that: its first half after the speech and its last half before the next.
/// Speech and shorter pauses pass through unchanged; the output is the input's own samples, in order. A recording
/// with no speech is emitted unchanged by [`finish`](Self::finish), so everything is held until speech starts;
/// after that at most `interior_pause` samples and part of a frame are held. The output depends only on the
/// samples, never on how they are split across appends. Pieces handed on hold 1 to
/// [`MAX_PIECE_SAMPLES`](crate::MAX_PIECE_SAMPLES) samples.
pub struct SilenceCompactor {
    compaction: Compaction,
    detector: SpeechDetector,
    /// Samples of a frame not yet complete.
    frame: Vec<f32>,
    held: Held,
    /// Output not yet handed on; it never reaches a full piece between frames.
    output: Vec<f32>,
}

/// The silence held back since the last speech, which is all the compactor may still have to emit.
enum Held {
    /// No speech yet: the whole recording so far.
    Leading(Vec<f32>),
    /// After speech: a pause's first `interior_pause / 2` samples, and of the rest only its newest samples, as many
    /// as speech resuming would keep.
    Pause { head: Vec<f32>, tail: VecDeque<f32> },
}

impl SilenceCompactor {
    /// A compactor that has heard nothing yet.
    pub fn new(compaction: Compaction) -> SilenceCompactor {
        SilenceCompactor {
            compaction,
            detector: SpeechDetector::new(),
            frame: Vec::with_capacity(crate::COMPACTOR_FRAME_SAMPLES),
            held: Held::Leading(Vec::new()),
            output: Vec::new(),
        }
    }

    /// Takes the next samples of the recording and hands `emit` every piece of output they complete, in order.
    pub fn append(&mut self, samples: &[f32], mut emit: impl FnMut(&[f32])) {
        let mut rest = samples;
        if !self.frame.is_empty() {
            let take = (crate::COMPACTOR_FRAME_SAMPLES - self.frame.len()).min(rest.len());
            self.frame.extend_from_slice(&rest[..take]);
            rest = &rest[take..];
            if self.frame.len() == crate::COMPACTOR_FRAME_SAMPLES {
                // Taken out while it is processed, and put back empty so its allocation is reused.
                let frame = std::mem::take(&mut self.frame);
                self.process(&frame);
                self.frame = frame;
                self.frame.clear();
            }
        }
        let (frames, part) = rest.as_chunks::<{ crate::COMPACTOR_FRAME_SAMPLES }>();
        for frame in frames {
            self.process(frame);
            self.flush(false, &mut emit);
        }
        self.frame.extend_from_slice(part);
        self.flush(true, &mut emit);
    }

    /// Ends the recording: hands `emit` everything still held. With no speech heard, that is the whole input.
    pub fn finish(self, mut emit: impl FnMut(&[f32])) {
        for piece in self.end().chunks(crate::MAX_PIECE_SAMPLES) {
            emit(piece);
        }
    }

    /// Ends the recording and gives up everything still held, in one buffer. With no speech heard, that is the
    /// recording itself, moved, not copied; otherwise at most a piece, a part frame and the trailing margin.
    pub(crate) fn end(mut self) -> Vec<f32> {
        if !self.frame.is_empty() {
            let frame = std::mem::take(&mut self.frame);
            self.process(&frame);
        }
        match std::mem::replace(&mut self.held, Held::Leading(Vec::new())) {
            // With no speech at all the model hears the recording unchanged. Nothing else is waiting to be handed
            // on then, so the recording moves rather than copies.
            Held::Leading(all) => self.output = all,
            // Trailing silence keeps its first margin, which the pause's head always holds.
            Held::Pause { head, .. } => self
                .output
                .extend_from_slice(&head[..head.len().min(self.compaction.margin)]),
        }
        self.output
    }

    /// Hands on full pieces of the output, and with `whole` the rest too.
    fn flush(&mut self, whole: bool, emit: &mut impl FnMut(&[f32])) {
        let (pieces, rest) = self.output.as_chunks::<{ crate::MAX_PIECE_SAMPLES }>();
        for piece in pieces {
            emit(piece);
        }
        if whole && !rest.is_empty() {
            emit(rest);
            self.output.clear();
        } else {
            let done = self.output.len() - rest.len();
            self.output.drain(..done);
        }
    }

    fn process(&mut self, frame: &[f32]) {
        let margin = self.compaction.margin;
        let head_capacity = self.compaction.interior_pause / 2;
        let tail_capacity = self.compaction.interior_pause - head_capacity;
        if self.detector.is_speech(frame) {
            match &mut self.held {
                // Leading silence keeps its last margin.
                Held::Leading(all) => {
                    self.output
                        .extend_from_slice(&all[all.len().saturating_sub(margin)..]);
                    self.held = Held::Pause {
                        head: Vec::new(),
                        tail: VecDeque::new(),
                    };
                }
                // The pause, cut to at most the kept pause, is spoken through.
                Held::Pause { head, tail } => {
                    self.output.append(head);
                    self.output.extend(tail.drain(..));
                }
            }
            self.output.extend_from_slice(frame);
            return;
        }
        match &mut self.held {
            Held::Leading(all) => all.extend_from_slice(frame),
            Held::Pause { head, tail } => {
                let take = head_capacity.saturating_sub(head.len()).min(frame.len());
                head.extend_from_slice(&frame[..take]);
                let rest = &frame[take..];
                // Only the newest samples of the pause's second half can still be emitted.
                let keep = rest.len().min(tail_capacity);
                let excess = (tail.len() + keep).saturating_sub(tail_capacity);
                tail.drain(..excess);
                tail.extend(&rest[rest.len() - keep..]);
            }
        }
    }
}

impl fmt::Debug for SilenceCompactor {
    /// The settings and how many samples are held back: never the samples, nor the levels heard.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let held = match &self.held {
            Held::Leading(all) => all.len(),
            Held::Pause { head, tail } => head.len() + tail.len(),
        };
        f.debug_struct("SilenceCompactor")
            .field("compaction", &self.compaction)
            .field("speech_heard", &matches!(self.held, Held::Pause { .. }))
            .field("held", &(held + self.frame.len() + self.output.len()))
            .finish()
    }
}

// Levels are a frame's mean square in dB relative to full scale. The noise floor follows the quietest recent frames:
// it drops at once and, outside speech, rises 3 dB/s, so steady noise is learned within seconds while speech, however
// long, is not. It stays within -70...-40 dB, so speech never starts below -60 dB, and frames above -30 dB are always
// speech.
const FLOOR_LOWEST: f64 = -70.0;
const FLOOR_HIGHEST: f64 = -40.0;
const FLOOR_RISE_PER_FRAME: f64 = 0.03;
// A frame starts speech 10 dB over the floor and continues it 6 dB over.
const ONSET_DB: f64 = 10.0;
const RELEASE_DB: f64 = 6.0;

/// Decides, frame by frame, whether a frame is speech, learning the room's noise floor as it goes.
struct SpeechDetector {
    floor: f64,
    speaking: bool,
}

impl SpeechDetector {
    fn new() -> SpeechDetector {
        SpeechDetector {
            floor: FLOOR_HIGHEST,
            speaking: false,
        }
    }

    fn is_speech(&mut self, frame: &[f32]) -> bool {
        // Summed in order in f64, so every platform reaches the same decisions.
        let energy = frame.iter().fold(0.0_f64, |sum, &sample| {
            sum + f64::from(sample) * f64::from(sample)
        });
        if !energy.is_finite() {
            // Invalid samples are kept, so the model rejects them.
            self.speaking = true;
        } else if energy <= 0.0 {
            // Digital silence is silence and says nothing about the room's noise.
            self.speaking = false;
        } else {
            let level = 10.0 * (energy / frame.len() as f64).log10();
            let threshold = if self.speaking { RELEASE_DB } else { ONSET_DB };
            self.speaking = level > self.floor + threshold;
            let next = if level < self.floor {
                level
            } else if self.speaking {
                self.floor
            } else {
                self.floor + FLOOR_RISE_PER_FRAME
            };
            self.floor = next.clamp(FLOOR_LOWEST, FLOOR_HIGHEST);
        }
        self.speaking
    }
}
