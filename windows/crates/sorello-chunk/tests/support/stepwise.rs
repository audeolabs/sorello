//! Ending a transcription a chunk at a time, as the engine does: `end`, then `step` until done.

use std::convert::Infallible;

use sorello_chunk::{Chunk, HeardWord, Step, Transcription};

use super::split;

/// What a stepwise transcription recognised, and when.
#[derive(Debug, PartialEq)]
pub struct Stepped {
    /// Every chunk's `[start, length]`, in the order recognised.
    pub chunks: Vec<[usize; 2]>,
    /// How many of them were recognised while appending; the rest were one per step.
    pub appended: usize,
    /// The text.
    pub text: String,
}

/// Runs a whole transcription as [`super::transcribe`] does, but ends it with `end` and `step`, checking that each
/// step calls the recogniser exactly once.
pub fn transcribe_stepwise(
    mut transcription: Transcription,
    input: &[f32],
    pattern: &[usize],
    recognise: impl Fn(&Chunk) -> Vec<HeardWord>,
) -> Stepped {
    let mut chunks = Vec::new();
    for part in split(input, pattern) {
        let Ok(next) = transcription.append(part, |chunk: &Chunk| -> Result<_, Infallible> {
            chunks.push([chunk.start(), chunk.samples().len()]);
            Ok(recognise(chunk))
        });
        transcription = next;
    }
    let appended = chunks.len();
    let mut step = transcription.end();
    loop {
        match step {
            Step::Done(text) => {
                return Stepped {
                    chunks,
                    appended,
                    text,
                };
            }
            Step::More(finishing) => {
                let before = chunks.len();
                let Ok(next) = finishing.step(|chunk: &Chunk| -> Result<_, Infallible> {
                    chunks.push([chunk.start(), chunk.samples().len()]);
                    Ok(recognise(chunk))
                });
                assert_eq!(
                    chunks.len(),
                    before + 1,
                    "a step recognises exactly one chunk"
                );
                step = next;
            }
        }
    }
}
