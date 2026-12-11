//! Number words written as digits, as the Mac writes them. The text is split into tokens and goes through a fixed
//! sequence of rewrites, each reading the previous one's output: ordinals; runs of number words to digits; small
//! numbers whose context does not call for digits back to words; the words that attach to a number (percent, a
//! currency, am or pm, cents); then letter labels and months. Words that do not form one value are left as said.

use crate::chars::{characters, first, folded, is_one_of, is_uppercase, same, uppercase, words};

const UNITS: [&str; 20] = [
    "zero",
    "one",
    "two",
    "three",
    "four",
    "five",
    "six",
    "seven",
    "eight",
    "nine",
    "ten",
    "eleven",
    "twelve",
    "thirteen",
    "fourteen",
    "fifteen",
    "sixteen",
    "seventeen",
    "eighteen",
    "nineteen",
];
const TENS: [&str; 8] = [
    "twenty", "thirty", "forty", "fifty", "sixty", "seventy", "eighty", "ninety",
];
/// Multipliers that stay a word after a whole number under a thousand: "5 million", never "5,000,000".
const BIG_SCALES: [&str; 3] = ["million", "billion", "trillion"];
const UNIT_ORDINALS: [&str; 9] = [
    "first", "second", "third", "fourth", "fifth", "sixth", "seventh", "eighth", "ninth",
];
/// Ordinals from ten up, with their values. These become digits wherever they occur, unless they are a fraction.
const LARGE_ORDINALS: [(&str, i64); 18] = [
    ("tenth", 10),
    ("eleventh", 11),
    ("twelfth", 12),
    ("thirteenth", 13),
    ("fourteenth", 14),
    ("fifteenth", 15),
    ("sixteenth", 16),
    ("seventeenth", 17),
    ("eighteenth", 18),
    ("nineteenth", 19),
    ("twentieth", 20),
    ("thirtieth", 30),
    ("fortieth", 40),
    ("fiftieth", 50),
    ("sixtieth", 60),
    ("seventieth", 70),
    ("eightieth", 80),
    ("ninetieth", 90),
];
const MONTHS: [&str; 12] = [
    "january",
    "february",
    "march",
    "april",
    "may",
    "june",
    "july",
    "august",
    "september",
    "october",
    "november",
    "december",
];
/// A small number right after one of these names something, so it keeps its digit: "chapter 2".
const LABELS: &[&str] = &[
    "step", "steps", "version", "page", "pages", "line", "lines", "chapter", "section", "option",
    "item", "number", "issue", "level", "phase", "figure", "fig", "table", "slide", "slides",
    "grade", "part", "episode", "season", "volume", "vol", "row", "column", "exhibit", "appendix",
    "room", "gate", "platform", "floor",
];
/// A small number right before one of these measures something, so it keeps its digit: "8 cores".
const UNIT_WORDS: &[&str] = &[
    "percent",
    "percentage",
    "basis",
    "bps",
    "bytes",
    "byte",
    "kb",
    "mb",
    "gb",
    "tb",
    "kilobytes",
    "megabytes",
    "gigabytes",
    "terabytes",
    "bits",
    "kilobits",
    "megabits",
    "gigabits",
    "milliseconds",
    "ms",
    "microseconds",
    "nanoseconds",
    "hertz",
    "hz",
    "khz",
    "mhz",
    "ghz",
    "kilometers",
    "kilometres",
    "km",
    "meters",
    "metres",
    "centimeters",
    "cm",
    "millimeters",
    "mm",
    "miles",
    "mile",
    "feet",
    "foot",
    "inches",
    "inch",
    "kilograms",
    "kg",
    "grams",
    "pounds",
    "lbs",
    "tons",
    "tonnes",
    "ounces",
    "liters",
    "litres",
    "ml",
    "degrees",
    "volts",
    "watts",
    "kw",
    "kwh",
    "megawatts",
    "gigawatts",
    "amps",
    "pixels",
    "px",
    "cores",
    "threads",
    "cents",
    "cent",
    "dollars",
    "dollar",
    "bucks",
    "euros",
    "euro",
];
const CURRENCIES: [(&str, &str); 5] = [
    ("dollars", "$"),
    ("dollar", "$"),
    ("bucks", "$"),
    ("euros", "€"),
    ("euro", "€"),
];
/// After one of these, "point" is the noun ("my point"), so a digit word after it is not a decimal.
const POINT_NOUN_PREVIOUS: &[&str] = &[
    "a", "an", "the", "this", "that", "my", "your", "our", "their", "his", "her", "its", "good",
    "great", "fair", "valid", "main", "key", "next", "last", "first", "second", "one", "no",
    "each", "every", "some", "any", "which", "what", "another", "final",
];
/// A word between two numbers that makes them a range. "between … and" is recognised separately.
const RANGE_WORDS: [&str; 3] = ["to", "through", "or"];
/// Capitals that join a small number into a code such as "B2" or "4K". "A" and "I" are left out: they are words.
const LETTER_LABELS: [char; 24] = [
    'B', 'C', 'D', 'E', 'F', 'G', 'H', 'J', 'K', 'L', 'M', 'N', 'O', 'P', 'Q', 'R', 'S', 'T', 'U',
    'V', 'W', 'X', 'Y', 'Z',
];

