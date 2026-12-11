//! The dictation path end to end: `Engine` and `Stream` over the real model, from a clip's WAV appended in uneven
//! pieces to the text the reply carries, against the reference engine's text on every golden clip at both precisions;
//! with a dictionary; and with one dictation dropped while another runs.

mod support;

use std::sync::Arc;
use std::sync::mpsc;
use std::time::Duration;

use sorello_chunk::{Chunk, HeardWord, Transcription};
use sorello_dictionary::{BiasGraph, DictionarySnapshot, Entry, Tokenizer};
use sorello_engine::{
    Cancel, Engine, Model, Precision, Recognise, RecogniseError, Tier, TranscribeError,
};
use support::golden::Golden;

/// How long a test waits for a reply. A clip takes well under a second per window with NEON; this bounds a hung
/// engine, not a slow one.
const PATIENCE: Duration = Duration::from_secs(600);

/// The uneven pieces audio is appended in, repeated until the clip is used up: pieces of one sample, pieces that
/// end inside a 10 ms frame, and pieces longer than a second.
const PIECES: [usize; 6] = [1, 159, 1600, 16_000, 7, 48_000];

/// A model the tests share, lent to an engine as its recogniser.
struct Lent(&'static Model);

impl Recognise for Lent {
    fn chunk_words(
        &self,
        chunk: &Chunk,
        graph: Option<&BiasGraph>,
        cancel: &Cancel,
    ) -> Result<Vec<HeardWord>, RecogniseError> {
        self.0.chunk_words(chunk, graph, cancel)
    }

    fn tokenizer(&self) -> &Arc<Tokenizer> {
        self.0.tokenizer()
    }
}

/// An engine whose loader lends it `model`. A panic in the model needs no handler here: the stream being
/// recognised is answered with a failure (ruling E21), which fails the test that opened it.
fn engine(model: &'static Model) -> Engine {
    Engine::start(
        move || Ok(Box::new(Lent(model)) as Box<dyn Recognise>),
        |_| {},
        || {},
    )
    .unwrap_or_else(|error| panic!("the model thread did not start: {error}"))
}

/// Appends `samples` to `stream` in the uneven [`PIECES`].
fn append_unevenly(stream: &mut sorello_engine::Stream, samples: &[f32]) {
    let mut rest = samples;
    for &size in PIECES.iter().cycle() {
        if rest.is_empty() {
            break;
        }
        let (piece, after) = rest.split_at(size.min(rest.len()));
        stream.append(piece);
        rest = after;
    }
}

/// One dictation of `samples` with `dictionary`: opened, appended unevenly, finished, and its reply awaited.
fn dictate(
    engine: &Engine,
    dictionary: DictionarySnapshot,
    samples: &[f32],
) -> Result<String, TranscribeError> {
    let (sender, replies) = mpsc::channel();
    let mut stream = engine.open(dictionary, move |reply| {
        let _ = sender.send(reply);
    });
    append_unevenly(&mut stream, samples);
    stream.finish();
    let reply = replies
        .recv_timeout(PATIENCE)
        .unwrap_or_else(|error| panic!("no reply: {error}"));
    drop(stream);
    reply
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

/// The text `sorello_chunk` makes of a clip when each window's words are the reference engine's: the clip's WAV through
/// `Transcription::recording()`, whose recogniser answers each window with the golden words of the window at the
/// same start and length. `Err` names a window the reference engine did not cut.
fn joined_golden_words(
    golden: &Golden,
    precision: Precision,
    clip: &str,
) -> Result<String, String> {
    let index = golden.clip(precision, clip).index().clone();
    let windows: Vec<(usize, usize, Vec<HeardWord>)> = index["chunks"]
        .as_array()
        .unwrap_or_else(|| panic!("{clip}: no chunks"))
        .iter()
        .map(|chunk| {
            let at = |key: &str| {
                chunk[key]
                    .as_u64()
                    .unwrap_or_else(|| panic!("{clip}: a chunk has no {key}"))
                    as usize
            };
            (at("start"), at("len"), golden_words(&chunk["words"]))
        })
        .collect();
    let mut recognise = |chunk: &Chunk| -> Result<Vec<HeardWord>, String> {
        windows
            .iter()
            .find(|(start, len, _)| *start == chunk.start() && *len == chunk.samples().len())
            .map(|(_, _, words)| words.clone())
            .ok_or_else(|| {
                format!(
                    "the reference engine cut no window at {} of {} samples",
                    chunk.start(),
                    chunk.samples().len()
                )
            })
    };
    Transcription::recording()
        .append(&golden.audio(clip), &mut recognise)?
        .finish(&mut recognise)
}

/// The text a dictation of `clip` must give at `precision`: the reference engine's text before its tidy
/// (`chunked_text_before_tidy`, ruling E3), which is also what `sorello_chunk` joins from the reference engine's window
/// words (checked by `joining_the_reference_engines_words_gives_its_text`).
fn expected_text(golden: &Golden, precision: Precision, clip: &str) -> String {
    golden.clip(precision, clip).index()["chunked_text_before_tidy"]
        .as_str()
        .unwrap_or_else(|| panic!("{clip}: no chunked_text_before_tidy"))
        .to_owned()
}

/// The premise of the dictation tests, without the model: joining the reference engine's per-window words with
/// `sorello_chunk` over the windows it cuts gives the reference engine's text before its tidy, on every clip at both
/// precisions. A difference here is the joiner's (or ruling E3's), not the engine's.
#[test]
fn joining_the_reference_engines_words_gives_its_text() {
    let Some(golden) = Golden::open("joining_the_reference_engines_words_gives_its_text") else {
        return;
    };
    let mut problems = Vec::new();
    for precision in support::precisions() {
        for clip in golden.clips(precision) {
            let expected = expected_text(&golden, precision, &clip);
            match joined_golden_words(&golden, precision, &clip) {
                Ok(text) if text == expected => {}
                Ok(text) => problems.push(format!(
                    "{clip} at {precision:?}: joined {text:?}, the reference engine's {expected:?}"
                )),
                Err(problem) => problems.push(format!("{clip} at {precision:?}: {problem}")),
            }
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

/// Every clip, both precisions: a dictation through `Engine` and `Stream`, appended in uneven pieces, with no
/// dictionary, replies with the reference engine's text before its tidy.
#[test]
fn every_clip_dictates_the_reference_engines_text() {
    let test = "every_clip_dictates_the_reference_engines_text";
    let Some(golden) = Golden::open(test) else {
        return;
    };
    let mut problems = Vec::new();
    for precision in support::precisions() {
        let Some(model) = support::model(test, Tier::best(), precision) else {
            return;
        };
        let engine = engine(model);
        for clip in golden.clips(precision) {
            let expected = expected_text(&golden, precision, &clip);
            match dictate(&engine, DictionarySnapshot::empty(), &golden.audio(&clip)) {
                Ok(text) if text == expected => {}
                Ok(text) => problems.push(format!(
                    "{clip} at {precision:?}: {text:?}, the reference engine's {expected:?}"
                )),
                Err(error) => problems.push(format!("{clip} at {precision:?}: {error:?}")),
            }
        }
    }
    assert!(
        problems.is_empty(),
        "{} dictations differ:\n{}",
        problems.len(),
        problems.join("\n")
    );
}

/// A dictation of `bias_names` with the invented dictionary `Zorvek` (2.0) and `Quillamore Station` (1.0),
/// validated with the model's tokenizer, spells both names as the dictionary does, at both precisions.
#[test]
fn a_dictionary_spells_the_names_it_holds() {
    let test = "a_dictionary_spells_the_names_it_holds";
    let Some(golden) = Golden::open(test) else {
        return;
    };
    for precision in support::precisions() {
        let Some(model) = support::model(test, Tier::best(), precision) else {
            return;
        };
        let entries = [("Zorvek", 2.0), ("Quillamore Station", 1.0)]
            .into_iter()
            .map(|(text, strength)| {
                Entry::validate(text, strength, model.tokenizer())
                    .unwrap_or_else(|error| panic!("{text} is refused: {error:?}"))
            })
            .collect();
        let text = dictate(
            &engine(model),
            DictionarySnapshot::new(1, entries, None),
            &golden.audio("bias_names"),
        );
        assert_eq!(
            text,
            Ok(
                "Take the shuttle to Quillamore Station and ask for Zorvek at the front desk."
                    .to_owned()
            ),
            "at {precision:?}"
        );
    }
}

/// A dictation dropped part-way, after a whole window of its audio, replies `Cancelled`; a second dictation opened
/// before the first was dropped, and fed while the first's window is being recognised, is unaffected.
#[test]
fn a_dropped_dictation_is_cancelled_and_leaves_another_alone() {
    let test = "a_dropped_dictation_is_cancelled_and_leaves_another_alone";
    let Some(golden) = Golden::open(test) else {
        return;
    };
    let Some(model) = support::model(test, Tier::best(), Precision::I8x1) else {
        return;
    };
    let engine = engine(model);
    let (first_sender, first_reply) = mpsc::channel();
    let mut first = engine.open(DictionarySnapshot::empty(), move |reply| {
        let _ = first_sender.send(reply);
    });
    let (second_sender, second_reply) = mpsc::channel();
    let mut second = engine.open(DictionarySnapshot::empty(), move |reply| {
        let _ = second_sender.send(reply);
    });
    // 16 s of the long clip completes its first 15 s window, which the model thread starts recognising.
    let long = golden.audio("long_passage");
    append_unevenly(&mut first, &long[..256_000]);
    append_unevenly(&mut second, &golden.audio("short"));
    drop(first);
    second.finish();
    assert_eq!(
        first_reply.recv_timeout(PATIENCE),
        Ok(Err(TranscribeError::Cancelled))
    );
    assert_eq!(
        second_reply.recv_timeout(PATIENCE),
        Ok(Ok(expected_text(&golden, Precision::I8x1, "short")))
    );
    assert!(
        first_reply.try_recv().is_err(),
        "the dropped dictation replied twice"
    );
}

/// Streams take turns a chunk at a time (ruling E20): a long recording appended in one call and finished, whose
/// windows are all waiting, does not hold up a short dictation opened behind it. The short one replies first, and
/// each stream's text is what its clip gives alone.
#[test]
fn a_long_recording_does_not_hold_up_a_dictation_behind_it() {
    let test = "a_long_recording_does_not_hold_up_a_dictation_behind_it";
    let Some(golden) = Golden::open(test) else {
        return;
    };
    let Some(model) = support::model(test, Tier::best(), Precision::I8x1) else {
        return;
    };
    let engine = engine(model);
    let (sender, replies) = mpsc::channel();
    let long_sender = sender.clone();
    let mut long = engine.open(DictionarySnapshot::empty(), move |reply| {
        let _ = long_sender.send(("long_passage", reply));
    });
    // Four windows' worth in one call, then the end: everything the long stream needs is queued at once.
    long.append(&golden.audio("long_passage"));
    long.finish();
    let mut short = engine.open(DictionarySnapshot::empty(), move |reply| {
        let _ = sender.send(("short", reply));
    });
    append_unevenly(&mut short, &golden.audio("short"));
    short.finish();
    let first = replies
        .recv_timeout(PATIENCE)
        .unwrap_or_else(|error| panic!("no reply: {error}"));
    let second = replies
        .recv_timeout(PATIENCE)
        .unwrap_or_else(|error| panic!("no reply: {error}"));
    assert_eq!(
        first.0, "short",
        "the short dictation waited for the long recording"
    );
    assert_eq!(
        first.1,
        Ok(expected_text(&golden, Precision::I8x1, "short"))
    );
    assert_eq!(second.0, "long_passage");
    assert_eq!(
        second.1,
        Ok(expected_text(&golden, Precision::I8x1, "long_passage"))
    );
    drop((long, short));
}
