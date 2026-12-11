//! One chunk from samples to words (`Model::recognise`; part 1, 6), against the reference engine on every golden clip
//! and every 15 s window of the dictation path, at both precisions; and the same results at any thread count and
//! on every tier.
//!
//! Each recognition is watched by [`Check`], which compares every value the golden data holds as the engine
//! computes it, so a failure names the first point that differs, not only the words.

mod support;

use std::collections::{BTreeSet, HashMap};
use std::convert::Infallible;
use std::io::Write;

use sorello_chunk::{HeardWord, Transcription};
use sorello_dictionary::{Entry, PreparedDictionary};
use sorello_engine::{
    Cancel, Failure, Model, NoProbe, Point, Precision, Probe, RecogniseError, Tier, Value,
};
use support::golden::{Golden, Set, Tensor};
use support::recorder::{Recorded, Recorder, golden_name, series_name};

/// The blank's id in a decision's choice (part 3).
const BLANK: i32 = 1024;

/// The most samples one recognition takes (ruling E5); whole-clip runs longer than this are covered window by
/// window.
const ONE_CALL: usize = 240_000;

/// Whether a recognition of `samples` samples runs in this build. Debug builds run only the short clips (at most
/// 2 s): the model is too slow unoptimised for the rest, which release builds run.
fn runs_in_this_build(samples: usize) -> bool {
    !cfg!(debug_assertions) || samples <= 32_000
}

/// Says loudly that `what` was not run in this build.
fn skipped(test: &str, what: &str) {
    let _ = writeln!(
        std::io::stderr(),
        "*** {test}: {what} skipped in a debug build; run the release build for it ***"
    );
}

/// The words of a golden index's `[[text, start], ...]` list.
fn golden_words(list: &serde_json::Value) -> Vec<HeardWord> {
    list.as_array()
        .unwrap_or_else(|| panic!("words is not a list"))
        .iter()
        .map(|word| HeardWord {
            text: word[0]
                .as_str()
                .unwrap_or_else(|| panic!("a word has no text"))
                .to_owned(),
            start: word[1]
                .as_u64()
                .unwrap_or_else(|| panic!("a word has no start")) as usize,
        })
        .collect()
}

/// The `(token, frame)` pairs of a golden index's `tokens` and `token_frames` lists.
fn golden_tokens(index: &serde_json::Value) -> Vec<(i32, i32)> {
    let list = |key: &str| -> Vec<i32> {
        index[key]
            .as_array()
            .unwrap_or_else(|| panic!("{key} is not a list"))
            .iter()
            .map(|n| {
                n.as_i64()
                    .unwrap_or_else(|| panic!("{key} holds a non-integer")) as i32
            })
            .collect()
    };
    list("tokens")
        .into_iter()
        .zip(list("token_frames"))
        .collect()
}

/// A golden tensor of any dtype, kept for the series compared row by row.
enum Loaded {
    F32(Tensor<f32>),
    F64(Tensor<f64>),
    I32(Tensor<i32>),
}

impl Loaded {
    fn rows(&self) -> usize {
        match self {
            Loaded::F32(t) => t.rows(),
            Loaded::F64(t) => t.rows(),
            Loaded::I32(t) => t.rows(),
        }
    }
}

/// The first index at which two arrays differ by their bits, and how many differ.
fn difference<T: Copy>(
    expected: &[T],
    got: &[T],
    bits: impl Fn(T) -> u64,
) -> Option<(usize, usize)> {
    if expected.len() != got.len() {
        return Some((expected.len().min(got.len()), usize::MAX));
    }
    let mut differing = (0..expected.len()).filter(|&i| bits(expected[i]) != bits(got[i]));
    let first = differing.next()?;
    Some((first, 1 + differing.count()))
}

/// The coordinates of flat index `index` in a row-major `shape`.
fn coordinates(shape: &[usize], mut index: usize) -> Vec<usize> {
    let mut coordinates = vec![0; shape.len()];
    for (axis, &size) in shape.iter().enumerate().rev() {
        if size > 0 {
            coordinates[axis] = index % size;
            index /= size;
        }
    }
    coordinates
}