fn unit_value(word: &str) -> Option<i64> {
    UNITS
        .iter()
        .position(|&unit| unit == word)
        .and_then(|value| i64::try_from(value).ok())
}

fn tens_value(word: &str) -> Option<i64> {
    TENS.iter()
        .position(|&tens| tens == word)
        .and_then(|index| i64::try_from(index * 10 + 20).ok())
}

fn scale_value(word: &str) -> Option<i64> {
    match word {
        "thousand" => Some(1_000),
        "million" => Some(1_000_000),
        "billion" => Some(1_000_000_000),
        "trillion" => Some(1_000_000_000_000),
        _ => None,
    }
}

fn is_number_word(word: &str) -> bool {
    word == "hundred"
        || word == "oh"
        || unit_value(word).is_some()
        || tens_value(word).is_some()
        || scale_value(word).is_some()
}

fn single_digit(word: &str) -> Option<i64> {
    unit_value(word).filter(|&value| value < 10)
}

fn unit_ordinal(word: &str) -> Option<i64> {
    UNIT_ORDINALS
        .iter()
        .position(|&ordinal| ordinal == word)
        .and_then(|index| i64::try_from(index + 1).ok())
}

fn large_ordinal(word: &str) -> Option<i64> {
    LARGE_ORDINALS
        .iter()
        .find(|(ordinal, _)| *ordinal == word)
        .map(|&(_, value)| value)
}

fn currency(word: &str) -> Option<&'static str> {
    CURRENCIES
        .iter()
        .find(|(name, _)| *name == word)
        .map(|&(_, symbol)| symbol)
}

/// "$" or "€" as a character of its own, not carrying a combining mark.
fn is_currency_symbol(character: &str) -> bool {
    character == "$" || character == "€"
}

fn is_am_pm(word: &str) -> bool {
    matches!(word, "am" | "pm" | "a.m" | "p.m")
}

/// Every character is an ASCII digit, and there are between one and `max` of them.
fn is_digits(text: &str, max: usize) -> bool {
    (1..=max).contains(&text.len()) && text.bytes().all(|byte| byte.is_ascii_digit())
}

/// Whether `word` names a month. An all-lowercase "may" does not: it is more often the verb.
fn is_month(word: &str) -> bool {
    !same(word, "may") && MONTHS.contains(&folded(word).as_str())
}

/// The word with its first character uppercased.
fn capitalized(word: &str) -> String {
    match first(word) {
        Some(character) => uppercase(character) + &word[character.len()..],
        None => String::new(),
    }
}

use token::Token;

/// A word of the transcript. In its own module so that `core` and the `lower` derived from it can change only
/// together.
mod token {
    use crate::chars::{core_range, folded};

    /// One word of the input, kept in parts: the white space before it, the punctuation it starts and ends with, and
    /// the core between them.
    #[derive(Clone)]
    pub(super) struct Token {
        pub(super) separator: String,
        pub(super) lead: String,
        pub(super) trail: String,
        core: String,
        /// `core` lowercased in the canonical form. Every rule reads it, so it is made once per change of `core`.
        lower: String,
    }

    impl Token {
        pub(super) fn new(separator: &str, text: &str) -> Self {
            let (start, end) = core_range(text);
            Token {
                separator: separator.to_owned(),
                lead: text[..start].to_owned(),
                trail: text[end..].to_owned(),
                core: text[start..end].to_owned(),
                lower: folded(&text[start..end]),
            }
        }

        pub(super) fn core(&self) -> &str {
            &self.core
        }

        pub(super) fn lower(&self) -> &str {
            &self.lower
        }

        pub(super) fn set_core(&mut self, core: String) {
            self.lower = folded(&core);
            self.core = core;
        }

        /// The word as written, punctuation included.
        pub(super) fn text(&self) -> String {
            format!("{}{}{}", self.lead, self.core, self.trail)
        }

