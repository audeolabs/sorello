use std::ops::Range;

use unicode_normalization::UnicodeNormalization;
use unicode_properties::{GeneralCategoryGroup, UnicodeGeneralCategory};

use crate::{ALIGNMENT_TOLERANCE, HeardWord};

/// Joins chunk transcripts in recording order.
///
/// A chunk's model treats the chunk's edges as the start and end of speech, so it may capitalise, punctuate or cut
/// off words there. Where two chunks overlap, the seam is placed on a word both heard, near the middle of the
/// shared audio: earlier words come from the earlier chunk and later words from the later one. The seam word keeps
/// the earlier chunk's casing and takes the later chunk's trailing punctuation. With no word both heard, the
/// earlier chunk gives the words that start before the middle of the overlap and the later one the rest.
#[derive(Debug, Default)]
pub struct TranscriptAssembler {
    words: Vec<HeardWord>,
    /// Where the last chunk appended ends; `None` before the first.
    end: Option<usize>,
}

impl TranscriptAssembler {
    /// An empty transcript.
    pub fn new() -> TranscriptAssembler {
        TranscriptAssembler::default()
    }

    /// Joins the next chunk's words. `covering` is the range of positions the chunk covers; chunks are appended in
    /// recording order.
    pub fn append(&mut self, words: Vec<HeardWord>, covering: Range<usize>) {
        match self.end {
            Some(end) if covering.start < end => {
                let earlier = std::mem::take(&mut self.words);
                self.words = merge(earlier, words, covering.start..end);
            }
            _ => self.words.extend(words),
        }
        self.end = Some(covering.end);
    }

    /// How many words the transcript holds.
    pub(crate) fn len(&self) -> usize {
        self.words.len()
    }

    /// The words so far, joined by single spaces.
    pub fn text(&self) -> String {
        let mut text = String::new();
        for (i, word) in self.words.iter().enumerate() {
            if i > 0 {
                text.push(' ');
            }
            text.push_str(&word.text);
        }
        text
    }
}

/// A pairing of candidate words: how many pairs, and the sum of the distances between their starts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Alignment {
    pairs: usize,
    cost: u128,
}

impl Alignment {
    /// More pairs win; among as many, pairs closer in time.
    fn beats(self, other: Alignment) -> bool {
        if self.pairs != other.pairs {
            self.pairs > other.pairs
        } else {
            self.cost < other.cost
        }
    }
}

/// Joins two chunks' words that share the positions `overlap`, on the word both heard nearest the overlap's middle.
fn merge(left: Vec<HeardWord>, right: Vec<HeardWord>, overlap: Range<usize>) -> Vec<HeardWord> {
    // Candidates: words that start within the tolerance of the overlap, on its side of the seam.
    let from = overlap.start.saturating_sub(ALIGNMENT_TOLERANCE);
    let until = overlap.end as u128 + ALIGNMENT_TOLERANCE as u128;
    let l: Vec<usize> = (0..left.len()).filter(|&i| left[i].start >= from).collect();
    let r: Vec<usize> = (0..right.len())
        .filter(|&j| (right[j].start as u128) < until)
        .collect();
    let left_keys: Vec<String> = l.iter().map(|&i| key(&left[i].text)).collect();
    let right_keys: Vec<String> = r.iter().map(|&j| key(&right[j].text)).collect();
    let distance = |x: usize, y: usize| left[l[x]].start.abs_diff(right[r[y]].start);
    let matches = |x: usize, y: usize| {
        !left_keys[x].is_empty()
            && left_keys[x] == right_keys[y]
            && distance(x, y) <= ALIGNMENT_TOLERANCE
    };

    // Longest common subsequence, so repeated words pair in order; `best[x][y]` is the best alignment of the
    // candidates from `x` and `y` on.
    let none = Alignment { pairs: 0, cost: 0 };
    let mut best = vec![vec![none; r.len() + 1]; l.len() + 1];
    let paired = |best: &[Vec<Alignment>], x: usize, y: usize| Alignment {
        pairs: best[x + 1][y + 1].pairs + 1,
        cost: best[x + 1][y + 1].cost + distance(x, y) as u128,
    };
    for x in (0..l.len()).rev() {
        for y in (0..r.len()).rev() {
            let skip = if best[x][y + 1].beats(best[x + 1][y]) {
                best[x][y + 1]
            } else {
                best[x + 1][y]
            };
            let pair = paired(&best, x, y);
            best[x][y] = if matches(x, y) && pair.beats(skip) {
                pair
            } else {
                skip
            };
        }
    }
    // Read the pairs back in order, taking a pair wherever the best alignment does.
    let mut pairs = Vec::new();
    let (mut x, mut y) = (0, 0);
    while x < l.len() && y < r.len() {
        if matches(x, y) && paired(&best, x, y) == best[x][y] {
            pairs.push((l[x], r[y]));
            x += 1;
            y += 1;
        } else if best[x + 1][y] == best[x][y] {
            x += 1;
        } else {
            y += 1;
        }
    }

    // Twice the middle, so the comparison stays in whole samples; u128 so absurd positions cannot overflow.
    let middle = overlap.start as u128 + overlap.end as u128;
    let off_middle = |&(i, j): &(usize, usize)| {
        (left[i].start as u128 + right[j].start as u128).abs_diff(middle)
    };
    // The first of the nearest pairs wins a tie.
    let anchor = pairs.iter().fold(
        None,
        |nearest: Option<&(usize, usize)>, pair| match nearest {
            Some(nearest) if off_middle(nearest) <= off_middle(pair) => Some(nearest),
            _ => Some(pair),
        },
    );
    let Some(&(i, j)) = anchor else {
        let before = |word: &HeardWord| 2 * (word.start as u128) < middle;
        return left
            .into_iter()
            .filter(before)
            .chain(right.into_iter().filter(|word| !before(word)))
            .collect();
    };
    let seam = seam(&left[i], &right[j]);
    let mut joined = left;
    joined.truncate(i);
    joined.push(seam);
    joined.extend(right.into_iter().skip(j + 1));
    joined
}

/// The word at a seam: its casing from the earlier chunk, which heard what preceded it, and its trailing punctuation
/// from the later chunk, which heard what follows it.
fn seam(left: &HeardWord, right: &HeardWord) -> HeardWord {
    let last_alphanumeric =
        |text: &str| text.char_indices().rev().find(|&(_, c)| is_alphanumeric(c));
    let (Some((l, lc)), Some((r, rc))) = (
        last_alphanumeric(&left.text),
        last_alphanumeric(&right.text),
    ) else {
        return left.clone();
    };
    let text = [
        &left.text[..l + lc.len_utf8()],
        &right.text[r + rc.len_utf8()..],
    ]
    .concat();
    HeardWord {
        text,
        start: left.start,
    }
}

/// What two hearings of a word must share: the text lowercased scalar by scalar with Unicode's full, context-free
/// mappings, keeping only letters, marks and numbers, in a canonical form so that canonically equivalent keys are
/// equal.
fn key(text: &str) -> String {
    let kept: String = text
        .chars()
        .flat_map(char::to_lowercase)
        .filter(|&c| is_alphanumeric(c))
        .collect();
    kept.nfd().collect()
}

/// Whether a scalar is a letter, a mark or a number (general categories L, M and N).
fn is_alphanumeric(c: char) -> bool {
    matches!(
        c.general_category_group(),
        GeneralCategoryGroup::Letter | GeneralCategoryGroup::Mark | GeneralCategoryGroup::Number
    )
}