/// Describes a difference between `expected` and `got` at `name`, if there is one.
fn describe<T: Copy + std::fmt::Debug>(
    name: &str,
    shape: &[usize],
    expected: &[T],
    got: &[T],
    bits: impl Fn(T) -> u64,
) -> Option<String> {
    let (first, count) = difference(expected, got, &bits)?;
    if count == usize::MAX {
        return Some(format!(
            "{name}: {} values expected (shape {shape:?}), {} computed",
            expected.len(),
            got.len()
        ));
    }
    Some(format!(
        "{name}: {count} of {} values differ; the first at {:?}: expected {:?} ({:#x}), got {:?} ({:#x})",
        expected.len(),
        coordinates(shape, first),
        expected[first],
        bits(expected[first]),
        got[first],
        bits(got[first]),
    ))
}

/// A probe that compares every value the golden set `set` holds with what the engine computes, as it computes it,
/// and keeps the decisions' choices. Series (the prediction network's states, the decisions) are compared row by
/// row: row `r` of `dec.h0` is step `r`'s value.
struct Check<'g> {
    set: &'g Set,
    /// The golden series, loaded at their first row.
    series: HashMap<String, Option<Loaded>>,
    /// How many rows of each series were computed.
    rows: HashMap<String, usize>,
    /// The first difference, in the order computed.
    first: Option<String>,
    /// The single-valued tensors compared.
    compared: BTreeSet<String>,
    /// Every point recorded.
    recorded: usize,
    /// Each decision's `[frame, token, duration index, duration]`.
    choices: Vec<[i32; 4]>,
}

impl<'g> Check<'g> {
    fn new(set: &'g Set) -> Check<'g> {
        Check {
            set,
            series: HashMap::new(),
            rows: HashMap::new(),
            first: None,
            compared: BTreeSet::new(),
            recorded: 0,
            choices: Vec::new(),
        }
    }

    /// The emitted tokens: the choices that are not the blank, as `(token, frame)`.
    fn tokens(&self) -> Vec<(i32, i32)> {
        self.choices
            .iter()
            .filter(|choice| choice[1] != BLANK)
            .map(|choice| (choice[1], choice[0]))
            .collect()
    }

    /// Notes `problem` if it is the first.
    fn note(&mut self, problem: Option<String>) {
        if self.first.is_none() {
            self.first = problem;
        }
    }

    /// Compares a single-valued point with the golden tensor `name`.
    fn single(&mut self, name: &str, value: Value<'_>) {
        if !self.set.has(name) || self.first.is_some() {
            return;
        }
        self.compared.insert(name.to_owned());
        let problem = match value {
            Value::F32(got) => {
                let t = self.set.f32(name);
                describe(name, &t.shape, &t.data, got, |v| u64::from(v.to_bits()))
            }
            Value::F64(got) => {
                let t = self.set.f64(name);
                describe(name, &t.shape, &t.data, got, f64::to_bits)
            }
            Value::I8(got) => {
                let t = self.set.i8(name);
                describe(name, &t.shape, &t.data, got, |v| u64::from(v as u8))
            }
            Value::I32(got) => {
                let t = self.set.i32(name);
                describe(name, &t.shape, &t.data, got, |v| u64::from(v as u32))
            }
            Value::U32(got) => {
                let t = self.set.u32(name);
                describe(name, &t.shape, &t.data, got, u64::from)
            }
        };
        self.note(problem);
    }

    /// Compares row `row` of the golden series `name`.
    fn row(&mut self, name: &str, row: usize, value: Value<'_>) {
        let seen = self.rows.entry(name.to_owned()).or_default();
        *seen = (*seen).max(row + 1);
        if self.first.is_some() {
            return;
        }
        let set = self.set;
        let loaded = self.series.entry(name.to_owned()).or_insert_with(|| {
            if !set.has(name) {
                return None;
            }
            Some(match value {
                Value::F32(_) => Loaded::F32(set.f32(name)),
                Value::F64(_) => Loaded::F64(set.f64(name)),
                Value::I32(_) => Loaded::I32(set.i32(name)),
                Value::I8(_) | Value::U32(_) => panic!("{name}: no series of this dtype"),
            })
        });
        let Some(loaded) = loaded else { return };
        let what = format!("{name} row {row}");
        let problem = if row >= loaded.rows() {
            Some(format!(
                "{what}: the reference engine has only {} rows",
                loaded.rows()
            ))
        } else {
            match (loaded, value) {
                (Loaded::F32(t), Value::F32(got)) => {
                    describe(&what, &t.shape[1..], t.row(row), got, |v| {
                        u64::from(v.to_bits())
                    })
                }
                (Loaded::F64(t), Value::F64(got)) => {
                    // A one-dimensional series (`trace.score`) has one value per row.
                    let expected = if t.shape.len() == 1 {
                        &t.data[row..=row]
                    } else {
                        t.row(row)
                    };
                    describe(&what, &t.shape[1..], expected, got, f64::to_bits)
                }
                (Loaded::I32(t), Value::I32(got)) => {
                    describe(&what, &t.shape[1..], t.row(row), got, |v| {
                        u64::from(v as u32)
                    })
                }
                _ => Some(format!("{what}: dtype differs from the golden data's")),
            }
        };
        self.note(problem);
    }

    /// After the recognition: every golden series must have had all its rows computed.
    fn finish(&mut self) {
        let mut short: Vec<String> = self
            .series
            .iter()
            .filter_map(|(name, loaded)| {
                let loaded = loaded.as_ref()?;
                let seen = self.rows.get(name).copied().unwrap_or(0);
                (seen < loaded.rows()).then(|| {
                    format!(
                        "{name}: {seen} rows computed, the reference engine has {}",
                        loaded.rows()
                    )
                })
            })
            .collect();
        short.sort();
        self.note(short.into_iter().next());
    }
}

impl Probe for Check<'_> {
    fn record(&mut self, point: Point, value: Value<'_>) {
        self.recorded += 1;
        if let (Point::Decision { .. }, Value::I32(choice)) = (point, value)
            && let Ok(choice) = <[i32; 4]>::try_from(choice)
        {
            self.choices.push(choice);
        }
        if let Some(name) = golden_name(point) {
            self.single(&name, value);
        } else if let Some(name) = series_name("dec.", point) {
            let row = match point {
                Point::Prediction { step, .. } => step,
                Point::Decision { index, .. } => index,
                _ => unreachable!("series_name names only the decoder's series"),
            };
            self.row(&name, row, value);
        }
    }
}