        /// The number words in this token (a hyphenated "forty-two" gives two), or `None` when any part is not a number
        /// word.
        pub(super) fn number_words(&self) -> Option<Vec<String>> {
            if self.lower.is_empty() {
                return None;
            }
            let words = super::split_on_hyphens(&self.lower);
            words
                .iter()
                .all(|word| super::is_number_word(word))
                .then_some(words)
        }
    }
}

/// `text` split at each "-" character, keeping empty pieces. `text` is canonical, so a "-" is always U+002D alone;
/// one carrying a combining mark is another character.
fn split_on_hyphens(text: &str) -> Vec<String> {
    let mut pieces = vec![String::new()];
    for character in characters(text) {
        if character == "-" {
            pieces.push(String::new());
        } else if let Some(piece) = pieces.last_mut() {
            piece.push_str(character);
        }
    }
    pieces
}

/// `text` before and after its first "-" character.
fn split_at_first_hyphen(text: &str) -> Option<(&str, &str)> {
    let (offset, _) = crate::chars::indexed(text).find(|&(_, character)| character == "-")?;
    Some((&text[..offset], &text[offset + 1..]))
}

/// Why a run of number words was written as digits.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// Zero to nine: digits only where the context asks for them.
    Small,
    /// Any other value these rules wrote in digits.
    Other,
}

/// Digits these rules wrote, with the words they replace, so a small number can go back to them.
#[derive(Clone)]
struct Written {
    kind: Kind,
    said: String,
}

/// A piece of the output: a word as written, or digits written in place of number words.
#[derive(Clone)]
struct Piece {
    separator: String,
    lead: String,
    value: String,
    trail: String,
    /// `Some` exactly when `value` is digits these rules wrote and could still take back.
    written: Option<Written>,
}

impl Piece {
    fn word(token: &Token) -> Self {
        Piece {
            separator: token.separator.clone(),
            lead: token.lead.clone(),
            value: token.core().to_owned(),
            trail: token.trail.clone(),
            written: None,
        }
    }

    fn kind(&self) -> Option<Kind> {
        self.written.as_ref().map(|written| written.kind)
    }

    fn lower(&self) -> String {
        folded(&self.value)
    }

    /// No punctuation follows the word.
    fn is_bare(&self) -> bool {
        self.trail.is_empty()
    }

    /// Digits, whether the recognizer wrote them ("42", "$5", "3:30") or these rules did.
    fn is_numeric(&self) -> bool {
        let mut digits = self.value.as_str();
        while let Some(symbol) = first(digits).filter(|&character| is_currency_symbol(character)) {
            digits = &digits[symbol.len()..];
        }
        self.written.is_some()
            || (digits.starts_with(|c: char| c.is_ascii_digit())
                && digits
                    .chars()
                    .all(|c| c.is_ascii_digit() || matches!(c, ',' | '.' | ':')))
    }
}

/// Rewrites `text` with digits wherever a number was said. White space, and every word that is not part of a number,
/// come back exactly as they were.
pub(crate) fn format(text: &str) -> String {
    let (split, tail) = words(text);
    if split.is_empty() {
        return text.to_owned();
    }
    let mut tokens: Vec<Token> = split
        .into_iter()
        .map(|(separator, word)| Token::new(separator, word))
        .collect();
    rewrite_ordinals(&mut tokens);
    let mut pieces = number_spans(&tokens);
    choose_small_numbers(&mut pieces);
    attach_suffixes(&mut pieces);
    attach_cents(&mut pieces);
    join_letters_and_months(&mut pieces);
    let mut output: String = pieces
        .iter()
        .map(|piece| {
            format!(
                "{}{}{}{}",
                piece.separator, piece.lead, piece.value, piece.trail
            )
        })
        .collect();
    output.push_str(tail);
    output
}

// MARK: Parsing number words

