//! Casing restoration (DESIGN §1.4): the recognizer may write `nixos` where the dictionary says `NixOS`.

use std::collections::HashMap;

use crate::text::{fold, is_word_character};

/// The dictionary's cased texts, sorted and indexed once to restore any number of transcripts.
#[derive(Clone, Debug, Default)]
pub struct CasingTable {
    /// Texts that folding changes, longest first by scalar count, then in scalar order.
    patterns: Vec<Pattern>,
    /// Indices into `patterns` by the first scalar of their fold, each list in `patterns`' order: a match starting
    /// at a position must begin with the fold's scalar there.
    by_first: HashMap<char, Vec<usize>>,
}

#[derive(Clone, Debug)]
struct Pattern {
    folded: Vec<char>,
    text: String,
}

impl CasingTable {
    /// The table for these entry texts. Only texts that folding changes take part; the others could only write a
    /// match as it was.
    pub fn new<'a>(texts: impl IntoIterator<Item = &'a str>) -> CasingTable {
        let mut patterns: Vec<Pattern> = texts
            .into_iter()
            .filter_map(|text| {
                let folded = fold(text);
                (folded != text).then(|| Pattern {
                    folded: folded.chars().collect(),
                    text: text.to_owned(),
                })
            })
            .collect();
        // `str` orders by UTF-8 bytes, which is scalar order.
        patterns.sort_by(|a, b| {
            b.text
                .chars()
                .count()
                .cmp(&a.text.chars().count())
                .then_with(|| a.text.cmp(&b.text))
        });
        let mut by_first: HashMap<char, Vec<usize>> = HashMap::new();
        for (index, pattern) in patterns.iter().enumerate() {
            if let Some(&first) = pattern.folded.first() {
                by_first.entry(first).or_default().push(index);
            }
        }
        CasingTable { patterns, by_first }
    }

    /// `transcript` with each whole-word match of a cased text replaced by that text. The scan runs left to right; a
    /// match starts at the start of the transcript or after a non-word character, its fold equals the folds of a run
    /// of transcript scalars (each scalar's fold taken whole), and it ends the transcript or is followed by a
    /// non-word character. The first text in the table's order that matches wins, and the scan continues after the
    /// match without rescanning it. Word characters are letters, marks, decimal digits and connector punctuation.
    pub fn apply(&self, transcript: &str) -> String {
        if self.patterns.is_empty() {
            return transcript.to_owned();
        }
        let chars: Vec<char> = transcript.chars().collect();
        let mut folded: Vec<char> = Vec::with_capacity(chars.len());
        // Where each scalar's fold starts in `folded`, then its end. Strictly rising: no scalar folds to nothing.
        let mut starts: Vec<usize> = Vec::with_capacity(chars.len() + 1);
        for &c in &chars {
            starts.push(folded.len());
            folded.extend(c.to_lowercase());
        }
        starts.push(folded.len());

        let mut output = String::with_capacity(transcript.len());
        let mut position = 0;
        'scan: while position < chars.len() {
            if position == 0 || !is_word_character(chars[position - 1]) {
                let begin = starts[position];
                for &index in self
                    .by_first
                    .get(&folded[begin])
                    .map(Vec::as_slice)
                    .unwrap_or_default()
                {
                    let pattern = &self.patterns[index];
                    let end = begin + pattern.folded.len();
                    if folded.get(begin..end) != Some(pattern.folded.as_slice()) {
                        continue;
                    }
                    // The match must end where a transcript scalar's fold ends, then at a word boundary.
                    let Ok(next) = starts.binary_search(&end) else {
                        continue;
                    };
                    if next == chars.len() || !is_word_character(chars[next]) {
                        output.push_str(&pattern.text);
                        position = next;
                        continue 'scan;
                    }
                }
            }
            output.push(chars[position]);
            position += 1;
        }
        output
    }
}