/// A probe that compares everything recorded with a reference recording, in order, naming the first difference.
struct Same<'r> {
    reference: &'r Recorder,
    at: usize,
    first: Option<String>,
}

impl<'r> Same<'r> {
    fn new(reference: &'r Recorder) -> Same<'r> {
        Same {
            reference,
            at: 0,
            first: None,
        }
    }

    /// The first difference, or a count that differs.
    fn verdict(&self) -> Option<String> {
        self.first.clone().or_else(|| {
            (self.at != self.reference.entries.len()).then(|| {
                format!(
                    "{} points recorded, {} in the reference",
                    self.at,
                    self.reference.entries.len()
                )
            })
        })
    }
}

impl Probe for Same<'_> {
    fn record(&mut self, point: Point, value: Value<'_>) {
        let at = self.at;
        self.at += 1;
        if self.first.is_some() {
            return;
        }
        let Some((expected_point, expected)) = self.reference.entries.get(at) else {
            self.first = Some(format!(
                "point {at} ({point:?}) is past the reference's end"
            ));
            return;
        };
        let what = format!("point {at} ({point:?})");
        self.first = if *expected_point != point {
            Some(format!("{what}: the reference has {expected_point:?} here"))
        } else {
            match (expected, value) {
                (Recorded::F32(e), Value::F32(g)) => {
                    describe(&what, &[e.len()], e, g, |v| u64::from(v.to_bits()))
                }
                (Recorded::F64(e), Value::F64(g)) => {
                    describe(&what, &[e.len()], e, g, f64::to_bits)
                }
                (Recorded::I8(e), Value::I8(g)) => {
                    describe(&what, &[e.len()], e, g, |v| u64::from(v as u8))
                }
                (Recorded::I32(e), Value::I32(g)) => {
                    describe(&what, &[e.len()], e, g, |v| u64::from(v as u32))
                }
                (Recorded::U32(e), Value::U32(g)) => describe(&what, &[e.len()], e, g, u64::from),
                _ => Some(format!("{what}: the dtype differs from the reference's")),
            }
        };
    }
}

/// The clips whose whole-clip run fits one call, with their samples, at `precision`.
fn whole_clips(golden: &Golden, precision: Precision) -> Vec<(String, Set)> {
    golden
        .clips(precision)
        .into_iter()
        .map(|clip| {
            let set = golden.clip(precision, &clip);
            (clip, set)
        })
        .filter(|(_, set)| {
            set.index()["n"]
                .as_u64()
                .is_some_and(|n| n as usize <= ONE_CALL)
        })
        .collect()
}