/// The value of `words` read as exactly one cardinal number, or `None`. "three hundred and nine thousand" is one;
/// "three nine" is two, so it is `None`.
fn cardinal<S: AsRef<str>>(words: &[S]) -> Option<i64> {
    #[derive(Clone, Copy, PartialEq, Eq)]
    enum Last {
        Unit,
        Teen,
        Tens,
        Hundred,
        Scale,
    }
    let mut total: i64 = 0;
    let mut current: Option<i64> = None;
    let mut last: Option<Last> = None;
    let mut largest_scale = i64::MAX;
    for (index, word) in words.iter().enumerate() {
        let word = word.as_ref();
        if word == "and" {
            if !matches!(last, Some(Last::Hundred | Last::Scale)) || index + 1 >= words.len() {
                return None;
            }
        } else if let Some(value) = unit_value(word) {
            let after_units = matches!(last, Some(Last::Unit | Last::Teen));
            let after_tens = last == Some(Last::Tens) && (value >= 10 || value == 0);
            let lone_zero = value == 0 && (current.is_some() || total > 0 || words.len() > 1);
            if after_units || after_tens || lone_zero {
                return None;
            }
            current = Some(current.unwrap_or(0).checked_add(value)?);
            last = Some(if value >= 10 { Last::Teen } else { Last::Unit });
        } else if let Some(value) = tens_value(word) {
            if matches!(last, Some(Last::Unit | Last::Teen | Last::Tens)) {
                return None;
            }
            current = Some(current.unwrap_or(0).checked_add(value)?);
            last = Some(Last::Tens);
        } else if word == "hundred" {
            let multiplier =
                current.filter(|&multiplier| multiplier < 100 && last != Some(Last::Hundred))?;
            current = Some(multiplier * 100);
            last = Some(Last::Hundred);
        } else {
            let scale = scale_value(word).filter(|&scale| scale < largest_scale)?;
            total = total.checked_add(current?.checked_mul(scale)?)?;
            current = None;
            largest_scale = scale;
            last = Some(Last::Scale);
        }
    }
    last?;
    total.checked_add(current.unwrap_or(0))
}

/// A value from 10 to 99 said as words, or "oh" and a digit written as a zero-padded pair ("07").
fn two_digits<S: AsRef<str>>(words: &[S]) -> Option<String> {
    if let [oh, digit] = words
        && oh.as_ref() == "oh"
        && let Some(value) = single_digit(digit.as_ref()).filter(|&value| value > 0)
    {
        return Some(format!("0{value}"));
    }
    cardinal(words)
        .filter(|value| (10..=99).contains(value))
        .map(|value| value.to_string())
}

/// A year said in two halves, century first: "nineteen ninety nine" is 1999 and "twenty oh three" 2003. The century
/// must be 13 to 20, so that a time such as "twelve fifteen" is not taken for a year.
fn year<S: AsRef<str>>(words: &[S]) -> Option<String> {
    let (century, rest) = words.split_first()?;
    let century =
        cardinal(std::slice::from_ref(century)).filter(|century| (13..=20).contains(century))?;
    Some(format!("{century}{}", two_digits(rest)?))
}

/// At least two single digits, with "oh" as a zero between them, written digit by digit: a code, not a quantity.
fn digit_run<S: AsRef<str>>(words: &[S]) -> Option<String> {
    let first = words.first()?.as_ref();
    let last = words.last()?.as_ref();
    if words.len() < 2 || first == "oh" || last == "oh" {
        return None;
    }
    words
        .iter()
        .map(|word| match word.as_ref() {
            "oh" => Some('0'),
            word => single_digit(word)
                .and_then(|value| char::from_digit(u32::try_from(value).ok()?, 10)),
        })
        .collect()
}

/// A clock time from the words before "am" or "pm": the hour (one to twelve) and, if said, the minutes (below 60).
fn time<S: AsRef<str>>(words: &[S]) -> Option<String> {
    (1..words.len().min(3)).find_map(|split| {
        let hour = cardinal(&words[..split]).filter(|hour| (1..=12).contains(hour))?;
        let minutes = two_digits(&words[split..])
            .filter(|minutes| minutes.parse::<u8>().is_ok_and(|m| m < 60))?;
        Some(format!("{hour}:{minutes}"))
    })
}

