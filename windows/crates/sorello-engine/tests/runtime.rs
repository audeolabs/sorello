//! The engine dictation uses, without the model: its threading, preparation and reply rules, driven through the
//! public interface with fake recognisers and loaders. Waits that force an order use channels and barriers; the
//! only timeouts are watchdogs, so a broken rule fails a test instead of hanging it.

use std::cell::Cell;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Barrier};
use std::thread::{self, ThreadId};
use std::time::Duration;

use sorello_chunk::{CHUNK_OVERLAP_SAMPLES, CHUNK_SAMPLES, Chunk, HeardWord, Transcription};
use sorello_dictionary::{
    BiasGraph, BiasState, DictionarySnapshot, Entry, PreparedDictionary, Tokenizer,
};
use sorello_engine::{
    Cancel, Engine, Failure, PrepareFailure, Readiness, Recognise, RecogniseError, Stream,
    TranscribeError,
};

/// How long any wait may take before the test fails. Watchdogs turn a broken rule (a reply never sent, a thread that
/// never ends, a call that waits for the model) into a failure instead of a hung test run; they never order anything.
/// Each step they guard takes milliseconds alone, but on an Apple-silicon Mac with other builds running the slowest
/// whole run of this file took 16.1 s, so the bound is generous on purpose: shortening it would make a busy machine
/// fail tests that have no bug, and a real hang fails just the same at 30 s.
const WATCHDOG: Duration = Duration::from_secs(30);

/// One second of audio.
const SECOND: usize = 16_000;

/// How far one chunk's start is from the next's.
const STRIDE: usize = CHUNK_SAMPLES - CHUNK_OVERLAP_SAMPLES;

/// The invented words the fake hears, one per chunk, chosen by the chunk's place in the recording.
const WORDS: [&str; 6] = ["zorvek", "amber", "basil", "cedar", "delta", "ember"];

/// A vocabulary of single letters, so invented entries validate and encode without `<unk>`.
fn tokenizer() -> Arc<Tokenizer> {
    let mut pieces = vec!["<unk>".to_owned(), "\u{2581}".to_owned()];
    pieces.extend(('a'..='z').chain('A'..='Z').map(String::from));
    Arc::new(Tokenizer::from_pieces(&pieces).expect("a small vocabulary"))
}

/// What the fake hears in `chunk`: one word, in the middle of the chunk, where no other chunk heard anything, so
/// that every chunk's word survives the seams (a word at a chunk's very start lies in the previous chunk's overlap,
/// where the joining rule gives it to the previous chunk, which heard nothing there).
fn heard(chunk: &Chunk) -> Vec<HeardWord> {
    vec![HeardWord {
        text: WORDS[(chunk.start() / STRIDE) % WORDS.len()].to_owned(),
        start: chunk.start() + chunk.samples().len() / 2,
    }]
}

/// `samples` samples of invented, speech-like noise: bursts of varying loudness, never silent for long.
fn speech(samples: usize, seed: u32) -> Vec<f32> {
    let mut state = seed.wrapping_mul(2_654_435_761).wrapping_add(1);
    (0..samples)
        .map(|i| {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let noise = (state >> 8) as f32 / (1 << 24) as f32 - 0.5;
            let envelope = 0.2 + 0.4 * ((i / 1600) % 4) as f32 / 3.0;
            noise * envelope
        })
        .collect()
}

/// A snapshot with the given entries, made with the fake's vocabulary.
fn snapshot(revision: u64, entries: &[(&str, f32)]) -> DictionarySnapshot {
    let tokenizer = tokenizer();
    let entries = entries
        .iter()
        .map(|(text, strength)| {
            Entry::validate(text, *strength, &tokenizer).expect("a valid entry")
        })
        .collect();
    DictionarySnapshot::new(revision, entries, None)
}

/// The text the chunker gives for `audio` with the fake's words, with `dictionary`'s casing (what the engine must
/// answer), and how many chunks it made. `sorello_chunk` is the oracle for joining.
fn oracle(audio: &[f32], dictionary: &DictionarySnapshot) -> (String, usize) {
    let mut chunks = 0;
    let mut recognise = |chunk: &Chunk| {
        chunks += 1;
        Ok::<_, ()>(heard(chunk))
    };
    let transcription = Transcription::recording()
        .append(audio, &mut recognise)
        .expect("the oracle never fails");
    let text = transcription
        .finish(&mut recognise)
        .expect("the oracle never fails");
    let text = PreparedDictionary::new(dictionary.entries(), &tokenizer()).restore_casing(&text);
    (text, chunks)
}

/// The text the engine must answer for `audio` (see [`oracle`]).
fn expected(audio: &[f32], dictionary: &DictionarySnapshot) -> String {
    oracle(audio, dictionary).0
}

/// Identifies a bias graph by the bonus its first step earns: every phrase starts with the word boundary, and the
/// bonus there grows with the strongest entry's strength. `None` for no graph.
fn fingerprint(graph: Option<&BiasGraph>) -> Option<f32> {
    let boundary = tokenizer().encode("")[0];
    graph.map(|graph| graph.step(BiasState::ROOT, boundary).bonus)
}

/// What a fake recogniser reports.
#[derive(Debug, PartialEq)]
enum Event {
    /// A chunk recognition started: the chunk's start, and the graph it was given.
    Entered { start: usize, graph: Option<f32> },
    /// A gated recognition was released: whether its cancellation flag was set by then.
    Released { cancelled: bool },
}

/// How a loaded fake behaves.
#[derive(Default)]
struct Behaviour {
    /// When given, every recognition waits for one message (or for the sender to go) before answering, and then
    /// fails with `Cancelled` if its flag is set, unless `ignores_cancel`.
    gate: Option<Receiver<()>>,
    /// Never fails with `Cancelled`, as a recogniser that checks its flag too rarely would not.
    ignores_cancel: bool,
    /// The recognition, counted from 0 for this recogniser, that fails.
    fail_at: Option<usize>,
    /// The recognition, counted from 0 for this recogniser, that panics.
    panic_at: Option<usize>,
    /// Held by the fake and so dropped with it: its receiver disconnects when the engine lets go of the fake.
    _dropped_with: Option<Sender<()>>,
}

/// A recogniser that hears [`heard`] in each chunk and reports what it was given.
struct Fake {
    tokenizer: Arc<Tokenizer>,
    behaviour: Behaviour,
    calls: Cell<usize>,
    events: Sender<Event>,
    /// Dropped with the fake: the test sees it go when the engine's thread lets go of it.
    _alive: Sender<()>,
}