/// Recognises a whole clip and checks it against the reference engine: every golden value, the tokens and the words.
/// Returns the first problem, or `None`.
fn check_whole_clip(model: &Model, golden: &Golden, clip: &str, set: &Set) -> Option<String> {
    let samples = golden.audio(clip);
    let index = set.index();
    let mut check = Check::new(set);
    let words = model.recognise(&samples, 0, None, &Cancel::new(), &mut check);
    let words = match words {
        Ok(words) => words,
        Err(error) => return Some(format!("recognise failed: {error:?}")),
    };
    if index["digital_silence"] == true {
        // The reference engine ran its whole-clip pass on digital silence; the dictation path, and `recognise`, skip
        // it.
        if check.recorded != 0 {
            return Some(format!(
                "{} points recorded for digital silence",
                check.recorded
            ));
        }
        return (!words.is_empty()).then(|| format!("digital silence gave words: {words:?}"));
    }
    check.finish();
    if let Some(first) = check.first {
        return Some(format!("first difference: {first}"));
    }
    for name in ["features", "encoder_out", "dec.proj"] {
        if set.has(name) && !check.compared.contains(name) {
            return Some(format!("{name} was never recorded"));
        }
    }
    let expected_tokens = golden_tokens(index);
    if check.tokens() != expected_tokens {
        return Some(format!(
            "tokens: expected {expected_tokens:?}, got {:?}",
            check.tokens()
        ));
    }
    let expected = golden_words(&index["words"]);
    (words != expected).then(|| format!("words: expected {expected:?}, got {words:?}"))
}

/// Every clip that fits one call, at both precisions: the reference engine's every value, tokens and words. `silence`
/// runs nothing (no point recorded) and gives no words; `tiny_20ms` is padded to 480 samples (its golden
/// `samples_in` and features are of the padded clip) and gives none; `quiet_noise` runs and gives none.
#[test]
fn every_clip_gives_the_reference_engines_tokens_and_words() {
    let test = "every_clip_gives_the_reference_engines_tokens_and_words";
    let Some(golden) = Golden::open(test) else {
        return;
    };
    let mut problems = Vec::new();
    for precision in support::precisions() {
        let Some(model) = support::model(test, Tier::best(), precision) else {
            return;
        };
        for (clip, set) in whole_clips(&golden, precision) {
            let n = set.index()["samples_in_file"].as_u64().unwrap_or(u64::MAX) as usize;
            if !runs_in_this_build(n) {
                skipped(test, &format!("{clip} at {precision:?}"));
                continue;
            }
            if let Some(problem) = check_whole_clip(model, &golden, &clip, &set) {
                problems.push(format!("{clip} at {precision:?}: {problem}"));
            }
        }
    }
    assert!(
        problems.is_empty(),
        "{} clips differ:\n{}",
        problems.len(),
        problems.join("\n")
    );
}

/// The windows `sorello_chunk`'s dictation path cuts a clip's WAV into: each window's start and samples.
fn windows_of(samples: &[f32]) -> Vec<(usize, Vec<f32>)> {
    let mut windows = Vec::new();
    let mut keep = |chunk: &sorello_chunk::Chunk| -> Result<Vec<HeardWord>, Infallible> {
        windows.push((chunk.start(), chunk.samples().to_vec()));
        Ok(Vec::new())
    };
    let transcription = match Transcription::recording().append(samples, &mut keep) {
        Ok(transcription) => transcription,
        Err(never) => match never {},
    };
    match transcription.finish(&mut keep) {
        Ok(_) => {}
        Err(never) => match never {},
    }
    windows
}

/// The windows of a clip's dictation path, as the reference engine cut them: `(start, len, set)`, the set absent for a
/// window of digital silence (which the reference engine skipped).
fn golden_windows(golden: &Golden, clip: &str) -> Vec<(usize, usize, Option<Set>)> {
    let index = golden.clip(Precision::I8x2, clip).index().clone();
    index["chunks"]
        .as_array()
        .unwrap_or_else(|| panic!("{clip}: no chunks"))
        .iter()
        .map(|chunk| {
            let start = chunk["start"]
                .as_u64()
                .unwrap_or_else(|| panic!("{clip}: a chunk has no start"));
            let len = chunk["len"]
                .as_u64()
                .unwrap_or_else(|| panic!("{clip}: a chunk has no len"));
            let k = chunk["index"]
                .as_u64()
                .unwrap_or_else(|| panic!("{clip}: a chunk has no index"));
            let set = (chunk["skipped_digital_silence"] != true)
                .then(|| golden.chunk(Precision::I8x2, clip, k as usize));
            (start as usize, len as usize, set)
        })
        .collect()
}

