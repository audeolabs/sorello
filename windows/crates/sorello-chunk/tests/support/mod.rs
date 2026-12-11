//! Helpers shared by the contract tests: invented signals, splitting audio into appends, and the vectors' fake
//! recognizer. Each test file uses a different subset.
#![allow(dead_code)]

pub mod stepwise;

use std::convert::Infallible;

use sorello_chunk::{Chunk, HeardWord, Transcription};

/// A deterministic xorshift64 generator, the one the shared vectors describe.
pub struct XorShift(pub u64);

impl XorShift {
    pub fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    /// A number in `0..bound`; `bound` is at least 1.
    pub fn below(&mut self, bound: usize) -> usize {
        (self.next() % bound as u64) as usize
    }
}

/// `count` samples of the vectors' noise: xorshift64 from `seed`, the high 32 bits as a signed fraction of `amplitude`.
pub fn noise(count: usize, amplitude: f32, seed: u64) -> Vec<f32> {
    let mut random = XorShift(seed);
    (0..count)
        .map(|_| ((random.next() >> 32) as u32 as i32) as f32 / 2_147_483_648.0 * amplitude)
        .collect()
}

/// `count` samples of a square wave: `amplitude` for the first half of each `period`, `-amplitude` for the second.
pub fn square(count: usize, amplitude: f32, period: usize) -> Vec<f32> {
    let half = period / 2;
    (0..count)
        .map(|i| {
            if (i / half).is_multiple_of(2) {
                amplitude
            } else {
                -amplitude
            }
        })
        .collect()
}

/// `samples` in appends of the pattern's sizes, repeated until the input is used up; an empty pattern is one append.
pub fn split<'a>(samples: &'a [f32], pattern: &[usize]) -> Vec<&'a [f32]> {
    if pattern.is_empty() {
        return if samples.is_empty() {
            vec![]
        } else {
            vec![samples]
        };
    }
    let mut parts = Vec::new();
    let (mut start, mut index) = (0, 0);
    while start < samples.len() {
        let end = (start + pattern[index % pattern.len()]).min(samples.len());
        parts.push(&samples[start..end]);
        start = end;
        index += 1;
    }
    parts
}

/// Whether two signals are the same, bit for bit (so NaN equals the same NaN).
pub fn same(a: &[f32], b: &[f32]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(x, y)| x.to_bits() == y.to_bits())
}

/// The vectors' fake recognizer: a word `w<k>` at every position `p` of the chunk with `p % every == 0`
/// (`k = p / every`), the first capitalised and the last ending in "."; none for an all-zero chunk.
pub fn fake_words(chunk: &Chunk, every: usize) -> Vec<HeardWord> {
    if chunk.samples().iter().all(|&s| s == 0.0) {
        return vec![];
    }
    let mut words: Vec<HeardWord> = chunk
        .range()
        .filter(|p| p.is_multiple_of(every))
        .map(|p| HeardWord {
            text: format!("w{}", p / every),
            start: p,
        })
        .collect();
    if let Some(first) = words.first_mut() {
        first.text.replace_range(..1, "W");
    }
    if let Some(last) = words.last_mut() {
        last.text.push('.');
    }
    words
}

/// Runs a whole transcription the way the engine does, appending `input` in the pattern's pieces with a recogniser
/// that cannot fail. Returns every chunk's `[start, length]` in the order recognised, and the text.
pub fn transcribe(
    mut transcription: Transcription,
    input: &[f32],
    pattern: &[usize],
    recognise: impl Fn(&Chunk) -> Vec<HeardWord>,
) -> (Vec<[usize; 2]>, String) {
    let mut chunks = Vec::new();
    let mut call = |chunk: &Chunk| -> Result<Vec<HeardWord>, Infallible> {
        chunks.push([chunk.start(), chunk.samples().len()]);
        Ok(recognise(chunk))
    };
    for part in split(input, pattern) {
        let Ok(next) = transcription.append(part, &mut call);
        transcription = next;
    }
    let Ok(text) = transcription.finish(&mut call);
    (chunks, text)
}
