//! Spoken brackets, quotes and case commands turned into what they name. The words are scanned once, matching phrases
//! and pairing each closer with the most recent unmatched opener of the same kind; then the text is written again with
//! each matched pair replaced. Phrases that found no partner, or enclosed nothing, are written as the words they were.
//! A case command at the very start that is never closed changes the whole text.

use std::collections::BTreeSet;

use crate::chars::{core_range, folded, is_one_of, last, lowercase, uppercase, words};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Quote,
    Paren,
    Bracket,
    Brace,
    Backtick,
    Bold,
    Upper,
    Lower,
}

impl Kind {
    fn delimiters(self) -> (&'static str, &'static str) {
        match self {
            Kind::Quote => ("\"", "\""),
            Kind::Paren => ("(", ")"),
            Kind::Bracket => ("[", "]"),
            Kind::Brace => ("{", "}"),
            Kind::Backtick => ("`", "`"),
            Kind::Bold => ("**", "**"),
            Kind::Upper | Kind::Lower => ("", ""),
        }
    }

    fn changes_case(self) -> bool {
        matches!(self, Kind::Upper | Kind::Lower)
    }

    /// Whether a comma written just before this opener survives. It does before a quotation and a case change, where
    /// English puts one; before a bracket it is the recognizer's and goes.
    fn keeps_comma_before(self) -> bool {
        self == Kind::Quote || self.changes_case()
    }

    fn apply_case(self, text: &str) -> String {
        if self == Kind::Upper {
            uppercase(text)
        } else {
            lowercase(text)
        }
    }
}

/// Every spoken phrase: its words, its kind, and whether it opens.
const PHRASES: &[(&str, Kind, bool)] = &[
    ("quote", Kind::Quote, true),
    ("open quote", Kind::Quote, true),
    ("begin quote", Kind::Quote, true),
    ("end quote", Kind::Quote, false),
    ("close quote", Kind::Quote, false),
    ("unquote", Kind::Quote, false),
    ("end of quote", Kind::Quote, false),
    ("open paren", Kind::Paren, true),
    ("open parenthesis", Kind::Paren, true),
    ("open parentheses", Kind::Paren, true),
    ("left paren", Kind::Paren, true),
    ("paren", Kind::Paren, true),
    ("parenthesis", Kind::Paren, true),
    ("parentheses", Kind::Paren, true),
    ("close paren", Kind::Paren, false),
    ("close parenthesis", Kind::Paren, false),
    ("close parentheses", Kind::Paren, false),
    ("end paren", Kind::Paren, false),
    ("right paren", Kind::Paren, false),
    ("open bracket", Kind::Bracket, true),
    ("open square bracket", Kind::Bracket, true),
    ("left bracket", Kind::Bracket, true),
    ("close bracket", Kind::Bracket, false),
    ("close square bracket", Kind::Bracket, false),
    ("end bracket", Kind::Bracket, false),
    ("right bracket", Kind::Bracket, false),
    ("open brace", Kind::Brace, true),
    ("open curly brace", Kind::Brace, true),
    ("open curly", Kind::Brace, true),
    ("left brace", Kind::Brace, true),
    ("close brace", Kind::Brace, false),
    ("close curly brace", Kind::Brace, false),
    ("close curly", Kind::Brace, false),
    ("end brace", Kind::Brace, false),
    ("right brace", Kind::Brace, false),
    ("backtick", Kind::Backtick, true),
    ("back tick", Kind::Backtick, true),
    ("open backtick", Kind::Backtick, true),
    ("open back tick", Kind::Backtick, true),
    ("end backtick", Kind::Backtick, false),
    ("end back tick", Kind::Backtick, false),
    ("close backtick", Kind::Backtick, false),
    ("close back tick", Kind::Backtick, false),
    ("double asterisk", Kind::Bold, true),
    ("open double asterisk", Kind::Bold, true),
    ("close double asterisk", Kind::Bold, false),
    ("end double asterisk", Kind::Bold, false),
    ("all caps on", Kind::Upper, true),
    ("all caps", Kind::Upper, true),
    ("all caps off", Kind::Upper, false),
    ("end all caps", Kind::Upper, false),
    ("all lowercase", Kind::Lower, true),
    ("all lower case", Kind::Lower, true),
    ("end lowercase", Kind::Lower, false),
    ("end lower case", Kind::Lower, false),
];