/// The samples of window `set`: its `samples_in` without the padding to 480, which `recognise` adds itself.
fn window_samples(set: &Set, len: usize) -> Vec<f32> {
    let samples = set.f32("samples_in").data;
    assert!(
        samples.len() >= len,
        "samples_in is shorter than the window"
    );
    assert!(
        samples[len..].iter().all(|&s| s.to_bits() == 0),
        "samples_in past the window's length is not the +0 padding"
    );
    samples[..len].to_vec()
}

/// `sorello_chunk::Transcription::recording()`, fed each clip's WAV, cuts the windows the reference engine cut: the
/// same starts, lengths and every sample's bits. A difference here is the chunker's, not the engine's.
#[test]
fn the_dictation_path_cuts_the_reference_engines_windows() {
    let Some(golden) = Golden::open("the_dictation_path_cuts_the_reference_engines_windows") else {
        return;
    };
    let mut problems = Vec::new();
    for clip in golden.clips(Precision::I8x2) {
        let ours = windows_of(&golden.audio(&clip));
        let theirs = golden_windows(&golden, &clip);
        let ours_at: Vec<(usize, usize)> = ours.iter().map(|(s, w)| (*s, w.len())).collect();
        let theirs_at: Vec<(usize, usize)> = theirs.iter().map(|(s, l, _)| (*s, *l)).collect();
        if ours_at != theirs_at {
            problems.push(format!(
                "{clip}: windows (start, len) {ours_at:?}, the reference engine's {theirs_at:?}"
            ));
            continue;
        }
        for ((start, samples), (_, len, set)) in ours.iter().zip(&theirs) {
            let expected = match set {
                Some(set) => window_samples(set, *len),
                None => vec![0.0; *len],
            };
            if let Some(problem) = describe(
                &format!("{clip} window at {start}"),
                &[*len],
                &expected,
                samples,
                |v| u64::from(v.to_bits()),
            ) {
                problems.push(problem);
            }
        }
    }
    assert!(
        problems.is_empty(),
        "the chunker differs:\n{}",
        problems.join("\n")
    );
}

/// Every 15 s window of every clip's dictation path, at both precisions: `recognise` of the window's samples at its
/// start gives the window's words, and (at `I8x2`, which dumped them) every value the window's set holds. A window
/// of digital silence runs nothing and gives no words.
#[test]
fn every_window_gives_the_reference_engines_words() {
    let test = "every_window_gives_the_reference_engines_words";
    let Some(golden) = Golden::open(test) else {
        return;
    };
    let mut problems = Vec::new();
    for precision in support::precisions() {
        let Some(model) = support::model(test, Tier::best(), precision) else {
            return;
        };
        for clip in golden.clips(precision) {
            let index = golden.clip(precision, &clip).index().clone();
            let chunks = index["chunks"].as_array().cloned().unwrap_or_default();
            for ((start, len, set), chunk) in
                golden_windows(&golden, &clip).into_iter().zip(&chunks)
            {
                let what = format!("{clip} window at {start} at {precision:?}");
                if !runs_in_this_build(len) {
                    skipped(test, &what);
                    continue;
                }
                let samples = match &set {
                    Some(set) => window_samples(set, len),
                    None => vec![0.0; len],
                };
                let expected = golden_words(&chunk["words"]);
                // Only the canonical run dumped each window's values; the other has its words.
                let compare = set.as_ref().filter(|_| precision == Precision::I8x2);
                let result = match compare {
                    Some(set) => {
                        let mut check = Check::new(set);
                        let words =
                            model.recognise(&samples, start, None, &Cancel::new(), &mut check);
                        check.finish();
                        if let Some(first) = check.first {
                            problems.push(format!("{what}: first difference: {first}"));
                            continue;
                        }
                        words
                    }
                    None => {
                        let mut recorder = Recorder::default();
                        let words =
                            model.recognise(&samples, start, None, &Cancel::new(), &mut recorder);
                        if set.is_none() && !recorder.entries.is_empty() {
                            problems.push(format!("{what}: digital silence recorded points"));
                        }
                        words
                    }
                };
                match result {
                    Ok(words) if words == expected => {}
                    Ok(words) => problems.push(format!(
                        "{what}: words: expected {expected:?}, got {words:?}"
                    )),
                    Err(error) => problems.push(format!("{what}: recognise failed: {error:?}")),
                }
            }
        }
    }
    assert!(
        problems.is_empty(),
        "{} windows differ:\n{}",
        problems.len(),
        problems.join("\n")
    );
}

