//! SentencePiece BPE encoding over Unicode scalars (DESIGN §1.3, pins P4, P7): how a dictionary word is spelled in
//! the model's tokens, and whether the model can spell it at all.

use std::collections::HashMap;
use std::fmt;
use std::ops::Range;

/// The most pieces a vocabulary has: the model's non-blank rows, which the bias graph covers.
pub const VOCABULARY_SIZE: usize = 1024;

/// The id of `<unk>`, which stands for a run of scalars no piece spells.
pub const UNKNOWN_TOKEN: u32 = 0;

/// Replaces U+0020 and prefixes every text, as SentencePiece does.
const WORD_BOUNDARY: char = '\u{2581}';

/// A vocabulary had more pieces than the model has rows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TooManyPieces {
    /// How many pieces it had.
    pub count: usize,
}

impl fmt::Display for TooManyPieces {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "a vocabulary of {} pieces is larger than the model's {VOCABULARY_SIZE}",
            self.count
        )
    }
}

impl std::error::Error for TooManyPieces {}

/// The model's vocabulary as a BPE encoder. Pieces are matched by exact scalars, never by canonical equivalence.
/// Immutable, so one tokenizer serves every thread.
#[derive(Clone, Debug)]
pub struct Tokenizer {
    /// Each piece that text can produce, with its id. A piece's id is its merge rank: lower merges first.
    ids: HashMap<Box<str>, u32>,
}

impl Tokenizer {
    /// The tokenizer for `pieces` in id order, as the model's vocabulary lists them. Id 0 is `<unk>` whatever it
    /// holds; an empty piece or the text `<unk>` is never produced; a repeated piece keeps its lowest id. Fails when
    /// there are more than [`VOCABULARY_SIZE`] pieces, so every id it produces is a row the bias graph covers.
    pub fn from_pieces<S: AsRef<str>>(pieces: &[S]) -> Result<Tokenizer, TooManyPieces> {
        if pieces.len() > VOCABULARY_SIZE {
            return Err(TooManyPieces {
                count: pieces.len(),
            });
        }
        let mut ids = HashMap::with_capacity(pieces.len());
        for (id, piece) in pieces.iter().enumerate().skip(1) {
            let piece = piece.as_ref();
            if piece.is_empty() || piece == "<unk>" {
                continue;
            }
            // `id` is below VOCABULARY_SIZE, so it fits.
            ids.entry(Box::from(piece)).or_insert(id as u32);
        }
        Ok(Tokenizer { ids })
    }

    /// The token ids of `text`: prefix U+2581, turn each U+0020 into U+2581, start from one symbol per scalar,
    /// repeatedly merge the adjacent pair that makes the piece with the lowest id (the leftmost on ties), then map
    /// each symbol to its id, a maximal run of symbols that are not pieces becoming one [`UNKNOWN_TOKEN`]. Never
    /// empty: empty text encodes as U+2581 alone.
    pub fn encode(&self, text: &str) -> Vec<u32> {
        let mut spelled = String::with_capacity(text.len() + WORD_BOUNDARY.len_utf8());
        spelled.push(WORD_BOUNDARY);
        spelled.extend(
            text.chars()
                .map(|c| if c == ' ' { WORD_BOUNDARY } else { c }),
        );

        let mut symbols: Vec<Range<usize>> = spelled
            .char_indices()
            .map(|(i, c)| i..i + c.len_utf8())
            .collect();
        let merge =
            |left: &Range<usize>, right: &Range<usize>| self.id(&spelled[left.start..right.end]);
        // `ranks[i]` is the id of the piece symbols `i` and `i + 1` would make together.
        let mut ranks: Vec<Option<u32>> = symbols
            .windows(2)
            .map(|pair| merge(&pair[0], &pair[1]))
            .collect();
        while let Some((_, i)) = ranks
            .iter()
            .enumerate()
            .filter_map(|(i, rank)| rank.map(|id| (id, i)))
            .min()
        {
            symbols[i].end = symbols[i + 1].end;
            symbols.remove(i + 1);
            ranks.remove(i);
            if i > 0 {
                ranks[i - 1] = merge(&symbols[i - 1], &symbols[i]);
            }
            if i < ranks.len() {
                ranks[i] = merge(&symbols[i], &symbols[i + 1]);
            }
        }

        let mut tokens = Vec::with_capacity(symbols.len());
        for symbol in &symbols {
            match self.id(&spelled[symbol.clone()]) {
                Some(id) => tokens.push(id),
                None if tokens.last() == Some(&UNKNOWN_TOKEN) => {}
                None => tokens.push(UNKNOWN_TOKEN),
            }
        }
        tokens
    }

    /// Whether the model can spell `text`: it encodes to at least one token and none is `<unk>`.
    pub(crate) fn spells(&self, text: &str) -> bool {
        let tokens = self.encode(text);
        !tokens.is_empty() && !tokens.contains(&UNKNOWN_TOKEN)
    }

    fn id(&self, piece: &str) -> Option<u32> {
        self.ids.get(piece).copied()
    }
}