/// A word that makes the bare opener after it a noun: in "send the quote", "quote" opens nothing.
const DETERMINERS: &[&str] = &[
    "a", "an", "the", "this", "that", "my", "your", "his", "her", "our", "their", "its",
];

/// How the recognizer writes "paren" when it hears it: either vowel in either place, with one "r" or two. All are read
/// as "paren".
const PAREN_SPELLINGS: &[&str] = &[
    "paran", "paren", "peran", "peren", "parran", "parren", "perran", "perren",
];

/// Punctuation the recognizer leaves at the end of the enclosed words, removed before the closing mark. A question or
/// exclamation mark belongs to the words and stays.
const STRIPPED_BEFORE_CLOSING: &[char] = &[',', ';', ':', '.'];

struct Phrase {
    words: Vec<&'static str>,
    kind: Kind,
    opens: bool,
    /// A copy of an "end …" closer spelled with "and", as the recognizer often writes it. Because "and" is common, it
    /// counts only while an opener of its kind is waiting.
    needs_opener: bool,
}

impl Phrase {
    /// Whether this opener is a single noun-like word ("quote", "paren", "backtick") that may just be the noun. Openers
    /// that start with "open", "begin" or "left", and case commands, are always commands.
    fn is_bare(&self) -> bool {
        self.opens
            && !self.kind.changes_case()
            && !matches!(self.words[0], "open" | "begin" | "left")
    }
}

/// Every phrase, and every closer starting "end" again as the "and" the recognizer hears, longest first so "end
/// quote" is never read as "end" and an opening "quote".
fn phrases() -> Vec<Phrase> {
    let mut phrases: Vec<Phrase> = PHRASES
        .iter()
        .map(|&(text, kind, opens)| Phrase {
            words: text.split(' ').collect(),
            kind,
            opens,
            needs_opener: false,
        })
        .collect();
    let misheard: Vec<Phrase> = phrases
        .iter()
        .filter(|phrase| !phrase.opens && phrase.words[0] == "end")
        .map(|phrase| {
            let mut words = phrase.words.clone();
            words[0] = "and";
            Phrase {
                words,
                kind: phrase.kind,
                opens: false,
                needs_opener: true,
            }
        })
        .collect();
    phrases.extend(misheard);
    phrases.sort_by_key(|phrase| std::cmp::Reverse(phrase.words.len()));
    phrases
}

/// One word of the text with what matching needs: the white space before it, the word as written, the core it is
/// compared by (punctuation stripped, lowercased, "paren" spellings merged), and the punctuation around the core.
struct Word<'a> {
    separator: &'a str,
    text: &'a str,
    core: String,
    has_leading_punctuation: bool,
    trailing: &'a str,
}

impl<'a> Word<'a> {
    fn new(separator: &'a str, text: &'a str) -> Self {
        let (start, end) = core_range(text);
        let core = folded(&text[start..end]);
        let core = if PAREN_SPELLINGS.contains(&core.as_str()) {
            "paren".to_owned()
        } else {
            core
        };
        Word {
            separator,
            text,
            core,
            has_leading_punctuation: start != 0,
            trailing: &text[end..],
        }
    }
}

enum Item {
    Word(usize),
    Marker {
        phrase: usize,
        words: std::ops::Range<usize>,
    },
}