/// The biased decode of `bias_names` (part 3, 13C) through `recognise`: the dictionary `Zorvek` (2.0) and
/// `Quillamore Station` (1.0), validated with the model's tokenizer, gives the reference engine's biased values, tokens
/// and words.
#[test]
fn a_dictionary_biases_the_words_as_the_reference_engines() {
    let test = "a_dictionary_biases_the_words_as_the_reference_engines";
    let Some(golden) = Golden::open(test) else {
        return;
    };
    let Some(model) = support::model(test, Tier::best(), Precision::I8x2) else {
        return;
    };
    let set = golden.biased();
    let index = set.index();
    let entries: Vec<Entry> = index["entries"]
        .as_array()
        .unwrap_or_else(|| panic!("no entries"))
        .iter()
        .map(|entry| {
            let text = entry[0]
                .as_str()
                .unwrap_or_else(|| panic!("an entry has no text"));
            let strength = entry[1]
                .as_f64()
                .unwrap_or_else(|| panic!("an entry has no strength"))
                as f32;
            Entry::validate(text, strength, model.tokenizer())
                .unwrap_or_else(|error| panic!("{text} is refused: {error:?}"))
        })
        .collect();
    let prepared = PreparedDictionary::new(&entries, model.tokenizer());
    let graph = prepared
        .graph()
        .unwrap_or_else(|| panic!("the entries make no graph"));
    let samples = golden.audio("bias_names");
    if !runs_in_this_build(samples.len()) {
        return skipped(test, "bias_names");
    }
    let mut check = Check::new(&set);
    let words = model
        .recognise(&samples, 0, Some(graph), &Cancel::new(), &mut check)
        .unwrap_or_else(|error| panic!("recognise failed: {error:?}"));
    check.finish();
    if let Some(first) = &check.first {
        panic!("first difference: {first}");
    }
    assert!(
        check.compared.contains("dec.proj"),
        "the projection was never recorded"
    );
    assert_eq!(check.tokens(), golden_tokens(index), "tokens");
    assert_eq!(words, golden_words(&index["words"]), "words");
}

/// Everything `recognise` records on `clip` with `model`.
fn record(model: &Model, samples: &[f32]) -> Recorder {
    let mut recorder = Recorder::default();
    model
        .recognise(samples, 0, None, &Cancel::new(), &mut recorder)
        .unwrap_or_else(|error| panic!("recognise failed: {error:?}"));
    recorder
}

/// Thread counts 1, 3 and 6 give identical values at every point, on `short` and `dictation_commands`
/// (`T mod 6 = 1`), at both precisions.
#[test]
fn the_thread_count_changes_nothing() {
    let test = "the_thread_count_changes_nothing";
    let Some(golden) = Golden::open(test) else {
        return;
    };
    for precision in support::precisions() {
        // Loaded once for both clips, and freed when the precision is done.
        let mut models = Vec::new();
        for threads in [1, 3, 6] {
            let Some(model) = support::model_with(test, Tier::best(), precision, threads) else {
                return;
            };
            models.push((threads, model));
        }
        for clip in ["short", "dictation_commands"] {
            let samples = golden.audio(clip);
            if !runs_in_this_build(samples.len()) {
                skipped(test, &format!("{clip} at {precision:?}"));
                continue;
            }
            let reference = record(&models[0].1, &samples);
            for (threads, model) in &models[1..] {
                let mut same = Same::new(&reference);
                model
                    .recognise(&samples, 0, None, &Cancel::new(), &mut same)
                    .unwrap_or_else(|error| panic!("recognise failed: {error:?}"));
                if let Some(problem) = same.verdict() {
                    panic!("{clip} at {precision:?}, {threads} threads against 1: {problem}");
                }
            }
        }
    }
}

