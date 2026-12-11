//! The pure rules that turn a growing recording into text, before and after the model hears it.
//!
//! Audio is 16 kHz mono `f32`. [`SilenceCompactor`] shortens long silences, [`Chunker`] cuts the result into
//! 15 s chunks that overlap by 2 s, [`words`] turns a chunk's decoded tokens into words with their positions, and
//! [`TranscriptAssembler`] joins consecutive chunks on a word both heard. [`Transcription`] composes the four for
//! one recording; it is what the speech engine drives, ending it a chunk at a time through [`Step`] and
//! [`Finishing`]. Every position is a sample index into the model input: the
//! recording with its silences compacted, counted from the first sample appended.
//!
//! The crate runs no model, starts no thread and does no I/O. The shared vectors in
//! `Tests/Vectors/chunking-vectors.json` hold it to the Mac's behaviour.
#![forbid(unsafe_code)]

mod assembler;
mod chunker;
mod compactor;
mod transcription;
mod words;

pub use assembler::TranscriptAssembler;
pub use chunker::{Chunk, ChunkLayout, Chunker, LayoutError};
pub use compactor::{Compaction, CompactionError, SilenceCompactor};
pub use transcription::{Finishing, Step, Transcription};
pub use words::{HeardWord, Token, WordsError, words};

/// Samples per second of every recording.
pub const SAMPLE_RATE: usize = 16_000;

/// The length of every chunk but the last: 15 s, one pass of the encoder.
pub const CHUNK_SAMPLES: usize = 15 * SAMPLE_RATE;

/// The audio consecutive chunks share, 2 s, so a seam can sit where both chunks heard the speech with context on
/// each side.
pub const CHUNK_OVERLAP_SAMPLES: usize = 2 * SAMPLE_RATE;

/// Samples per encoder frame: 10 ms features subsampled 8x. A token emitted at frame `f` of a chunk starting at
/// `s` is placed at `s + f * SAMPLES_PER_ENCODER_FRAME`.
pub const SAMPLES_PER_ENCODER_FRAME: usize = 1280;

/// How far apart the starts of one word heard by two chunks may be: five encoder frames.
pub const ALIGNMENT_TOLERANCE: usize = 6400;

/// The compactor decides speech per frame of this many samples (10 ms, the front end's hop).
pub const COMPACTOR_FRAME_SAMPLES: usize = 160;

/// The largest piece the compactor hands on at once (1 s), so appending a whole recording never builds a second
/// full-size copy.
pub const MAX_PIECE_SAMPLES: usize = SAMPLE_RATE;