/// Rewrites `text` with each matched spoken pair replaced by its marks or its case change. If nothing matched, the
/// result is `text` itself, white space included.
pub(crate) fn format(text: &str) -> String {
    let phrases = phrases();
    let (split, _) = words(text);
    let words: Vec<Word<'_>> = split
        .into_iter()
        .map(|(separator, word)| Word::new(separator, word))
        .collect();

    let mut items: Vec<Item> = Vec::with_capacity(words.len());
    let mut paired = BTreeSet::new();
    // Pairs are made as the scan goes, not afterwards: an "and …" closer counts only while an opener of its kind is
    // waiting, so it must see the openers as they stand at that word.
    let mut openers: Vec<(usize, Kind)> = Vec::new();
    let mut index = 0;
    while index < words.len() {
        let found = phrases.iter().position(|phrase| {
            phrase.words[0] == words[index].core
                && (!phrase.needs_opener || openers.iter().any(|&(_, kind)| kind == phrase.kind))
                && matches(phrase, index, &words)
        });
        let Some(found) = found else {
            items.push(Item::Word(index));
            index += 1;
            continue;
        };
        let phrase = &phrases[found];
        let item = items.len();
        items.push(Item::Marker {
            phrase: found,
            words: index..index + phrase.words.len(),
        });
        index += phrase.words.len();
        if phrase.opens {
            openers.push((item, phrase.kind));
            continue;
        }
        while let Some(position) = openers.iter().rposition(|&(_, kind)| kind == phrase.kind) {
            let opener = openers[position].0;
            if opener + 1 == item {
                // Nothing between the two: the pair stays words. If the opener was a bare noun-like word, it may have
                // been the noun, so the closer tries the next waiting opener; after any other opener it matches nothing
                // more.
                openers.remove(position);
                if let Item::Marker { phrase, .. } = items[opener]
                    && phrases[phrase].is_bare()
                {
                    continue;
                }
                break;
            }
            paired.insert(opener);
            paired.insert(item);
            // Openers of other kinds still waiting inside this pair can no longer be closed; they stay words.
            openers.truncate(position);
            break;
        }
    }

    // A case command as the first item that is still waiting at the end (it was neither closed nor dropped as an empty
    // pair) changes the case of everything after it.
    let case_prefix = match (items.first(), openers.first()) {
        (Some(&Item::Marker { phrase, .. }), Some(&(0, _)))
            if items.len() > 1 && phrases[phrase].opens && phrases[phrase].kind.changes_case() =>
        {
            Some(phrases[phrase].kind)
        }
        _ => None,
    };
    if paired.is_empty() && case_prefix.is_none() {
        return text.to_owned();
    }

    let mut output = String::with_capacity(text.len());
    let mut content_starts: Vec<usize> = Vec::new();
    let mut after_opening = false;
    let append = |output: &mut String, word: &Word<'_>, after_opening: &mut bool| {
        if !*after_opening {
            output.push_str(word.separator);
        }
        output.push_str(word.text);
        *after_opening = false;
    };
    for (item_index, item) in items.iter().enumerate() {
        if item_index == 0 && case_prefix.is_some() {
            after_opening = true;
            continue;
        }
        match *item {
            Item::Word(word) => append(&mut output, &words[word], &mut after_opening),
            Item::Marker {
                phrase,
                words: ref range,
            } => {
                let phrase = &phrases[phrase];
                if !paired.contains(&item_index) {
                    for word in range.clone() {
                        append(&mut output, &words[word], &mut after_opening);
                    }
                } else if phrase.opens {
                    if !phrase.kind.keeps_comma_before() {
                        pop_last_if(&mut output, &[',']);
                    }
                    if !after_opening {
                        output.push_str(words[range.start].separator);
                    }
                    output.push_str(phrase.kind.delimiters().0);
                    content_starts.push(output.len());
                    after_opening = true;
                } else {
                    let content_start = content_starts.pop().unwrap_or(output.len());
                    while output.len() > content_start
                        && pop_last_if(&mut output, STRIPPED_BEFORE_CLOSING)
                    {}
                    if phrase.kind.changes_case() {
                        let start = content_start.min(output.len());
                        let changed = phrase.kind.apply_case(&output[start..]);
                        output.truncate(start);
                        output.push_str(&changed);
                    }
                    output.push_str(phrase.kind.delimiters().1);
                    output.push_str(words[range.end - 1].trailing);
                }
            }
        }
    }
    match case_prefix {
        Some(kind) => kind.apply_case(&output),
        None => output,
    }
}

/// Removes the last character of `output` if it is one of `set`, and says whether it did.
fn pop_last_if(output: &mut String, set: &[char]) -> bool {
    match last(output) {
        Some(character) if is_one_of(character, set) => {
            output.truncate(output.len() - character.len());
            true
        }
        _ => false,
    }
}

fn matches(phrase: &Phrase, index: usize, words: &[Word<'_>]) -> bool {
    let Some(candidates) = words.get(index..index + phrase.words.len()) else {
        return false;
    };
    if phrase.is_bare()
        && let Some(previous) = index.checked_sub(1).map(|before| &words[before])
        && previous.trailing.is_empty()
        && DETERMINERS.contains(&previous.core.as_str())
    {
        return false;
    }
    let last_offset = phrase.words.len() - 1;
    candidates
        .iter()
        .zip(&phrase.words)
        .enumerate()
        .all(|(offset, (word, expected))| {
            word.core == *expected
                && !word.has_leading_punctuation
                && (offset == last_offset || word.trailing.is_empty())
        })
}