/// Every tier gives the scalar reference's values at every point, the encoder output and the tokens among them, on
/// `short` at both precisions. Release builds only: the scalar encoder unoptimised takes minutes.
#[test]
fn every_tier_gives_the_scalar_references_values() {
    let test = "every_tier_gives_the_scalar_references_values";
    if cfg!(debug_assertions) {
        return skipped(test, "the whole test");
    }
    let Some(golden) = Golden::open(test) else {
        return;
    };
    let samples = golden.audio("short");
    for precision in support::precisions() {
        let Some(scalar) = support::model(test, Tier::SCALAR, precision) else {
            return;
        };
        let reference = record(scalar, &samples);
        assert!(
            reference
                .entries
                .iter()
                .any(|(point, _)| *point == Point::EncoderOut),
            "the encoder output was never recorded"
        );
        for tier in Tier::available()
            .into_iter()
            .filter(|&tier| tier != Tier::SCALAR)
        {
            let Some(model) = support::model(test, tier, precision) else {
                return;
            };
            let mut same = Same::new(&reference);
            model
                .recognise(&samples, 0, None, &Cancel::new(), &mut same)
                .unwrap_or_else(|error| panic!("recognise failed: {error:?}"));
            if let Some(problem) = same.verdict() {
                panic!(
                    "short at {precision:?}, tier {} against scalar: {problem}",
                    tier.name()
                );
            }
        }
    }
}

/// What `recognise` refuses, before running anything: a NaN or infinite sample (even among zeros), more than
/// 240 000 samples, and a cancelled flag. Nothing is recorded for any of them.
#[test]
fn recognise_refuses_bad_audio_and_a_cancelled_flag() {
    let test = "recognise_refuses_bad_audio_and_a_cancelled_flag";
    let Some(model) = support::model(test, Tier::best(), Precision::I8x1) else {
        return;
    };
    let refuse = |samples: &[f32], cancel: &Cancel| {
        let mut recorder = Recorder::default();
        let result = model.recognise(samples, 0, None, cancel, &mut recorder);
        assert!(
            recorder.entries.is_empty(),
            "a refused recognition recorded points"
        );
        result.err()
    };
    let speech = |n: usize| vec![0.25_f32; n];
    let mut nan = speech(16_000);
    nan[8_000] = f32::NAN;
    assert_eq!(
        refuse(&nan, &Cancel::new()),
        Some(RecogniseError::Failed(Failure::NonFiniteAudio))
    );
    let mut infinite = vec![0.0_f32; 16_000];
    infinite[0] = f32::INFINITY;
    assert_eq!(
        refuse(&infinite, &Cancel::new()),
        Some(RecogniseError::Failed(Failure::NonFiniteAudio)),
        "an infinity among zeros is not silence"
    );
    assert_eq!(
        refuse(&speech(240_001), &Cancel::new()),
        Some(RecogniseError::Failed(Failure::AudioTooLong))
    );
    let cancelled = Cancel::new();
    cancelled.cancel();
    assert_eq!(
        refuse(&speech(16_000), &cancelled),
        Some(RecogniseError::Cancelled)
    );
}

/// Silence runs nothing and gives no words: samples all `+0`, all `-0`, a mix, and none at all.
#[test]
fn digital_silence_gives_no_words_without_running_the_model() {
    let test = "digital_silence_gives_no_words_without_running_the_model";
    let Some(model) = support::model(test, Tier::best(), Precision::I8x1) else {
        return;
    };
    let mixed: Vec<f32> = (0..48_000)
        .map(|i| if i % 3 == 0 { -0.0 } else { 0.0 })
        .collect();
    for (what, samples) in [
        ("+0", vec![0.0_f32; 48_000]),
        ("-0", vec![-0.0_f32; 48_000]),
        ("mixed zeros", mixed),
        ("no samples", Vec::new()),
        ("fewer than 480 zeros", vec![0.0_f32; 100]),
    ] {
        let mut recorder = Recorder::default();
        let words = model.recognise(&samples, 160_000, None, &Cancel::new(), &mut recorder);
        assert_eq!(words, Ok(Vec::new()), "{what}");
        assert!(recorder.entries.is_empty(), "{what}: the model ran");
    }
    // `NoProbe` is what dictation passes; it changes nothing.
    assert_eq!(
        model.recognise(&[0.0; 10], 0, None, &Cancel::new(), &mut NoProbe),
        Ok(Vec::new())
    );
}