impl Recognise for Fake {
    fn chunk_words(
        &self,
        chunk: &Chunk,
        graph: Option<&BiasGraph>,
        cancel: &Cancel,
    ) -> Result<Vec<HeardWord>, RecogniseError> {
        let call = self.calls.get();
        self.calls.set(call + 1);
        let _ = self.events.send(Event::Entered {
            start: chunk.start(),
            graph: fingerprint(graph),
        });
        if let Some(gate) = &self.behaviour.gate {
            let _ = gate.recv();
            let cancelled = cancel.is_cancelled();
            let _ = self.events.send(Event::Released { cancelled });
            if cancelled && !self.behaviour.ignores_cancel {
                return Err(RecogniseError::Cancelled);
            }
        }
        if self.behaviour.fail_at == Some(call) {
            return Err(RecogniseError::Failed(Failure::NonFiniteAudio));
        }
        if self.behaviour.panic_at == Some(call) {
            panic!("the fake recogniser panics, as its test asks");
        }
        Ok(heard(chunk))
    }

    fn tokenizer(&self) -> &Arc<Tokenizer> {
        &self.tokenizer
    }
}

/// What one loader call returns: a fake that behaves so, or a failure.
type Outcome = Result<Behaviour, PrepareFailure>;

/// What a reply was called with, by which stream, on which thread.
type Answer = (&'static str, Result<String, TranscribeError>, ThreadId);

/// An engine with a fake loader, and everything the test watches.
struct Harness {
    engine: Option<Engine>,
    /// The loader takes one outcome per call, waiting for it, so the test decides when each attempt ends.
    outcomes: Sender<Outcome>,
    /// One message per loader call, sent as the call starts.
    loads: Receiver<()>,
    readiness: Receiver<(Readiness, ThreadId)>,
    events: Receiver<Event>,
    answers: (Sender<Answer>, Receiver<Answer>),
    /// One message per recogniser panic the engine reports, with the thread it reported it on.
    panics: Receiver<ThreadId>,
    /// Disconnects once the loader and every fake are dropped.
    alive: Receiver<()>,
}

impl Harness {
    fn new() -> Harness {
        let (outcomes, outcome_inbox) = mpsc::channel::<Outcome>();
        let (load_tx, loads) = mpsc::channel();
        let (readiness_tx, readiness) = mpsc::channel();
        let (events_tx, events) = mpsc::channel();
        let (alive_tx, alive) = mpsc::channel();
        let (panics_tx, panics) = mpsc::channel();
        let engine = Engine::start(
            move || {
                let _ = load_tx.send(());
                let behaviour = outcome_inbox
                    .recv_timeout(WATCHDOG)
                    .expect("the test gives every load an outcome")?;
                Ok(Box::new(Fake {
                    tokenizer: tokenizer(),
                    behaviour,
                    calls: Cell::new(0),
                    events: events_tx.clone(),
                    _alive: alive_tx.clone(),
                }) as Box<dyn Recognise>)
            },
            move |readiness| {
                let _ = readiness_tx.send((readiness, thread::current().id()));
            },
            move || {
                let _ = panics_tx.send(thread::current().id());
            },
        )
        .expect("the system gives the engine its thread");
        Harness {
            engine: Some(engine),
            outcomes,
            loads,
            readiness,
            events,
            answers: mpsc::channel(),
            panics,
            alive,
        }
    }

    fn engine(&self) -> &Engine {
        self.engine.as_ref().expect("the engine is still held")
    }

    /// Opens a stream whose answer is reported under `name`.
    fn open(&self, name: &'static str, dictionary: DictionarySnapshot) -> Stream {
        let answers = self.answers.0.clone();
        self.engine().open(dictionary, move |result| {
            let _ = answers.send((name, result, thread::current().id()));
        })
    }

    /// Gives the next loader call its outcome.
    fn outcome(&self, outcome: Outcome) {
        self.outcomes.send(outcome).expect("the loader is held");
    }

    /// Waits for a loader call to start.
    fn load_started(&self) {
        self.loads
            .recv_timeout(WATCHDOG)
            .expect("the loader was called");
    }

    /// The next readiness published.
    fn readiness(&self) -> Readiness {
        self.readiness
            .recv_timeout(WATCHDOG)
            .expect("a readiness was published")
            .0
    }

    /// The next answer, checked to be on a thread that is not the test's.
    fn answer(&self) -> (&'static str, Result<String, TranscribeError>) {
        let (name, result, thread) = self
            .answers
            .1
            .recv_timeout(WATCHDOG)
            .expect("a stream was answered");
        assert_ne!(
            thread,
            thread::current().id(),
            "{name} was answered on the caller's thread"
        );
        (name, result)
    }

    /// The next event from a fake.
    fn event(&self) -> Event {
        self.events
            .recv_timeout(WATCHDOG)
            .expect("the fake reported")
    }

    /// Waits until the model thread has handled everything sent so far, by opening and finishing a stream and
    /// waiting for its answer, which is returned. Only once an attempt has been made: before that, finishing a
    /// stream starts one.
    fn settle(&self) -> Result<String, TranscribeError> {
        let mut probe = self.open("probe", DictionarySnapshot::empty());
        probe.finish();
        let (name, result) = self.answer();
        assert_eq!(name, "probe", "an answer came before the probe's");
        drop(probe);
        result
    }

    /// Drops the engine and waits for its thread to end; the caller has dropped every stream. Returns every
    /// readiness published and every answer given that the test has not read, with the threads they came on.
    fn end(mut self) -> Ended {
        drop(self.engine.take());
        let mut readiness = Vec::new();
        loop {
            match self.readiness.recv_timeout(WATCHDOG) {
                Ok(published) => readiness.push(published),
                Err(RecvTimeoutError::Disconnected) => break,
                Err(RecvTimeoutError::Timeout) => panic!("the model thread did not end"),
            }
        }
        assert_eq!(
            self.alive.recv_timeout(WATCHDOG),
            Err(RecvTimeoutError::Disconnected),
            "the thread let go of the loader and the recogniser"
        );
        Ended {
            readiness,
            answers: self.answers.1.try_iter().collect(),
            loads: self.loads.try_iter().count(),
            events: self.events.try_iter().collect(),
            panics: self.panics.try_iter().count(),
        }
    }
}

/// What was left to read once the model thread ended.
struct Ended {
    readiness: Vec<(Readiness, ThreadId)>,
    answers: Vec<Answer>,
    loads: usize,
    events: Vec<Event>,
    panics: usize,
}

/// Feeds `audio` to `stream` in pieces of the given sizes, cycling through them.
fn feed(stream: &mut Stream, audio: &[f32], sizes: &[usize]) {
    let mut at = 0;
    for size in sizes.iter().cycle() {
        if at == audio.len() {
            break;
        }
        let end = (at + size).min(audio.len());
        stream.append(&audio[at..end]);
        at = end;
    }
}

/// Makes the harness ready with a fake that behaves as given.
fn ready(harness: &Harness, behaviour: Behaviour) {
    harness.outcome(Ok(behaviour));
    harness.engine().prepare();
    assert_eq!(harness.readiness(), Readiness::Preparing);
    assert_eq!(harness.readiness(), Readiness::Ready);
}

// Text.

#[test]
fn the_text_is_the_chunkers_however_the_audio_is_split_with_the_dictionarys_casing() {
    let harness = Harness::new();
    ready(&harness, Behaviour::default());
    let audio = speech(46 * SECOND + 1234, 7);
    let dictionary = snapshot(1, &[("Zorvek", 1.0)]);
    let (text, chunks) = oracle(&audio, &dictionary);
    assert!(chunks >= 4, "the recording makes several chunks ({chunks})");
    assert_eq!(
        text.split(' ').count(),
        chunks,
        "every chunk's word is in the text: {text}"
    );
    assert!(
        text.starts_with("Zorvek "),
        "the casing is restored: {text}"
    );
    assert!(!text.contains("zorvek"));

    let splittings: [&[usize]; 5] = [
        &[audio.len()],
        &[SECOND],
        &[7919, 1, 160, 31_337],
        &[CHUNK_SAMPLES],
        &[CHUNK_SAMPLES - 1, 2],
    ];
    for (i, sizes) in splittings.into_iter().enumerate() {
        let mut stream = harness.open("split", dictionary.clone());
        feed(&mut stream, &audio, sizes);
        stream.append(&[]);
        stream.finish();
        assert_eq!(
            harness.answer(),
            ("split", Ok(text.clone())),
            "splitting {i}"
        );
        drop(stream);
    }
    let ended = harness.end();
    assert!(ended.answers.is_empty());
    let biased = fingerprint(PreparedDictionary::new(dictionary.entries(), &tokenizer()).graph());
    assert!(biased.is_some());
    assert!(
        ended
            .events
            .iter()
            .all(|event| matches!(event, Event::Entered { graph, .. } if *graph == biased)),
        "every chunk was decoded with the snapshot's graph"
    );
}

#[test]
fn overlapping_streams_each_get_their_own_text_and_graph() {
    let harness = Harness::new();
    ready(&harness, Behaviour::default());
    let (first_audio, second_audio) = (speech(40 * SECOND, 1), speech(33 * SECOND, 2));
    let (first_words, second_words) =
        (snapshot(3, &[("Zorvek", 4.0)]), DictionarySnapshot::empty());
    let mut first = harness.open("first", first_words.clone());
    let mut second = harness.open("second", second_words.clone());
    for (a, b) in first_audio.chunks(SECOND).zip(second_audio.chunks(SECOND)) {
        first.append(a);
        second.append(b);
    }
    first.append(&first_audio[second_audio.len()..]);
    second.finish();
    first.finish();
    // Taken in turns, so which finishes first depends on when the thread read each message.
    let mut answers = [harness.answer(), harness.answer()];
    answers.sort_by_key(|(name, _)| *name);
    assert_eq!(
        answers,
        [
            ("first", Ok(expected(&first_audio, &first_words))),
            ("second", Ok(expected(&second_audio, &second_words))),
        ]
    );
    drop((first, second));

    let ended = harness.end();
    let graphs: Vec<_> = ended
        .events
        .iter()
        .map(|event| match event {
            Event::Entered { graph, .. } => *graph,
            Event::Released { .. } => unreachable!("the fake is not gated"),
        })
        .collect();
    let biased = fingerprint(PreparedDictionary::new(first_words.entries(), &tokenizer()).graph());
    assert!(biased.is_some());
    assert!(graphs.contains(&biased) && graphs.contains(&None));
    assert!(
        graphs
            .iter()
            .all(|graph| *graph == biased || graph.is_none())
    );
}

#[test]
fn an_empty_recording_answers_empty_text() {
    let harness = Harness::new();
    ready(&harness, Behaviour::default());
    let mut stream = harness.open("empty", snapshot(1, &[("Zorvek", 1.0)]));
    stream.finish();
    stream.finish();
    stream.append(&speech(20 * SECOND, 3));
    assert_eq!(harness.answer(), ("empty", Ok(String::new())));
    drop(stream);
    let ended = harness.end();
    assert!(ended.answers.is_empty());
    assert!(ended.events.is_empty(), "audio after finish is ignored");
}

// Turns between streams (ruling E20).

#[test]
fn a_dictation_behind_a_long_retry_waits_for_at_most_one_of_its_chunks() {
    let harness = Harness::new();
    let (release, gate) = mpsc::channel();
    ready(
        &harness,
        Behaviour {
            gate: Some(gate),
            ..Behaviour::default()
        },
    );
    // The retry, with no words, decodes unbiased; the dictation's words give its chunks a graph. That is how the
    // order below tells their chunks apart.
    let retry_words = DictionarySnapshot::empty();
    let dictation_words = snapshot(1, &[("Zorvek", 1.0)]);
    let dictation_graph =
        fingerprint(PreparedDictionary::new(dictation_words.entries(), &tokenizer()).graph());
    assert!(dictation_graph.is_some());

    // A Run Log retry gives its whole recording in one call.
    let retry_audio = speech(70 * SECOND, 22);
    let mut retry = harness.open("retry", retry_words.clone());
    retry.append(&retry_audio);
    retry.finish();
    assert_eq!(
        harness.event(),
        Event::Entered {
            start: 0,
            graph: None
        }
    );
    // While the retry's first chunk runs, a dictation starts and streams its audio live, 100 ms at a time. Its
    // last append crosses the end of its second chunk (the test audio is never quiet enough for compaction to
    // hold any back, so chunks end exactly on the stride), so the turn that recognises that chunk also uses up its
    // audio: its finish, which recognises one more, short chunk, must still wait for its next turn.
    let second_chunk_end = STRIDE + CHUNK_SAMPLES;
    let dictation_audio = speech(second_chunk_end + SECOND / 20, 23);
    let mut dictation = harness.open("dictation", dictation_words.clone());
    let last = second_chunk_end - SECOND / 10;
    feed(&mut dictation, &dictation_audio[..last], &[SECOND / 10]);
    dictation.append(&dictation_audio[last..]);
    dictation.finish();
    drop(release);

    // Each stream's text is exactly what it would be alone.
    let mut answers = [harness.answer(), harness.answer()];
    answers.sort_by_key(|(name, _)| *name);
    let (retry_text, retry_chunks) = oracle(&retry_audio, &retry_words);
    let (dictation_text, dictation_chunks) = oracle(&dictation_audio, &dictation_words);
    assert_eq!(
        answers,
        [("dictation", Ok(dictation_text)), ("retry", Ok(retry_text))]
    );
    drop((retry, dictation));

    // The running chunk finishes; then the streams take a chunk each in turn until the dictation is done, and the
    // retry has the rest.
    let ended = harness.end();
    let order: Vec<&str> = ended
        .events
        .iter()
        .filter_map(|event| match event {
            Event::Entered { graph, .. } if *graph == dictation_graph => Some("dictation"),
            Event::Entered { .. } => Some("retry"),
            Event::Released { .. } => None,
        })
        .collect();
    assert!(dictation_chunks >= 3 && retry_chunks >= dictation_chunks + 2);
    // The retry's first chunk, read above, is not among these.
    let expected_order: Vec<&str> = (0..dictation_chunks)
        .flat_map(|_| ["dictation", "retry"])
        .chain(std::iter::repeat_n(
            "retry",
            retry_chunks - 1 - dictation_chunks,
        ))
        .collect();
    assert_eq!(order, expected_order);
}

// Finishing a chunk at a time (rulings E20 and E26).

/// `seconds` seconds of digital silence: compaction hears no speech in it, so it holds all of it until `finish`,
/// and every chunk of it is recognised after `finish`. The fake hears its word in each chunk all the same.
fn silence(seconds: usize) -> Vec<f32> {
    vec![0.0; seconds * SECOND]
}

/// Which stream each recognition the fake reported was for, told apart by the graph it was decoded with.
fn recognised_for(events: &[Event], streams: &[(&'static str, Option<f32>)]) -> Vec<&'static str> {
    events
        .iter()
        .filter_map(|event| match event {
            Event::Entered { graph, .. } => Some(
                streams
                    .iter()
                    .find(|(_, fingerprint)| fingerprint == graph)
                    .expect("a recognition for a known stream")
                    .0,
            ),
            Event::Released { .. } => None,
        })
        .collect()
}

/// The graph fingerprint of a snapshot's entries.
fn graph_of(dictionary: &DictionarySnapshot) -> Option<f32> {
    fingerprint(PreparedDictionary::new(dictionary.entries(), &tokenizer()).graph())
}

#[test]
fn a_dictation_behind_a_silent_retry_waits_for_at_most_one_of_its_finishing_chunks() {
    let harness = Harness::new();
    let (release, gate) = mpsc::channel();
    ready(
        &harness,
        Behaviour {
            gate: Some(gate),
            ..Behaviour::default()
        },
    );
    let retry_words = DictionarySnapshot::empty();
    let dictation_words = snapshot(1, &[("Zorvek", 1.0)]);
    assert!(graph_of(&dictation_words).is_some());

    // A Run Log retry of a recording with no speech: every one of its six chunks is recognised after `finish`.
    let retry_audio = silence(70);
    let (retry_text, retry_chunks) = oracle(&retry_audio, &retry_words);
    assert_eq!(retry_chunks, 6);
    let mut retry = harness.open("retry", retry_words.clone());
    retry.append(&retry_audio);
    retry.finish();
    assert_eq!(
        harness.event(),
        Event::Entered {
            start: 0,
            graph: None
        }
    );
    // While its first finishing chunk is recognised, a short dictation is spoken and finished.
    let dictation_audio = speech(5 * SECOND, 30);
    let mut dictation = harness.open("dictation", dictation_words.clone());
    dictation.append(&dictation_audio);
    dictation.finish();
    drop(release);

    // The dictation is answered first, after the chunk that was running and none of the retry's other five.
    assert_eq!(
        harness.answer(),
        (
            "dictation",
            Ok(expected(&dictation_audio, &dictation_words))
        )
    );
    assert_eq!(harness.answer(), ("retry", Ok(retry_text)));
    drop((retry, dictation));
    let ended = harness.end();
    let order = recognised_for(
        &ended.events,
        &[("retry", None), ("dictation", graph_of(&dictation_words))],
    );
    assert_eq!(
        order,
        ["dictation", "retry", "retry", "retry", "retry", "retry"]
    );
}

#[test]
fn three_streams_finishing_at_once_take_their_chunks_in_turn() {
    let harness = Harness::new();
    let (release, gate) = mpsc::channel();
    ready(
        &harness,
        Behaviour {
            gate: Some(gate),
            ..Behaviour::default()
        },
    );
    let words = [
        ("a", DictionarySnapshot::empty()),
        ("b", snapshot(1, &[("Zorvek", 1.0)])),
        ("c", snapshot(2, &[("Zorvek", 4.0)])),
    ];
    let fingerprints: Vec<(&'static str, Option<f32>)> = words
        .iter()
        .map(|(name, dictionary)| (*name, graph_of(dictionary)))
        .collect();
    assert!(fingerprints[1].1.is_some() && fingerprints[2].1.is_some());
    assert_ne!(fingerprints[1].1, fingerprints[2].1);
    // Forty seconds without speech: three chunks, all recognised after `finish`.
    let audio = silence(40);
    assert_eq!(oracle(&audio, &DictionarySnapshot::empty()).1, 3);

    let mut streams = Vec::new();
    for (i, (name, dictionary)) in words.iter().enumerate() {
        let mut stream = harness.open(name, dictionary.clone());
        stream.append(&audio);
        stream.finish();
        streams.push(stream);
        if i == 0 {
            // The others are finished while the first one's first chunk is recognised.
            assert!(matches!(harness.event(), Event::Entered { start: 0, .. }));
        }
    }
    drop(release);
    let answers = [harness.answer(), harness.answer(), harness.answer()];
    let names: Vec<&str> = answers.iter().map(|(name, _)| *name).collect();
    assert_eq!(names, ["a", "b", "c"]);
    for ((name, result), (_, dictionary)) in answers.into_iter().zip(&words) {
        assert_eq!(result, Ok(expected(&audio, dictionary)), "{name}");
    }
    drop(streams);
    let ended = harness.end();
    // The first stream's first chunk was read above.
    assert_eq!(
        recognised_for(&ended.events, &fingerprints),
        ["b", "c", "a", "b", "c", "a", "b", "c"]
    );
}

#[test]
fn a_stream_dropped_between_finishing_chunks_is_cancelled_and_recognised_no_further() {
    let harness = Harness::new();
    let (release, gate) = mpsc::channel();
    ready(
        &harness,
        Behaviour {
            gate: Some(gate),
            ignores_cancel: true,
            ..Behaviour::default()
        },
    );
    // Four chunks, all recognised after `finish`.
    let mut stream = harness.open("dropped", DictionarySnapshot::empty());
    stream.append(&silence(45));
    stream.finish();
    assert!(matches!(harness.event(), Event::Entered { start: 0, .. }));
    release.send(()).expect("the fake waits");
    assert_eq!(harness.event(), Event::Released { cancelled: false });
    let second = harness.event();
    assert!(
        matches!(second, Event::Entered { start, .. } if start == STRIDE),
        "{second:?}"
    );
    // Dropped during its second finishing chunk, which the fake completes although its flag is set.
    drop(stream);
    release.send(()).expect("the fake waits");
    assert_eq!(harness.event(), Event::Released { cancelled: true });
    assert_eq!(
        harness.answer(),
        ("dropped", Err(TranscribeError::Cancelled))
    );
    drop(release);
    assert_eq!(harness.settle(), Ok(String::new()));
    let ended = harness.end();
    assert!(ended.answers.is_empty());
    assert!(
        ended.events.is_empty(),
        "no finishing chunk recognised after the drop"
    );
}

#[test]
fn a_failure_in_the_second_finishing_chunk_is_answered_at_once() {
    let harness = Harness::new();
    ready(
        &harness,
        Behaviour {
            fail_at: Some(1),
            ..Behaviour::default()
        },
    );
    let mut failing = harness.open("failing", DictionarySnapshot::empty());
    failing.append(&silence(70));
    failing.finish();
    assert_eq!(
        harness.answer(),
        (
            "failing",
            Err(TranscribeError::Failed(Failure::NonFiniteAudio))
        )
    );
    // The engine goes on: another stream is answered.
    assert_eq!(harness.settle(), Ok(String::new()));
    drop(failing);
    let ended = harness.end();
    assert!(ended.answers.is_empty());
    let starts: Vec<usize> = ended
        .events
        .iter()
        .map(|event| match event {
            Event::Entered { start, .. } => *start,
            Event::Released { .. } => unreachable!("the fake is not gated"),
        })
        .collect();
    assert_eq!(starts, [0, STRIDE], "nothing after the failed chunk");
}

#[test]
fn a_recogniser_panic_in_a_finishing_chunk_fails_its_stream_and_loses_the_model() {
    let harness = Harness::new();
    let (dropped_with, model_dropped) = mpsc::channel();
    ready(
        &harness,
        Behaviour {
            panic_at: Some(1),
            _dropped_with: Some(dropped_with),
            ..Behaviour::default()
        },
    );
    let idle = harness.open("idle", DictionarySnapshot::empty());
    let mut panicking = harness.open("panicking", DictionarySnapshot::empty());
    panicking.append(&silence(70));
    panicking.finish();
    let mut answers = [harness.answer(), harness.answer()];
    answers.sort_by_key(|(name, _)| *name);
    assert_eq!(
        answers,
        [
            (
                "idle",
                Err(TranscribeError::Unavailable(
                    PrepareFailure::RecogniserPanicked
                ))
            ),
            (
                "panicking",
                Err(TranscribeError::Failed(Failure::RecogniserPanicked))
            ),
        ]
    );
    // Ruling E27: the model was lost, not refused, and readiness says so.
    assert_eq!(
        harness.readiness(),
        Readiness::Failed(PrepareFailure::RecogniserPanicked)
    );
    assert_eq!(
        model_dropped.recv_timeout(WATCHDOG),
        Err(RecvTimeoutError::Disconnected),
        "the model is dropped"
    );
    drop((idle, panicking));
    let ended = harness.end();
    assert_eq!(ended.panics, 1, "the panic is reported once");
    assert_eq!(ended.events.len(), 2, "the second finishing chunk panicked");
    assert!(ended.answers.is_empty());
}

// A recogniser that panics (ruling E21).

#[test]
fn a_recogniser_panic_fails_its_stream_loses_the_model_and_a_new_prepare_recovers() {
    let harness = Harness::new();
    let (dropped_with, model_dropped) = mpsc::channel();
    ready(
        &harness,
        Behaviour {
            panic_at: Some(0),
            _dropped_with: Some(dropped_with),
            ..Behaviour::default()
        },
    );
    let mut waiting = harness.open("waiting", DictionarySnapshot::empty());
    waiting.append(&speech(5 * SECOND, 20));
    let mut idle = harness.open("idle", DictionarySnapshot::empty());
    let mut panicking = harness.open("panicking", DictionarySnapshot::empty());
    panicking.append(&speech(CHUNK_SAMPLES + SECOND, 21));

    // The stream being recognised fails; every other open stream is answered as for a failed preparation, with
    // the panic's own failure (ruling E27).
    let mut answers = [harness.answer(), harness.answer(), harness.answer()];
    answers.sort_by_key(|(name, _)| *name);
    let unavailable = Err(TranscribeError::Unavailable(
        PrepareFailure::RecogniserPanicked,
    ));
    assert_eq!(answers[0], ("idle", unavailable.clone()));
    assert_eq!(
        answers[1],
        (
            "panicking",
            Err(TranscribeError::Failed(Failure::RecogniserPanicked))
        )
    );
    assert_eq!(answers[2], ("waiting", unavailable.clone()));
    assert_eq!(
        harness.readiness(),
        Readiness::Failed(PrepareFailure::RecogniserPanicked)
    );
    let reported_on = harness
        .panics
        .recv_timeout(WATCHDOG)
        .expect("the panic is reported");
    assert_ne!(reported_on, thread::current().id());
    assert_eq!(
        model_dropped.recv_timeout(WATCHDOG),
        Err(RecvTimeoutError::Disconnected),
        "the model is dropped"
    );

    // Lost, as after a failed preparation: nothing more for the old streams, a new one is answered at once, and no
    // stream starts an attempt.
    waiting.append(&speech(20 * SECOND, 24));
    waiting.finish();
    idle.finish();
    panicking.finish();
    assert_eq!(harness.settle(), unavailable);

    // A new `prepare` loads the model afresh, and the engine recognises again.
    harness.outcome(Ok(Behaviour::default()));
    harness.engine().prepare();
    harness.load_started();
    assert_eq!(harness.readiness(), Readiness::Preparing);
    assert_eq!(harness.readiness(), Readiness::Ready);
    let audio = speech(20 * SECOND, 25);
    let mut again = harness.open("again", DictionarySnapshot::empty());
    again.append(&audio);
    again.finish();
    assert_eq!(
        harness.answer(),
        ("again", Ok(expected(&audio, &DictionarySnapshot::empty())))
    );
    drop((waiting, idle, panicking, again));
    let ended = harness.end();
    assert_eq!(
        ended.loads, 1,
        "two loads in all: `ready`'s, not read, and the second"
    );
    assert_eq!(ended.panics, 0, "one panic, reported once");
    assert!(ended.answers.is_empty());
    assert!(ended.readiness.is_empty());
}

// Preparation.

#[test]
fn concurrent_prepare_calls_share_one_attempt_and_a_call_after_a_failure_starts_another() {
    let harness = Harness::new();
    harness.engine().prepare();
    harness.load_started();
    // Eight calls at once while the attempt runs: they share it.
    let barrier = Arc::new(Barrier::new(8));
    let callers: Vec<_> = (0..8)
        .map(|_| {
            let engine = harness.engine().clone();
            let barrier = barrier.clone();
            thread::spawn(move || {
                barrier.wait();
                engine.prepare();
            })
        })
        .collect();
    for caller in callers {
        caller.join().expect("prepare returns");
    }
    harness.outcome(Err(PrepareFailure::LoadFailed));
    assert_eq!(harness.readiness(), Readiness::Preparing);
    assert_eq!(
        harness.readiness(),
        Readiness::Failed(PrepareFailure::LoadFailed)
    );
    assert_eq!(
        harness.settle(),
        Err(TranscribeError::Unavailable(PrepareFailure::LoadFailed))
    );
    assert!(harness.loads.try_recv().is_err(), "no second attempt");

    // After the failure, a call starts a new attempt, on the thread that published the failure.
    harness.outcome(Ok(Behaviour::default()));
    harness.engine().prepare();
    harness.load_started();
    assert_eq!(harness.readiness(), Readiness::Preparing);
    assert_eq!(harness.readiness(), Readiness::Ready);

    // Ready: preparing does nothing.
    harness.engine().prepare();
    harness.engine().clone().prepare();
    assert_eq!(harness.settle(), Ok(String::new()));
    let ended = harness.end();
    assert_eq!(ended.loads, 0, "no attempt once ready");
    assert!(ended.readiness.is_empty(), "nothing published once ready");
}

/// A caller told of a failure can always start a new attempt, even from inside the readiness callback, where the
/// model thread is still finishing the attempt that failed: the attempt counts as over before its outcome is told.
/// Calling `prepare` from the callback makes the order observable without a race: if the outcome were told first,
/// that call would find the failed attempt still running, share it, and no second attempt would ever come.
#[test]
fn a_prepare_made_on_hearing_a_failure_starts_a_new_attempt() {
    let (published, readiness) = mpsc::channel();
    let (load_tx, loads) = mpsc::channel();
    let handle: Arc<std::sync::Mutex<Option<Engine>>> = Arc::default();
    let callback_handle = handle.clone();
    let mut asked = false;
    let engine = Engine::start(
        move || {
            let _ = load_tx.send(());
            Err(PrepareFailure::LoadFailed)
        },
        move |state| {
            if state == Readiness::Failed(PrepareFailure::LoadFailed) && !asked {
                asked = true;
                if let Some(engine) = callback_handle.lock().expect("not poisoned").as_ref() {
                    engine.prepare();
                }
            }
            let _ = published.send(state);
        },
        || {},
    )
    .expect("the system gives the engine its thread");
    // The callback holds a handle only while the test runs; it is taken back below, so the thread can end.
    *handle.lock().expect("not poisoned") = Some(engine.clone());
    engine.prepare();
    let next = || {
        readiness
            .recv_timeout(WATCHDOG)
            .expect("a readiness was published")
    };
    let failed = Readiness::Failed(PrepareFailure::LoadFailed);
    assert_eq!(
        [next(), next(), next(), next()],
        [Readiness::Preparing, failed, Readiness::Preparing, failed],
        "the prepare made in the callback started a second attempt"
    );
    drop(handle.lock().expect("not poisoned").take());
    drop(engine);
    assert_eq!(
        readiness.recv_timeout(WATCHDOG),
        Err(RecvTimeoutError::Disconnected),
        "the thread ends"
    );
    assert_eq!(loads.try_iter().count(), 2, "two attempts, no more");
}

#[test]
fn the_readiness_sequence_says_preparing_only_after_a_found_model_and_never_repeats() {
    let harness = Harness::new();
    let attempt = |outcome: Outcome| {
        harness.outcome(outcome);
        harness.engine().prepare();
        harness.load_started();
        harness.settle()
    };
    let unavailable = |failure| Err(TranscribeError::Unavailable(failure));
    assert_eq!(
        attempt(Err(PrepareFailure::ModelCorrupt)),
        unavailable(PrepareFailure::ModelCorrupt)
    );
    assert_eq!(
        attempt(Err(PrepareFailure::ModelMissing)),
        unavailable(PrepareFailure::ModelMissing)
    );
    assert_eq!(
        attempt(Err(PrepareFailure::ModelMissing)),
        unavailable(PrepareFailure::ModelMissing)
    );
    assert_eq!(
        attempt(Err(PrepareFailure::LoadFailed)),
        unavailable(PrepareFailure::LoadFailed)
    );
    assert_eq!(
        attempt(Err(PrepareFailure::ModelMissing)),
        unavailable(PrepareFailure::ModelMissing)
    );
    // The model arrives: ready without a new engine.
    assert_eq!(attempt(Ok(Behaviour::default())), Ok(String::new()));

    let ended = harness.end();
    let published: Vec<_> = ended
        .readiness
        .iter()
        .map(|(readiness, _)| *readiness)
        .collect();
    use PrepareFailure::*;
    use Readiness::*;
    assert_eq!(
        published,
        [
            Preparing,
            Failed(ModelCorrupt),
            Preparing,
            Failed(ModelMissing),
            // The same failure again is not published twice in a row, and no "preparing" after a missing model.
            Failed(LoadFailed),
            Preparing,
            Failed(ModelMissing),
            Ready,
        ]
    );
    let model_thread = ended.readiness[0].1;
    assert_ne!(model_thread, thread::current().id());
    assert!(
        ended
            .readiness
            .iter()
            .all(|(_, thread)| *thread == model_thread)
    );
}

#[test]
fn a_stream_finished_while_preparing_waits_and_then_answers() {
    let harness = Harness::new();
    harness.engine().prepare();
    harness.load_started();
    let audio = speech(31 * SECOND, 4);
    let mut stream = harness.open("waits", DictionarySnapshot::empty());
    stream.append(&audio);
    stream.finish();
    assert!(
        harness.answers.1.try_recv().is_err(),
        "nothing answers before the model"
    );
    harness.outcome(Ok(Behaviour::default()));
    assert_eq!(harness.readiness(), Readiness::Preparing);
    assert_eq!(harness.readiness(), Readiness::Ready);
    assert_eq!(
        harness.answer(),
        ("waits", Ok(expected(&audio, &DictionarySnapshot::empty())))
    );
    drop(stream);
    assert!(harness.end().answers.is_empty());
}

#[test]
fn a_streams_first_audio_starts_the_first_attempt_and_its_failure_answers_at_once() {
    let harness = Harness::new();
    let mut idle = harness.open("idle", DictionarySnapshot::empty());
    let mut stream = harness.open("first", DictionarySnapshot::empty());
    stream.append(&speech(SECOND, 5));
    harness.load_started();
    assert_eq!(harness.readiness(), Readiness::Preparing);
    // Asked for while the stream's attempt runs, an attempt shares it.
    harness.engine().prepare();
    harness.outcome(Err(PrepareFailure::ModelMissing));
    assert_eq!(
        harness.readiness(),
        Readiness::Failed(PrepareFailure::ModelMissing)
    );
    // Both open streams are answered at once, neither finished.
    let mut answers = [harness.answer(), harness.answer()];
    answers.sort_by_key(|(name, _)| *name);
    let unavailable = Err(TranscribeError::Unavailable(PrepareFailure::ModelMissing));
    assert_eq!(
        answers,
        [
            ("first", unavailable.clone()),
            ("idle", unavailable.clone())
        ]
    );
    // Anything sent to them afterwards is ignored.
    stream.append(&speech(SECOND, 5));
    stream.finish();
    idle.finish();

    // A stream opened after the failure never starts an attempt: it is answered at once.
    let mut late = harness.open("late", DictionarySnapshot::empty());
    assert_eq!(harness.answer(), ("late", unavailable));
    late.append(&speech(20 * SECOND, 6));
    late.finish();
    drop((idle, stream, late));
    let ended = harness.end();
    assert_eq!(ended.loads, 0, "one attempt, the stream's");
    assert!(ended.answers.is_empty(), "each stream answered once");
}

#[test]
fn a_stream_finished_with_no_audio_starts_the_first_attempt() {
    let harness = Harness::new();
    harness.outcome(Ok(Behaviour::default()));
    let mut stream = harness.open("finished", DictionarySnapshot::empty());
    stream.finish();
    harness.load_started();
    assert_eq!(harness.answer(), ("finished", Ok(String::new())));
    drop(stream);
    let ended = harness.end();
    let published: Vec<_> = ended
        .readiness
        .iter()
        .map(|(readiness, _)| *readiness)
        .collect();
    assert_eq!(published, [Readiness::Preparing, Readiness::Ready]);
}

#[test]
fn a_stream_dropped_before_its_audio_is_read_never_starts_the_first_attempt() {
    let harness = Harness::new();
    // Hold the model thread inside a reply, before any attempt.
    let (release, gate) = mpsc::channel::<()>();
    let (entered, inside) = mpsc::channel();
    let holder = harness
        .engine()
        .open(DictionarySnapshot::empty(), move |result| {
            let _ = entered.send(result);
            let _ = gate.recv();
        });
    drop(holder);
    assert_eq!(
        inside.recv_timeout(WATCHDOG),
        Ok(Err(TranscribeError::Cancelled))
    );
    let mut stream = harness.open("dropped", DictionarySnapshot::empty());
    stream.append(&speech(20 * SECOND, 19));
    stream.finish();
    drop(stream);
    drop(release);
    assert_eq!(
        harness.answer(),
        ("dropped", Err(TranscribeError::Cancelled))
    );
    let ended = harness.end();
    assert_eq!(ended.loads, 0, "no attempt for a dropped stream");
    assert!(ended.readiness.is_empty());
}

#[test]
fn a_stream_opened_and_dropped_starts_nothing() {
    let harness = Harness::new();
    let stream = harness.open("dropped", DictionarySnapshot::empty());
    drop(stream);
    assert_eq!(
        harness.answer(),
        ("dropped", Err(TranscribeError::Cancelled))
    );
    let ended = harness.end();
    assert_eq!(ended.loads, 0);
    assert!(ended.readiness.is_empty());
}

// Not waiting.

#[test]
fn appending_never_waits_for_a_recognition_and_another_stream_works_after_it() {
    let harness = Harness::new();
    let (release, gate) = mpsc::channel();
    ready(
        &harness,
        Behaviour {
            gate: Some(gate),
            fail_at: None,
            ignores_cancel: false,
            ..Behaviour::default()
        },
    );
    // Compaction may hold back up to 0.8 s, so a second more than a chunk completes one.
    let first_audio = speech(CHUNK_SAMPLES + 3 * SECOND, 8);
    let split = CHUNK_SAMPLES + SECOND;
    let mut first = harness.open("first", DictionarySnapshot::empty());
    first.append(&first_audio[..split]);
    assert_eq!(
        harness.event(),
        Event::Entered {
            start: 0,
            graph: None
        }
    );

    // The model thread is blocked inside a recognition. Every call on a handle still returns.
    let engine = harness.engine().clone();
    let answers = harness.answers.0.clone();
    let second_audio = speech(17 * SECOND, 9);
    let (done, returned) = mpsc::channel();
    let caller = thread::spawn({
        let first_rest = first_audio[split..].to_vec();
        let second_audio = second_audio.clone();
        move || {
            first.append(&first_rest);
            first.finish();
            engine.prepare();
            let mut second = engine.open(DictionarySnapshot::empty(), move |result| {
                let _ = answers.send(("second", result, thread::current().id()));
            });
            second.append(&second_audio);
            second.finish();
            let _ = done.send(());
            (first, second)
        }
    });
    returned
        .recv_timeout(WATCHDOG)
        .expect("no call waited for the blocked recognition");
    let (first, second) = caller.join().expect("the caller returns");

    // Released, everything queued is done in order.
    drop(release);
    assert_eq!(
        harness.answer(),
        (
            "first",
            Ok(expected(&first_audio, &DictionarySnapshot::empty()))
        )
    );
    assert_eq!(
        harness.answer(),
        (
            "second",
            Ok(expected(&second_audio, &DictionarySnapshot::empty()))
        )
    );
    drop((first, second));
    assert!(harness.end().answers.is_empty());
}

// Dropping.

#[test]
fn dropping_before_finish_cancels_the_running_recognition_and_answers_cancelled() {
    let harness = Harness::new();
    let (release, gate) = mpsc::channel();
    ready(
        &harness,
        Behaviour {
            gate: Some(gate),
            fail_at: None,
            ignores_cancel: true,
            ..Behaviour::default()
        },
    );
    let mut stream = harness.open("dropped", DictionarySnapshot::empty());
    // Three chunks in one message. The fake finishes the first although its flag is set; the engine itself does
    // not start the next.
    stream.append(&speech(3 * CHUNK_SAMPLES, 10));
    assert_eq!(
        harness.event(),
        Event::Entered {
            start: 0,
            graph: None
        }
    );
    drop(stream);
    release.send(()).expect("the fake waits");
    assert_eq!(harness.event(), Event::Released { cancelled: true });
    assert_eq!(
        harness.answer(),
        ("dropped", Err(TranscribeError::Cancelled))
    );
    drop(release);
    let ended = harness.end();
    assert!(ended.answers.is_empty());
    assert!(
        ended.events.is_empty(),
        "no recognition for the stream after its drop"
    );
}

#[test]
fn a_silent_recording_dropped_while_it_finishes_stops_at_the_next_chunk() {
    let harness = Harness::new();
    let (release, gate) = mpsc::channel();
    ready(
        &harness,
        Behaviour {
            gate: Some(gate),
            ignores_cancel: true,
            ..Behaviour::default()
        },
    );
    // Compaction holds a recording with no speech until `finish`, and its chunks are recognised after it; the
    // engine stops after the first once the stream is dropped, although the fake ignores its flag.
    let mut stream = harness.open("silent", DictionarySnapshot::empty());
    stream.append(&vec![0.0; 3 * CHUNK_SAMPLES]);
    stream.finish();
    assert_eq!(
        harness.event(),
        Event::Entered {
            start: 0,
            graph: None
        }
    );
    drop(stream);
    release.send(()).expect("the fake waits");
    assert_eq!(harness.event(), Event::Released { cancelled: true });
    assert_eq!(
        harness.answer(),
        ("silent", Err(TranscribeError::Cancelled))
    );
    drop(release);
    let ended = harness.end();
    assert!(ended.answers.is_empty());
    assert!(
        ended.events.is_empty(),
        "no chunk recognised after the drop"
    );
}

#[test]
fn dropping_after_finish_before_the_answer_answers_cancelled() {
    let harness = Harness::new();
    let (release, gate) = mpsc::channel();
    ready(
        &harness,
        Behaviour {
            gate: Some(gate),
            fail_at: None,
            ignores_cancel: false,
            ..Behaviour::default()
        },
    );
    let mut stream = harness.open("dropped", DictionarySnapshot::empty());
    stream.append(&speech(5 * SECOND, 12));
    stream.finish();
    assert!(matches!(harness.event(), Event::Entered { .. }));
    drop(stream);
    release.send(()).expect("the fake waits");
    assert_eq!(harness.event(), Event::Released { cancelled: true });
    assert_eq!(
        harness.answer(),
        ("dropped", Err(TranscribeError::Cancelled))
    );
    drop(release);
    let ended = harness.end();
    assert!(ended.answers.is_empty());
    assert!(ended.events.is_empty());
}

#[test]
fn dropping_after_the_answer_answers_nothing_more() {
    let harness = Harness::new();
    ready(&harness, Behaviour::default());
    let audio = speech(20 * SECOND, 13);
    let mut stream = harness.open("answered", DictionarySnapshot::empty());
    stream.append(&audio);
    stream.finish();
    assert_eq!(
        harness.answer(),
        (
            "answered",
            Ok(expected(&audio, &DictionarySnapshot::empty()))
        )
    );
    drop(stream);
    assert_eq!(harness.settle(), Ok(String::new()));
    assert!(harness.end().answers.is_empty());
}

// Failure.

#[test]
fn a_failing_chunk_answers_failed_at_finish_and_not_before() {
    let harness = Harness::new();
    ready(
        &harness,
        Behaviour {
            gate: None,
            fail_at: Some(0),
            ignores_cancel: false,
            ..Behaviour::default()
        },
    );
    let mut failing = harness.open("failing", DictionarySnapshot::empty());
    failing.append(&speech(CHUNK_SAMPLES + SECOND, 14));
    assert_eq!(
        harness.event(),
        Event::Entered {
            start: 0,
            graph: None
        }
    );
    // Another stream, behind the failure in the channel, is answered while the failed one is not.
    assert_eq!(harness.settle(), Ok(String::new()));
    let audio = speech(16 * SECOND, 15);
    let mut other = harness.open("other", DictionarySnapshot::empty());
    other.append(&audio);
    other.finish();
    assert_eq!(
        harness.answer(),
        ("other", Ok(expected(&audio, &DictionarySnapshot::empty())))
    );
    let calls = harness.events.try_iter().count();
    // Audio after the failure is dropped unread.
    failing.append(&speech(2 * CHUNK_SAMPLES, 16));
    failing.finish();
    assert_eq!(
        harness.answer(),
        (
            "failing",
            Err(TranscribeError::Failed(Failure::NonFiniteAudio))
        )
    );
    drop((failing, other));
    let ended = harness.end();
    assert!(calls >= 1);
    assert!(
        ended.events.is_empty(),
        "nothing recognised for the failed stream"
    );
    assert!(ended.answers.is_empty());
}

#[test]
fn a_failed_stream_dropped_before_finish_answers_cancelled() {
    let harness = Harness::new();
    ready(
        &harness,
        Behaviour {
            gate: None,
            fail_at: Some(0),
            ignores_cancel: false,
            ..Behaviour::default()
        },
    );
    let mut failing = harness.open("failing", DictionarySnapshot::empty());
    failing.append(&speech(CHUNK_SAMPLES + SECOND, 17));
    assert_eq!(
        harness.event(),
        Event::Entered {
            start: 0,
            graph: None
        }
    );
    drop(failing);
    assert_eq!(
        harness.answer(),
        ("failing", Err(TranscribeError::Cancelled))
    );
    assert!(harness.end().answers.is_empty());
}

// Exactly once, and the thread's life.

#[test]
fn every_stream_is_answered_exactly_once_on_the_model_thread() {
    let harness = Harness::new();
    let (release, gate) = mpsc::channel();
    ready(
        &harness,
        Behaviour {
            gate: Some(gate),
            fail_at: None,
            ignores_cancel: false,
            ..Behaviour::default()
        },
    );
    // The gate is opened for good: every recognition goes straight through, still checking its flag.
    drop(release);
    let mut streams = Vec::new();
    for round in 0..24 {
        let mut stream = harness.open("many", DictionarySnapshot::empty());
        stream.append(&speech((round % 5) * 4 * SECOND + 1, round as u32));
        match round % 4 {
            0 => stream.finish(),
            1 => {
                stream.finish();
                stream.finish();
            }
            2 => drop(std::mem::replace(
                &mut stream,
                harness.open("many", DictionarySnapshot::empty()),
            )),
            _ => {}
        }
        streams.push(stream);
    }
    // Some dropped while their work is queued, the rest after.
    streams.truncate(13);
    // One stream per round, and one more for each round that replaced its stream.
    let opened = 24 + 6;
    drop(streams);
    let ended = harness.end();
    assert_eq!(
        ended.answers.len(),
        opened,
        "every stream answered once, none twice"
    );
    let model_thread = ended.answers[0].2;
    assert_ne!(model_thread, thread::current().id());
    assert!(
        ended
            .answers
            .iter()
            .all(|(_, _, thread)| *thread == model_thread)
    );
}

#[test]
fn the_thread_ends_when_the_last_handle_is_dropped_and_a_stream_outlives_its_engine() {
    let mut harness = Harness::new();
    ready(&harness, Behaviour::default());
    let mut stream = harness.open("outlives", DictionarySnapshot::empty());
    drop(harness.engine.take());
    // Every engine handle is gone; the stream still works.
    let audio = speech(18 * SECOND, 18);
    stream.append(&audio);
    stream.finish();
    assert_eq!(
        harness.answer(),
        (
            "outlives",
            Ok(expected(&audio, &DictionarySnapshot::empty()))
        )
    );
    assert!(
        matches!(harness.alive.try_recv(), Err(mpsc::TryRecvError::Empty)),
        "the recogniser lives while a stream does"
    );
    drop(stream);
    // `end` waits for the readiness callback, the loader and the fake to be dropped.
    let ended = harness.end();
    assert!(ended.answers.is_empty());
}