/// `value` in digits, with commas between the thousands once it has five digits or more.
fn grouped(value: i64) -> String {
    let digits = value.to_string();
    if value < 10_000 {
        return digits;
    }
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

fn ordinal(value: i64) -> String {
    let suffix = match (value % 100, value % 10) {
        (11..=13, _) => "th",
        (_, 1) => "st",
        (_, 2) => "nd",
        (_, 3) => "rd",
        _ => "th",
    };
    format!("{value}{suffix}")
}

// MARK: Ordinals

/// The value of a tens word followed by a unit ordinal.
fn compound_ordinal(tens: &str, unit: &str) -> Option<i64> {
    Some(tens_value(tens)? + unit_ordinal(unit)?)
}

/// A day already written as digits with an ordinal suffix.
fn is_written_ordinal(word: &str) -> bool {
    let digits: usize = characters(word)
        .take_while(|character| character.len() == 1 && character.as_bytes()[0].is_ascii_digit())
        .map(str::len)
        .sum();
    digits > 0 && matches!(&word[digits..], "st" | "nd" | "rd" | "th")
}

/// Writes ordinals as digits: compound ones made of two words or a hyphenated word, those from tenth up, and first to
/// ninth only right after a month, which gets its capital. A tens word directly after another number word belongs to a
/// year, and an ordinal after "a", "an", "one" or "per" is a fraction; both stay words.
fn rewrite_ordinals(tokens: &mut Vec<Token>) {
    // A two-word ordinal becomes one token, so the list is compacted in place: `read` runs ahead of `written`. The
    // token before the current one is therefore the last one written, already in its new form.
    let mut read = 0;
    let mut written: usize = 0;
    while read < tokens.len() {
        let mut token = tokens[read].clone();
        read += 1;
        let previous = written
            .checked_sub(1)
            .map(|index| &tokens[index])
            .filter(|token| token.trail.is_empty());
        let after_number = previous.is_some_and(|previous| previous.number_words().is_some());
        let fraction =
            previous.is_some_and(|previous| matches!(previous.lower(), "a" | "an" | "one" | "per"));
        if let Some((tens, unit)) = split_at_first_hyphen(token.lower())
            && let Some(value) = compound_ordinal(tens, unit)
        {
            if !after_number {
                token.set_core(ordinal(value));
            }
        } else if token.trail.is_empty()
            && let Some(next) = tokens.get(read).filter(|next| next.lead.is_empty())
            && let Some(value) = compound_ordinal(token.lower(), next.lower())
        {
            if !after_number {
                token.set_core(ordinal(value));
                token.trail = next.trail.clone();
                read += 1;
            }
        } else if let Some(value) = large_ordinal(token.lower())
            && !fraction
        {
            token.set_core(ordinal(value));
        }
        tokens[written] = token;
        written += 1;
    }
    tokens.truncate(written);
    // An ordinal after a month is a day: it becomes digits, and the month is capitalized.
    for index in 1..tokens.len() {
        let (month, day) = (&tokens[index - 1], &tokens[index]);
        if !is_month(month.core()) || !month.trail.is_empty() || !day.lead.is_empty() {
            continue;
        }
        if let Some(value) = unit_ordinal(day.lower()) {
            tokens[index].set_core(ordinal(value));
        } else if !is_written_ordinal(day.lower()) {
            continue;
        }
        let month = capitalized(tokens[index - 1].core());
        tokens[index - 1].set_core(month);
    }
}

// MARK: Number spans

/// Turns each run of adjacent number words into one piece of digits when the run reads as a number, a year, a digit
/// sequence or a time. Runs that read as none of them go through as words.
fn number_spans(tokens: &[Token]) -> Vec<Piece> {
    let mut pieces = Vec::with_capacity(tokens.len());
    let mut i = 0;
    while i < tokens.len() {
        let token = &tokens[i];
        let (mut words, mut end) = match token.number_words() {
            Some(words) => (words, i + 1),
            // A decimal with no whole part is read as zero point something.
            None if starts_bare_decimal(tokens, i) => (vec!["zero".to_owned()], i),
            None => {
                pieces.push(Piece::word(token));
                i += 1;
                continue;
            }
        };
        let mut decimals: Option<String> = None;
        while end < tokens.len()
            && (end == i || tokens[end - 1].trail.is_empty())
            && tokens[end].lead.is_empty()
        {
            let next = &tokens[end];
            if let Some(more) = next.number_words() {
                if words
                    .last()
                    .is_some_and(|last| BIG_SCALES.contains(&last.as_str()))
                    && !run_contains(tokens, end, &["hundred", "thousand"])
                {
                    // After a big scale, more number words join only if they include a hundred or a thousand:
                    // "two million three people" is two numbers.
                    break;
                }
                words.extend(more);
                end += 1;
            } else if let Some(after) = and_a_half(tokens, end) {
                // "and a half" is taken only before percent, a big scale or a currency, where it makes a value such as
                // 7.5%. Before anything else the words stay.
                decimals = Some("5".to_owned());
                end = take_big_scale(tokens, after, &mut words);
                break;
            } else if next.lower() == "and"
                && next.trail.is_empty()
                && words
                    .last()
                    .is_some_and(|last| last == "hundred" || scale_value(last).is_some())
                && tokens
                    .get(end + 1)
                    .is_some_and(|after| after.lead.is_empty() && after.number_words().is_some())
            {
                words.push("and".to_owned());
                end += 1;
            } else if next.lower() == "point" && next.trail.is_empty() {
                let mut digits = String::new();
                let mut k = end + 1;
                while let Some(value) = tokens
                    .get(k)
                    .filter(|token| token.lead.is_empty())
                    .and_then(|token| single_digit(token.lower()))
                {
                    digits.push_str(&value.to_string());
                    k += 1;
                    if !tokens[k - 1].trail.is_empty() {
                        break;
                    }
                }
                if !digits.is_empty() {
                    decimals = Some(digits);
                    end = take_big_scale(tokens, k, &mut words);
                }
                break;
            } else {
                break;
            }
        }
        if end == i {
            // "point" with no digit after it is only the word.
            pieces.push(Piece::word(token));
            i += 1;
            continue;
        }
        let before_am_pm = tokens[end - 1].trail.is_empty()
            && tokens
                .get(end)
                .is_some_and(|next| next.lead.is_empty() && is_am_pm(next.lower()));
        let clock = if before_am_pm && decimals.is_none() {
            time(&words)
        } else {
            None
        };
        let rendered = match clock {
            Some(clock) => Some((clock, Kind::Other)),
            None => render(&words, decimals.as_deref()),
        };
        let Some((value, kind)) = rendered else {
            pieces.extend(tokens[i..end].iter().map(Piece::word));
            i = end;
            continue;
        };
        // A small number followed by a capital letter becomes one code: "4K".
        if kind == Kind::Small
            && tokens[end - 1].trail.is_empty()
            && let Some(letter) = tokens
                .get(end)
                .filter(|next| next.lead.is_empty() && is_one_of(next.core(), &LETTER_LABELS))
        {
            pieces.push(Piece {
                separator: token.separator.clone(),
                lead: token.lead.clone(),
                value: value + letter.core(),
                trail: letter.trail.clone(),
                written: None,
            });
            i = end + 1;
            continue;
        }
        let mut said = String::new();
        for (offset, word) in tokens[i..end].iter().enumerate() {
            if offset > 0 {
                said.push_str(&word.separator);
            }
            said.push_str(&word.text());
        }
        pieces.push(Piece {
            separator: token.separator.clone(),
            lead: token.lead.clone(),
            value,
            trail: tokens[end - 1].trail.clone(),
            written: Some(Written { kind, said }),
        });
        i = end;
    }
    pieces
}

/// Whether `tokens[i]` starts a decimal with no whole part, such as "point two". Not when the word before it makes
/// "point" a noun.
fn starts_bare_decimal(tokens: &[Token], i: usize) -> bool {
    let token = &tokens[i];
    let digit_follows = tokens
        .get(i + 1)
        .is_some_and(|next| next.lead.is_empty() && single_digit(next.lower()).is_some());
    if token.lower() != "point" || !token.trail.is_empty() || !digit_follows {
        return false;
    }
    let noun = i
        .checked_sub(1)
        .map(|index| &tokens[index])
        .is_some_and(|previous| {
            previous.trail.is_empty() && POINT_NOUN_PREVIOUS.contains(&previous.lower())
        });
    !noun
}

/// Whether the number words from `tokens[start]` on, up to the first punctuation, include any of `needles`.
fn run_contains(tokens: &[Token], start: usize, needles: &[&str]) -> bool {
    for token in &tokens[start..] {
        let Some(words) = token.number_words() else {
            return false;
        };
        if words.iter().any(|word| needles.contains(&word.as_str())) {
            return true;
        }
        if !token.trail.is_empty() {
            return false;
        }
    }
    false
}

/// When `index` starts "and a half" followed by percent, a big scale or a currency, the position just past "half".
fn and_a_half(tokens: &[Token], index: usize) -> Option<usize> {
    let [and, a, half, next] = tokens.get(index..index + 4)? else {
        return None;
    };
    let follows = next.lower() == "percent"
        || BIG_SCALES.contains(&next.lower())
        || currency(next.lower()).is_some();
    let joined = [and, a, half].iter().all(|token| token.trail.is_empty())
        && [a, half, next].iter().all(|token| token.lead.is_empty());
    (and.lower() == "and" && a.lower() == "a" && half.lower() == "half" && joined && follows)
        .then_some(index + 3)
}

/// Adds a big scale word that follows the decimal digits to `words`, so "1.5 billion" keeps its word. Returns the
/// position after what it took.
fn take_big_scale(tokens: &[Token], index: usize, words: &mut Vec<String>) -> usize {
    match tokens.get(index) {
        Some(scale)
            if tokens[index - 1].trail.is_empty()
                && scale.lead.is_empty()
                && BIG_SCALES.contains(&scale.lower()) =>
        {
            words.push(scale.lower().to_owned());
            index + 1
        }
        _ => index,
    }
}

/// The written form of a run of number words and why it was written, or `None` when the run is not one value.
fn render(words: &[String], decimals: Option<&str>) -> Option<(String, Kind)> {
    let scale = match words {
        [_, .., last] if BIG_SCALES.contains(&last.as_str()) => Some(last.as_str()),
        _ => None,
    };
    if let Some(decimals) = decimals {
        let whole = if scale.is_some() {
            &words[..words.len() - 1]
        } else {
            words
        };
        let head = if whole == ["zero"] {
            "0".to_owned()
        } else {
            grouped(cardinal(whole)?)
        };
        let scale = scale.map(|scale| format!(" {scale}")).unwrap_or_default();
        return Some((format!("{head}.{decimals}{scale}"), Kind::Other));
    }
    if let Some(value) = cardinal(words) {
        if words.len() == 1 && value < 10 {
            return Some((value.to_string(), Kind::Small));
        }
        if let Some(scale) = scale
            && let Some(head) = cardinal(&words[..words.len() - 1]).filter(|&head| head < 1000)
        {
            return Some((format!("{head} {scale}"), Kind::Other));
        }
        return Some((grouped(value), Kind::Other));
    }
    year(words)
        .or_else(|| digit_run(words))
        .map(|value| (value, Kind::Other))
}

// MARK: Small numbers

/// Decides which single digits stay digits. One does only when its neighbours make it a quantity, a label or part of a
/// list or range; every other one goes back to the words it was said as.
fn choose_small_numbers(pieces: &mut [Piece]) {
    let mut keep: Vec<bool> = (0..pieces.len())
        .map(|k| kept_before_ranges(pieces, k))
        .collect();
    // Ranges spread digits: once one end of a range is digits, so is the other, which can carry along a chain.
    let mut changed = true;
    while changed {
        changed = false;
        for k in 0..pieces.len() {
            if pieces[k].kind() == Some(Kind::Small)
                && !keep[k]
                && ((k >= 2 && in_range(pieces, &keep, k - 2, k))
                    || in_range(pieces, &keep, k, k + 2))
            {
                keep[k] = true;
                changed = true;
            }
        }
    }
    for (piece, kept) in pieces.iter_mut().zip(keep) {
        if kept {
            continue;
        }
        if let Some(written) = piece.written.take() {
            // The words go back as said, with the punctuation they carried.
            piece.lead.clear();
            piece.value = written.said;
            piece.trail.clear();
        }
    }
}

/// Whether `pieces[k]` will be digits in the output: chosen here, or digits already in the transcript.
fn stays_digits(pieces: &[Piece], keep: &[bool], k: usize) -> bool {
    keep[k] || (pieces[k].written.is_none() && pieces[k].is_numeric())
}

/// Whether `pieces[first]` and `pieces[second]` form a range around a joining word, with digits on at least one side.
fn in_range(pieces: &[Piece], keep: &[bool], first: usize, second: usize) -> bool {
    let joiner = first + 1;
    if second >= pieces.len()
        || !pieces[first].is_numeric()
        || !pieces[second].is_numeric()
        || !(stays_digits(pieces, keep, first) || stays_digits(pieces, keep, second))
        || !pieces[first].is_bare()
        || !pieces[joiner].is_bare()
        || !pieces[joiner].lead.is_empty()
        || !pieces[second].lead.is_empty()
    {
        return false;
    }
    let word = pieces[joiner].lower();
    RANGE_WORDS.contains(&word.as_str())
        || (word == "and"
            && first.checked_sub(1).is_some_and(|before| {
                pieces[before].is_bare() && pieces[before].lower() == "between"
            }))
}

/// Whether `pieces[k]` keeps its digits because of its own neighbours, before ranges are looked at.
fn kept_before_ranges(pieces: &[Piece], k: usize) -> bool {
    match pieces[k].kind() {
        None => return false,
        Some(Kind::Other) => return true,
        Some(Kind::Small) => {}
    }
    let piece = &pieces[k];
    let previous = k
        .checked_sub(1)
        .map(|index| &pieces[index])
        .filter(|previous| previous.is_bare());
    let next = pieces
        .get(k + 1)
        .filter(|next| piece.is_bare() && next.lead.is_empty());
    let label = previous.is_some_and(|previous| {
        LABELS.contains(&previous.lower().as_str())
            || is_one_of(&previous.value, &LETTER_LABELS)
            || is_month(&previous.value)
    });
    let unit = next.is_some_and(|next| {
        let lower = next.lower();
        UNIT_WORDS.contains(&lower.as_str()) || is_am_pm(&lower)
    });
    // In a comma-separated series every number is a digit: "4, 5, 6".
    let number = |p: usize| pieces.get(p).is_some_and(Piece::is_numeric);
    let listed = |p: usize| number(p) && same(&pieces[p].trail, ",");
    let list = (k > 0 && listed(k - 1)) || (number(k + 1) && same(&piece.trail, ","));
    // After two listed numbers, the one after "and" or "or" ends the same series.
    let last_item = k >= 3
        && previous.is_some_and(|previous| {
            previous.lead.is_empty() && matches!(previous.lower().as_str(), "and" | "or")
        })
        && listed(k - 2)
        && listed(k - 3);
    label || unit || list || last_item
}

// MARK: Suffixes

/// Joins "percent", a currency word or am/pm onto the number before it. A join uses up the following piece, and the
/// joined piece is not looked at again.
fn attach_suffixes(pieces: &mut Vec<Piece>) {
    let mut read = 0;
    let mut written = 0;
    while read < pieces.len() {
        let mut piece = pieces[read].clone();
        read += 1;
        if let Some(next) = pieces
            .get(read)
            .filter(|next| piece.is_numeric() && piece.is_bare() && next.lead.is_empty())
        {
            let lower = next.lower();
            if lower == "percent" {
                piece.value.push('%');
                piece.trail = next.trail.clone();
                read += 1;
            } else if let Some(symbol) = currency(&lower)
                && !first(&piece.value).is_some_and(is_currency_symbol)
            {
                // Four-digit money is grouped too, as amounts are written: $5,000.
                if is_digits(&piece.value, 4) && piece.value.len() == 4 {
                    piece.value.insert(1, ',');
                }
                piece.value.insert_str(0, symbol);
                piece.trail = next.trail.clone();
                read += 1;
            } else if is_am_pm(&lower) && is_clock_time(&piece.value) {
                let mut trail = next.trail.clone();
                read += 1;
                // "p.m." keeps its period only where a sentence ends there: last in the text, or followed by a
                // capitalized word.
                if lower.contains('.') && first(&trail) == Some(".") {
                    let sentence_ends = pieces.get(read).is_none_or(|after| {
                        after.lead.is_empty() && first(&after.value).is_some_and(is_uppercase)
                    });
                    if !sentence_ends {
                        trail.remove(0);
                    }
                }
                piece
                    .value
                    .push_str(if lower.starts_with('p') { " PM" } else { " AM" });
                piece.trail = trail;
            }
        }
        pieces[written] = piece;
        written += 1;
    }
    pieces.truncate(written);
}

/// Whether `value` reads as a clock hour from 1 to 12, optionally with two-digit minutes ("7", "7:45").
fn is_clock_time(value: &str) -> bool {
    let (hour, minutes) = value.split_once(':').unwrap_or((value, "00"));
    is_digits(hour, 2)
        && is_digits(minutes, 2)
        && minutes.len() == 2
        && hour
            .parse::<u8>()
            .is_ok_and(|hour| (1..=12).contains(&hour))
}

/// Combines whole dollars with the cents said after them: "$4 and 50 cents" becomes "$4.50". The pieces it combines are
/// dropped, as in [`attach_suffixes`].
fn attach_cents(pieces: &mut Vec<Piece>) {
    let mut read = 0;
    let mut written = 0;
    while read < pieces.len() {
        let k = read;
        let mut piece = pieces[k].clone();
        read += 1;
        let whole_dollars = piece.is_bare()
            && first(&piece.value) == Some("$")
            && is_digits(&piece.value[1..], usize::MAX);
        let and =
            usize::from(pieces.get(k + 1).is_some_and(|next| {
                next.is_bare() && next.lead.is_empty() && next.lower() == "and"
            }));
        let (cents, word) = (k + 1 + and, k + 2 + and);
        if whole_dollars
            && word < pieces.len()
            && pieces[cents].is_bare()
            && pieces[cents].lead.is_empty()
            && is_digits(&pieces[cents].value, 2)
            && pieces[word].lead.is_empty()
            && matches!(pieces[word].lower().as_str(), "cents" | "cent")
        {
            let amount: u8 = pieces[cents].value.parse().unwrap_or(0);
            piece.value.push_str(&format!(".{amount:02}"));
            piece.trail = pieces[word].trail.clone();
            read = word + 1;
        }
        pieces[written] = piece;
        written += 1;
    }
    pieces.truncate(written);
}

// MARK: Letters and months

/// Joins a capital label to the digits after it ("B 2" becomes "B2"), and capitalizes a month name before a number.
fn join_letters_and_months(pieces: &mut [Piece]) {
    for k in 1..pieces.len() {
        if pieces[k].written.is_none() || !pieces[k - 1].is_bare() || !pieces[k].lead.is_empty() {
            continue;
        }
        if is_one_of(&pieces[k - 1].value, &LETTER_LABELS)
            && pieces[k - 1].lead.is_empty()
            && pieces[k].value.bytes().all(|byte| byte.is_ascii_digit())
        {
            pieces[k].separator.clear();
        } else if is_month(&pieces[k - 1].value) {
            pieces[k - 1].value = capitalized(&pieces[k - 1].value);
        }
    }
}
