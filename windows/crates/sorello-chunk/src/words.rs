use std::fmt;

use unicode_segmentation::UnicodeSegmentation;

use crate::SAMPLES_PER_ENCODER_FRAME;

/// A non-blank token the decoder emitted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Token {
    /// Its index in the model's vocabulary.
    pub id: usize,
    /// The chunk's encoder frame it was emitted at.
    pub frame: usize,
}

/// A word of a chunk's transcript.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HeardWord {
    /// The word as the model wrote it, casing and punctuation included.
    pub text: String,
    /// The position in the model input where the word's first token was emitted.
    pub start: usize,
}

/// Why a chunk's tokens could not become words.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WordsError {
    /// A token's id is not an index of the vocabulary.
    TokenOutsideVocabulary,
    /// A token's position does not fit in a `usize`.
    PositionOverflow,
}

impl fmt::Display for WordsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            WordsError::TokenOutsideVocabulary => {
                "the decoder emitted a token outside the vocabulary"
            }
            WordsError::PositionOverflow => "a token's position is past the largest position",
        })
    }
}

impl std::error::Error for WordsError {}

/// The words a chunk's tokens spell, each placed where its first token was emitted. `offset` is the chunk's first
/// position.
///
/// In each token's piece, every `▁` (U+2581) becomes a space unless the scalar after it extends it (Unicode's
/// Grapheme_Cluster_Break=Extend, as a combining accent does); then the piece's grapheme clusters are read in
/// order. A cluster whose first scalar is white space ends the word being built, and any other cluster joins it. A word starts at `offset + frame * SAMPLES_PER_ENCODER_FRAME` of the token that
/// brought its first cluster. If any token is outside the vocabulary, or a position overflows, there are no words.
pub fn words(
    tokens: &[Token],
    vocabulary: &[String],
    offset: usize,
) -> Result<Vec<HeardWord>, WordsError> {
    if tokens.iter().any(|token| token.id >= vocabulary.len()) {
        return Err(WordsError::TokenOutsideVocabulary);
    }
    let mut words = Vec::new();
    let mut text = String::new();
    let mut start = 0;
    for token in tokens {
        for cluster in spaced(&vocabulary[token.id]).graphemes(true) {
            if cluster.chars().next().is_some_and(char::is_whitespace) {
                if !text.is_empty() {
                    words.push(HeardWord {
                        text: std::mem::take(&mut text),
                        start,
                    });
                }
            } else {
                if text.is_empty() {
                    start = token
                        .frame
                        .checked_mul(SAMPLES_PER_ENCODER_FRAME)
                        .and_then(|samples| samples.checked_add(offset))
                        .ok_or(WordsError::PositionOverflow)?;
                }
                text.push_str(cluster);
            }
        }
    }
    if !text.is_empty() {
        words.push(HeardWord { text, start });
    }
    Ok(words)
}

/// The piece with each word-boundary mark `▁` replaced by a space, except where the next scalar extends the mark.
/// This is what the Mac's `replacingOccurrences(of: "▁", with: " ")` does: it keeps `▁` before a combining accent
/// or a variation selector, but replaces it before a joiner or a spacing mark and after a prepended mark, though
/// each of those makes one grapheme cluster with it.
fn spaced(piece: &str) -> String {
    let mut chars = piece.chars().peekable();
    let mut spaced = String::with_capacity(piece.len());
    while let Some(c) = chars.next() {
        let boundary = c == '▁' && !chars.peek().is_some_and(|&next| extends(next));
        spaced.push(if boundary { ' ' } else { c });
    }
    spaced
}

/// Whether `c` has Grapheme_Cluster_Break=Extend. The segmenter does not expose the property, so it is read from
/// rule GB11: an emoji, `c`, a joiner and an emoji are one cluster only when `c` is Extend. A spacing mark or a
/// joiner in its place also joins the first emoji, but then the second emoji starts a new cluster.
fn extends(c: char) -> bool {
    let mut probe = String::with_capacity(16);
    probe.push('\u{1F44D}');
    probe.push(c);
    probe.push('\u{200D}');
    probe.push('\u{1F44D}');
    probe.graphemes(true).nth(1).is_none()
}
