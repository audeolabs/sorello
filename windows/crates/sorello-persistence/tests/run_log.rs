//! The Run Log: the last 20 dictations and their audio under `history`. Audio is a synthetic tone; text is
//! invented.

mod support;

use std::fs;
use std::path::PathBuf;
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};
use sorello_core::{Diagnostics, RunLog, RunLogDraft, RunLogOutcome};
use sorello_persistence::{Cleared, LogEntry, LogEntryId, RunLogStore};
use support::{Generator, TempDir};

const WAIT: Duration = Duration::from_secs(20);

fn open(directory: &TempDir) -> RunLogStore {
    let store = RunLogStore::open(directory.path(), true, Diagnostics::silent());
    assert!(store.flush(WAIT));
    store
}

fn tone(count: usize) -> Vec<f32> {
    (0..count).map(|i| (i as f32 * 0.05).sin() * 0.5).collect()
}

fn draft(words: &str, outcome: RunLogOutcome, samples: Vec<f32>) -> RunLogDraft {
    RunLogDraft {
        heard: words.to_lowercase(),
        text: words.to_owned(),
        outcome,
        samples,
    }
}

fn record(store: &RunLogStore, words: &str) {
    store
        .recorder()
        .record(draft(words, RunLogOutcome::Inserted, tone(1_600)));
    assert!(store.flush(WAIT));
}

fn texts(store: &RunLogStore) -> Vec<String> {
    store.entries().into_iter().map(|e| e.text).collect()
}

fn samples(store: &RunLogStore, id: LogEntryId) -> Option<Vec<f32>> {
    let (sender, receiver) = mpsc::channel();
    store.samples(id, move |samples| sender.send(samples).unwrap());
    receiver.recv_timeout(WAIT).expect("answered")
}

fn clear(store: &RunLogStore) -> Cleared {
    let (sender, receiver) = mpsc::channel();
    store.clear(move |cleared| sender.send(cleared).unwrap());
    receiver.recv_timeout(WAIT).expect("answered")
}

fn history(directory: &TempDir) -> PathBuf {
    directory.path().join("history")
}

fn index(directory: &TempDir) -> Value {
    serde_json::from_slice(&fs::read(history(directory).join("index.json")).expect("read"))
        .expect("json")
}

fn wav_names(directory: &TempDir) -> Vec<String> {
    directory
        .names("history")
        .into_iter()
        .filter(|n| n.ends_with(".wav"))
        .collect()
}

// MARK: Saving

#[test]
fn an_entry_round_trips_with_its_audio() {
    let directory = TempDir::new();
    let store = open(&directory);
    let recording = tone(48_000);
    let before = SystemTime::now();
    store.recorder().record(draft(
        "Invented words.",
        RunLogOutcome::LeftOnClipboard,
        recording.clone(),
    ));
    assert!(store.flush(WAIT));
    let after = SystemTime::now();

    let entries = store.entries();
    assert_eq!(entries.len(), 1);
    let entry = &entries[0];
    assert_eq!(entry.heard, "invented words.");
    assert_eq!(entry.text, "Invented words.");
    assert_eq!(entry.outcome, RunLogOutcome::LeftOnClipboard);
    assert_eq!(entry.duration, Duration::from_secs(3));
    assert!(
        entry.date >= before - Duration::from_millis(1) && entry.date <= after,
        "dated when recorded"
    );

    let read = samples(&store, entry.id).expect("its audio");
    assert_eq!(read.len(), recording.len());
    for (read, recorded) in read.iter().zip(&recording) {
        assert!(
            (read - recorded).abs() <= 0.5 / 32_767.0 + 1e-7,
            "{read} vs {recorded}"
        );
    }

    drop(store);
    let reopened = open(&directory);
    let again = reopened.entries();
    assert_eq!(again.len(), 1);
    assert_eq!(again[0].id, entry.id);
    assert_eq!(again[0].heard, entry.heard);
    assert_eq!(again[0].outcome, entry.outcome);
    assert_eq!(again[0].duration, entry.duration);
    let millis = |d: SystemTime| d.duration_since(UNIX_EPOCH).unwrap().as_millis();
    assert_eq!(
        millis(again[0].date),
        millis(entry.date),
        "kept to the millisecond"
    );
    assert_eq!(samples(&reopened, entry.id).map(|s| s.len()), Some(48_000));
}

#[test]
fn a_dictation_with_no_text_is_kept() {
    let directory = TempDir::new();
    let store = open(&directory);
    store.recorder().record(RunLogDraft {
        heard: "press enter".into(),
        text: String::new(),
        outcome: RunLogOutcome::Inserted,
        samples: tone(800),
    });
    store.recorder().record(RunLogDraft {
        heard: String::new(),
        text: String::new(),
        outcome: RunLogOutcome::TranscriptionFailed,
        samples: Vec::new(),
    });
    assert!(store.flush(WAIT));
    let entries = store.entries();
    assert_eq!(entries.len(), 2);
    assert_eq!(entries[0].outcome, RunLogOutcome::TranscriptionFailed);
    assert_eq!(entries[0].duration, Duration::ZERO);
    assert_eq!(samples(&store, entries[0].id), Some(Vec::new()));
    assert_eq!(entries[1].heard, "press enter");
}

#[test]
fn newest_comes_first_and_ids_are_distinct() {
    let directory = TempDir::new();
    let store = open(&directory);
    let recorder = store.recorder();
    let mut recorder = recorder;
    for n in 0..5 {
        recorder.record(draft(
            &format!("Entry {n}."),
            RunLogOutcome::Inserted,
            tone(160),
        ));
    }
    assert!(store.flush(WAIT));
    assert_eq!(
        texts(&store),
        vec!["Entry 4.", "Entry 3.", "Entry 2.", "Entry 1.", "Entry 0."]
    );
    let ids: Vec<u64> = store.entries().iter().map(|e| e.id.get()).collect();
    assert!(ids.windows(2).all(|pair| pair[0] > pair[1]), "{ids:?}");
}

#[test]
fn nothing_is_recorded_while_the_log_is_off() {
    let directory = TempDir::new();
    let store = RunLogStore::open(directory.path(), false, Diagnostics::silent());
    record(&store, "Not kept.");
    assert!(store.entries().is_empty());
    assert!(!history(&directory).exists());
    store.set_keeping(true);
    record(&store, "Kept.");
    assert_eq!(texts(&store), vec!["Kept."]);
    store.set_keeping(false);
    record(&store, "Not kept either.");
    assert_eq!(
        texts(&store),
        vec!["Kept."],
        "turning it off deletes nothing"
    );
}

#[test]
fn the_recorder_works_from_the_session_thread() {
    let directory = TempDir::new();
    let store = open(&directory);
    let mut recorder: Box<dyn RunLog> = Box::new(store.recorder());
    std::thread::spawn(move || {
        recorder.record(draft("From elsewhere.", RunLogOutcome::Inserted, tone(16)))
    })
    .join()
    .unwrap();
    assert!(store.flush(WAIT));
    assert_eq!(texts(&store), vec!["From elsewhere."]);
}

// MARK: The cap

#[test]
fn a_twenty_first_entry_evicts_the_oldest_and_its_audio() {
    assert_eq!(RunLogStore::CAPACITY, 20);
    let directory = TempDir::new();
    let store = open(&directory);
    for n in 0..21 {
        store.recorder().record(draft(
            &format!("Entry {n}."),
            RunLogOutcome::Inserted,
            tone(16),
        ));
    }
    assert!(store.flush(WAIT));
    let entries = store.entries();
    assert_eq!(entries.len(), 20);
    assert_eq!(entries[0].text, "Entry 20.");
    assert_eq!(entries[19].text, "Entry 1.");
    let mut expected: Vec<String> = entries
        .iter()
        .map(|e| format!("{}.wav", e.id.get()))
        .collect();
    expected.sort();
    assert_eq!(wav_names(&directory), expected);
}

// MARK: Delete, retry, clear

#[test]
fn delete_removes_one_entry_and_its_audio() {
    let directory = TempDir::new();
    let store = open(&directory);
    record(&store, "First.");
    record(&store, "Second.");
    let first = store.entries()[1].id;
    store.delete(first);
    store.delete(LogEntryId::new(1));
    assert!(store.flush(WAIT));
    assert_eq!(texts(&store), vec!["Second."]);
    assert_eq!(
        wav_names(&directory),
        vec![format!("{}.wav", store.entries()[0].id.get())]
    );
    assert_eq!(samples(&store, first), None);
    drop(store);
    assert_eq!(texts(&open(&directory)), vec!["Second."]);
}

#[test]
fn a_retry_replaces_the_words_only() {
    let directory = TempDir::new();
    let store = open(&directory);
    record(&store, "Old words.");
    record(&store, "Newer.");
    let before = store.entries()[1].clone();
    store.apply_retry(before.id, "new words".into(), "New words.".into());
    assert!(store.flush(WAIT));
    let after = store.entries()[1].clone();
    assert_eq!(
        after,
        LogEntry {
            heard: "new words".into(),
            text: "New words.".into(),
            ..before.clone()
        },
        "the id, date, outcome, duration and place stay"
    );
    assert!(samples(&store, after.id).is_some());
    drop(store);
    assert_eq!(open(&directory).entries()[1], after);
}

#[test]
fn a_retry_never_changes_what_kind_of_dictation_it_was() {
    let directory = TempDir::new();
    let store = open(&directory);
    let mut recorder = store.recorder();
    recorder.record(RunLogDraft {
        heard: "press enter".into(),
        text: String::new(),
        outcome: RunLogOutcome::Inserted,
        samples: tone(16),
    });
    recorder.record(draft("Words.", RunLogOutcome::Inserted, tone(16)));
    assert!(store.flush(WAIT));
    let entries = store.entries();
    let (words, command) = (entries[0].clone(), entries[1].clone());

    store.apply_retry(words.id, "press enter".into(), String::new());
    store.apply_retry(command.id, "some words".into(), "Some words.".into());
    store.apply_retry(words.id, " \u{200B}\n".into(), String::new());
    store.apply_retry(LogEntryId::new(7), "nobody".into(), "Nobody.".into());
    assert!(store.flush(WAIT));
    assert_eq!(store.entries(), vec![words.clone(), command.clone()]);

    store.apply_retry(command.id, "press enter please".into(), String::new());
    assert!(store.flush(WAIT));
    assert_eq!(
        store.entries()[1].heard,
        "press enter please",
        "a command stays a command"
    );
}

#[test]
fn a_failed_transcription_retried_has_words_that_were_never_pasted() {
    let directory = TempDir::new();
    let store = open(&directory);
    store.recorder().record(RunLogDraft {
        heard: String::new(),
        text: String::new(),
        outcome: RunLogOutcome::TranscriptionFailed,
        samples: tone(16),
    });
    assert!(store.flush(WAIT));
    let id = store.entries()[0].id;
    store.apply_retry(id, "   ".into(), String::new());
    assert!(store.flush(WAIT));
    assert_eq!(
        store.entries()[0].outcome,
        RunLogOutcome::TranscriptionFailed,
        "nothing heard: unchanged"
    );
    store.apply_retry(id, "found words".into(), "Found words.".into());
    assert!(store.flush(WAIT));
    let entry = &store.entries()[0];
    assert_eq!(
        (entry.text.as_str(), entry.outcome),
        ("Found words.", RunLogOutcome::InsertionFailed)
    );
}

#[test]
fn clear_removes_everything_and_tells_the_caller() {
    let directory = TempDir::new();
    let store = open(&directory);
    record(&store, "One.");
    record(&store, "Two.");
    let heard: Arc<Mutex<Vec<usize>>> = Arc::default();
    let sink = heard.clone();
    store.subscribe(move |entries| sink.lock().unwrap().push(entries.len()));
    fs::write(
        history(&directory).join(".index.json.1.2.0.tmp"),
        b"left by a crash",
    )
    .unwrap();

    let (sender, receiver) = mpsc::channel();
    store.clear(move |cleared| sender.send(cleared).unwrap());
    assert!(store.entries().is_empty(), "empty as soon as it is asked");
    assert_eq!(receiver.recv_timeout(WAIT).unwrap(), Cleared::Everything);
    assert!(store.flush(WAIT));
    assert!(directory.names("history").is_empty());
    assert_eq!(heard.lock().unwrap().last(), Some(&0));

    record(&store, "After.");
    assert_eq!(texts(&store), vec!["After."]);
}

#[test]
fn clear_drops_what_was_asked_before_it() {
    let directory = TempDir::new();
    let store = open(&directory);
    record(&store, "Saved earlier.");
    let saved = store.entries()[0].id;

    // Hold the writer inside a listener, so everything below is queued before any of it runs.
    let (release, held) = mpsc::channel::<()>();
    let held = Mutex::new(Some(held));
    store.subscribe(move |_| {
        if let Some(held) = held.lock().unwrap().take() {
            let _ = held.recv_timeout(WAIT);
        }
    });
    let mut recorder = store.recorder();
    for n in 0..3 {
        recorder.record(draft(
            &format!("Before {n}."),
            RunLogOutcome::Inserted,
            tone(16_000),
        ));
    }
    let (sender, before_clear) = mpsc::channel();
    store.samples(saved, move |s| sender.send(s).unwrap());
    let (sender, cleared) = mpsc::channel();
    store.clear(move |c| sender.send(c).unwrap());
    assert!(store.entries().is_empty());
    recorder.record(draft("After.", RunLogOutcome::Inserted, tone(16)));
    release.send(()).unwrap();

    assert_eq!(
        before_clear.recv_timeout(WAIT).unwrap(),
        None,
        "asked before the clear: dropped"
    );
    assert_eq!(cleared.recv_timeout(WAIT).unwrap(), Cleared::Everything);
    assert!(store.flush(WAIT));
    assert_eq!(texts(&store), vec!["After."]);
    assert_eq!(wav_names(&directory).len(), 1);
}

#[test]
fn ids_are_never_reused_across_a_clear() {
    let directory = TempDir::new();
    let store = open(&directory);
    record(&store, "Before.");
    let before = store.entries()[0].id;
    assert_eq!(clear(&store), Cleared::Everything);
    record(&store, "After.");
    assert!(store.entries()[0].id.get() > before.get());
}

#[test]
fn a_subscriber_hears_the_list_at_once_and_after_every_change() {
    let directory = TempDir::new();
    let store = open(&directory);
    record(&store, "Already here.");
    let heard: Arc<Mutex<Vec<Vec<String>>>> = Arc::default();
    let sink = heard.clone();
    store.subscribe(move |entries| {
        sink.lock()
            .unwrap()
            .push(entries.iter().map(|e| e.text.clone()).collect())
    });
    record(&store, "New.");
    let id = store.entries()[1].id;
    store.delete(id);
    assert!(store.flush(WAIT));
    assert_eq!(
        *heard.lock().unwrap(),
        vec![
            vec!["Already here.".to_owned()],
            vec!["New.".into(), "Already here.".into()],
            vec!["New.".into()]
        ]
    );
}

// MARK: The files

#[test]
fn the_files_are_the_stated_format() {
    let directory = TempDir::new();
    let store = open(&directory);
    store.recorder().record(RunLogDraft {
        heard: "invented words".into(),
        text: "Invented words.".into(),
        outcome: RunLogOutcome::InsertionFailed,
        samples: vec![0.0, 1.0, -1.0, 2.0, f32::NAN, 0.5],
    });
    assert!(store.flush(WAIT));
    let entry = store.entries()[0].clone();
    let date_ms = entry.date.duration_since(UNIX_EPOCH).unwrap().as_millis() as u64;
    assert_eq!(
        index(&directory),
        json!({ "version": 1, "entries": [{
            "id": entry.id.get(), "date_ms": date_ms, "heard": "invented words", "text": "Invented words.",
            "outcome": "insertion_failed", "duration_ms": 0 }] })
    );
    assert!(entry.id.get() >= date_ms);

    let wav = fs::read(history(&directory).join(format!("{}.wav", entry.id.get()))).unwrap();
    let mut expected = Vec::new();
    expected.extend_from_slice(b"RIFF");
    expected.extend_from_slice(&(36u32 + 12).to_le_bytes());
    expected.extend_from_slice(b"WAVEfmt ");
    expected.extend_from_slice(&16u32.to_le_bytes());
    expected.extend_from_slice(&1u16.to_le_bytes());
    expected.extend_from_slice(&1u16.to_le_bytes());
    expected.extend_from_slice(&16_000u32.to_le_bytes());
    expected.extend_from_slice(&32_000u32.to_le_bytes());
    expected.extend_from_slice(&2u16.to_le_bytes());
    expected.extend_from_slice(&16u16.to_le_bytes());
    expected.extend_from_slice(b"data");
    expected.extend_from_slice(&12u32.to_le_bytes());
    for value in [0i16, 32_767, -32_767, 32_767, 0, 16_384] {
        expected.extend_from_slice(&value.to_le_bytes());
    }
    assert_eq!(wav, expected);
}

#[test]
fn every_outcome_is_written_by_its_name() {
    let directory = TempDir::new();
    let store = open(&directory);
    let outcomes = [
        (RunLogOutcome::Inserted, "inserted"),
        (RunLogOutcome::LeftOnClipboard, "left_on_clipboard"),
        (RunLogOutcome::InsertionFailed, "insertion_failed"),
        (RunLogOutcome::TranscriptionFailed, "transcription_failed"),
    ];
    for (outcome, _) in outcomes {
        store.recorder().record(draft("Words.", outcome, tone(16)));
    }
    assert!(store.flush(WAIT));
    let written: Vec<Value> = index(&directory)["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["outcome"].clone())
        .collect();
    let expected: Vec<Value> = outcomes.iter().rev().map(|(_, name)| json!(name)).collect();
    assert_eq!(written, expected);
    drop(store);
    let outcomes_read: Vec<RunLogOutcome> = open(&directory)
        .entries()
        .iter()
        .map(|e| e.outcome)
        .collect();
    assert_eq!(
        outcomes_read,
        outcomes.iter().rev().map(|(o, _)| *o).collect::<Vec<_>>()
    );
}

/// A WAV file built by hand, as another tool might write one.
fn wav(format: (u16, u16, u32, u16, u16), extra: &[u8], data: &[u8]) -> Vec<u8> {
    let (audio_format, channels, rate, block, bits) = format;
    let mut fmt = Vec::new();
    fmt.extend_from_slice(&audio_format.to_le_bytes());
    fmt.extend_from_slice(&channels.to_le_bytes());
    fmt.extend_from_slice(&rate.to_le_bytes());
    fmt.extend_from_slice(&(rate * u32::from(block)).to_le_bytes());
    fmt.extend_from_slice(&block.to_le_bytes());
    fmt.extend_from_slice(&bits.to_le_bytes());
    let mut body = b"WAVE".to_vec();
    body.extend_from_slice(b"fmt ");
    body.extend_from_slice(&(fmt.len() as u32).to_le_bytes());
    body.extend_from_slice(&fmt);
    body.extend_from_slice(extra);
    body.extend_from_slice(b"data");
    body.extend_from_slice(&(data.len() as u32).to_le_bytes());
    body.extend_from_slice(data);
    let mut file = b"RIFF".to_vec();
    file.extend_from_slice(&(body.len() as u32).to_le_bytes());
    file.extend_from_slice(&body);
    file
}

/// One entry on disk whose audio is replaced by `audio`; the store reopened over it.
fn with_audio(audio: &[u8]) -> (TempDir, RunLogStore, LogEntryId) {
    let directory = TempDir::new();
    let store = open(&directory);
    record(&store, "Words.");
    let id = store.entries()[0].id;
    drop(store);
    fs::write(history(&directory).join(format!("{}.wav", id.get())), audio).unwrap();
    let store = open(&directory);
    (directory, store, id)
}

#[test]
fn reading_audio_skips_chunks_it_does_not_use() {
    const MONO: (u16, u16, u32, u16, u16) = (1, 1, 16_000, 2, 16);
    let mut data = Vec::new();
    for value in [32_767i16, -32_767, 0] {
        data.extend_from_slice(&value.to_le_bytes());
    }
    let mut list = b"LIST".to_vec();
    list.extend_from_slice(&3u32.to_le_bytes());
    list.extend_from_slice(b"abc\0");
    let (_directory, store, id) = with_audio(&wav(MONO, &list, &data));
    assert_eq!(samples(&store, id), Some(vec![1.0, -1.0, 0.0]));
}

#[test]
fn audio_in_another_format_or_cut_short_reads_as_nothing() {
    let data = [0u8, 0, 1, 0];
    let mut truncated = wav((1, 1, 16_000, 2, 16), &[], &data);
    truncated.truncate(truncated.len() - 1);
    let cases = vec![
        wav((1, 2, 16_000, 4, 16), &[], &data),
        wav((1, 1, 44_100, 2, 16), &[], &data),
        wav((1, 1, 16_000, 1, 8), &[], &data),
        wav((3, 1, 16_000, 4, 32), &[], &data),
        wav((1, 1, 16_000, 2, 16), &[], &[0, 0, 1]),
        truncated,
        b"RIFF\0\0\0\0WAVE".to_vec(),
        b"not a wav file".to_vec(),
        Vec::new(),
    ];
    for audio in cases {
        let (_directory, store, id) = with_audio(&audio);
        assert_eq!(store.entries().len(), 1, "the entry is kept");
        assert_eq!(samples(&store, id), None, "{audio:?}");
    }
}

// MARK: Reading the directory

#[test]
fn an_unreadable_index_is_deleted_with_its_audio() {
    let cases: Vec<&[u8]> = vec![
        b"not json",
        br#"{"version":1,"entries":[{"id":"#,
        br#"{"version":2,"entries":[]}"#,
        b"",
        br#"{"version":1,"entries":[{"id":5,"date_ms":5,"heard":"","text":"","outcome":"pasted","duration_ms":0}]}"#,
        br#"{"version":1,"entries":[{"id":0,"date_ms":5,"heard":"","text":"","outcome":"inserted","duration_ms":0}]}"#,
        br#"{"version":1,"entries":[{"id":5,"date_ms":5,"heard":"","text":"","outcome":"inserted","duration_ms":0},
                                     {"id":5,"date_ms":6,"heard":"","text":"","outcome":"inserted","duration_ms":0}]}"#,
        br#"{"version":1,"entries":[{"id":5,"date_ms":5,"heard":"","outcome":"inserted","duration_ms":0}]}"#,
    ];
    for contents in cases {
        let directory = TempDir::new();
        let store = open(&directory);
        record(&store, "One.");
        record(&store, "Two.");
        drop(store);
        fs::write(history(&directory).join("index.json"), contents).unwrap();
        let reopened = open(&directory);
        assert!(
            reopened.entries().is_empty(),
            "{:?}",
            String::from_utf8_lossy(contents)
        );
        assert!(
            directory.names("history").is_empty(),
            "the index is deleted, and the audio it named goes with it"
        );
        record(&reopened, "Three.");
        assert_eq!(texts(&reopened), vec!["Three."]);
    }
}

#[test]
fn orphaned_audio_and_temporary_files_are_removed_when_it_opens() {
    let directory = TempDir::new();
    let store = open(&directory);
    record(&store, "Kept.");
    let kept = format!("{}.wav", store.entries()[0].id.get());
    drop(store);
    for name in [
        "12345.wav",
        ".index.json.9.9.0.tmp",
        ".12345.wav.9.9.0.tmp",
        "notes.txt",
    ] {
        fs::write(history(&directory).join(name), b"x").unwrap();
    }
    let reopened = open(&directory);
    assert_eq!(texts(&reopened), vec!["Kept."]);
    let mut expected = vec![kept, "index.json".to_owned(), "notes.txt".to_owned()];
    expected.sort();
    assert_eq!(
        directory.names("history"),
        expected,
        "only Sorello's own leftovers are removed"
    );
}

#[test]
fn an_entry_whose_audio_is_gone_is_dropped() {
    let directory = TempDir::new();
    let store = open(&directory);
    record(&store, "Lost.");
    record(&store, "Kept.");
    let lost = store.entries()[1].id;
    drop(store);
    fs::remove_file(history(&directory).join(format!("{}.wav", lost.get()))).unwrap();
    let reopened = open(&directory);
    assert_eq!(texts(&reopened), vec!["Kept."]);
    assert_eq!(
        index(&directory)["entries"].as_array().unwrap().len(),
        1,
        "the index is written again"
    );
}

#[test]
fn an_index_of_more_than_twenty_keeps_the_newest_twenty() {
    let directory = TempDir::new();
    fs::create_dir_all(history(&directory)).unwrap();
    let entries: Vec<Value> = (1..=25u64)
        .rev()
        .map(|id| {
            fs::write(history(&directory).join(format!("{id}.wav")), b"x").unwrap();
            json!({ "id": id, "date_ms": id, "heard": "", "text": format!("{id}"), "outcome": "inserted", "duration_ms": 0 })
        })
        .collect();
    fs::write(
        history(&directory).join("index.json"),
        serde_json::to_vec(&json!({ "version": 1, "entries": entries })).unwrap(),
    )
    .unwrap();
    let store = open(&directory);
    assert_eq!(
        texts(&store),
        (6..=25u64)
            .rev()
            .map(|id| id.to_string())
            .collect::<Vec<_>>()
    );
    assert_eq!(wav_names(&directory).len(), 20);
    record(&store, "Newest.");
    assert!(store.entries()[0].id.get() > 25);
}

#[test]
fn an_empty_log_has_no_index() {
    let directory = TempDir::new();
    let store = open(&directory);
    record(&store, "Only.");
    store.delete(store.entries()[0].id);
    assert!(store.flush(WAIT));
    assert!(directory.names("history").is_empty());
}

#[test]
fn it_writes_only_inside_its_directory() {
    let directory = TempDir::new();
    let store = open(&directory);
    for n in 0..3 {
        record(&store, &format!("Entry {n}."));
    }
    assert_eq!(directory.names(""), vec!["history"]);
    assert_eq!(directory.names("history").len(), 4);
}

#[cfg(unix)]
#[test]
fn an_index_that_cannot_be_opened_is_kept_for_later() {
    if !support::permissions_are_enforced() {
        return;
    }
    let directory = TempDir::new();
    let store = open(&directory);
    record(&store, "Earlier.");
    drop(store);
    let path = history(&directory).join("index.json");
    support::set_mode(&path, 0o000);
    let store = open(&directory);
    assert!(store.entries().is_empty());
    record(&store, "Refused.");
    assert_eq!(
        wav_names(&directory).len(),
        1,
        "nothing is written while the index cannot be opened"
    );
    support::set_mode(&path, 0o600);
    record(&store, "Later.");
    assert_eq!(texts(&store), vec!["Later.", "Earlier."]);
}

#[cfg(unix)]
#[test]
fn a_clear_that_cannot_delete_says_so_and_shows_what_is_left() {
    if !support::permissions_are_enforced() {
        return;
    }
    let directory = TempDir::new();
    let store = open(&directory);
    record(&store, "Stuck.");
    support::set_mode(&history(&directory), 0o500);
    assert_eq!(clear(&store), Cleared::SomeFilesRemain);
    assert!(store.flush(WAIT));
    assert_eq!(texts(&store), vec!["Stuck."]);
    support::set_mode(&history(&directory), 0o700);
    assert_eq!(clear(&store), Cleared::Everything);
    assert!(store.entries().is_empty());
}

#[test]
fn flush_reports_when_everything_asked_has_finished() {
    let directory = TempDir::new();
    let store = RunLogStore::open(directory.path(), true, Diagnostics::silent());
    let mut recorder = store.recorder();
    recorder.record(draft("Long.", RunLogOutcome::Inserted, tone(16_000 * 60)));
    assert!(store.flush(WAIT));
    assert_eq!(store.entries()[0].duration, Duration::from_secs(60));
}

// MARK: Never panics

#[test]
fn no_index_or_audio_makes_the_store_panic() {
    let mut generator = Generator::new(0x0100_6106);
    for round in 0..150 {
        let directory = TempDir::new();
        fs::create_dir_all(history(&directory)).unwrap();
        let length = generator.below(160);
        let mut bytes = generator.bytes(length);
        if round % 2 == 0 {
            let mut start = br#"{"version":1,"entries":[{"id":3,"date_ms":"#.to_vec();
            start.append(&mut bytes);
            bytes = start;
        }
        fs::write(history(&directory).join("index.json"), &bytes).unwrap();
        let mut audio = b"RIFF\x24\0\0\0WAVEfmt ".to_vec();
        let length = generator.below(80);
        audio.extend((0..length).map(|_| generator.next() as u8));
        fs::write(history(&directory).join("3.wav"), &audio).unwrap();
        let store = open(&directory);
        for entry in store.entries() {
            let _ = samples(&store, entry.id);
        }
        let _ = samples(&store, LogEntryId::new(3));
        record(&store, "Still works.");
        assert_eq!(store.entries()[0].text, "Still works.");
    }
}

// MARK: Crashes, later versions and limits

/// The diagnostics recorded, by their `Debug` form, which is all an event can be read as.
fn recording_diagnostics() -> (Diagnostics, Arc<Mutex<Vec<String>>>) {
    let heard: Arc<Mutex<Vec<String>>> = Arc::default();
    let sink = heard.clone();
    let diagnostics =
        Diagnostics::new(move |event| sink.lock().unwrap().push(format!("{event:?}")));
    (diagnostics, heard)
}

#[test]
fn a_log_half_cleared_by_a_crash_is_finished_when_it_opens() {
    // A clear deletes the index first. A crash after that leaves audio (and perhaps a temporary file) with nothing
    // naming it; the next launch must finish the clear, not show or keep any of it.
    let directory = TempDir::new();
    let store = open(&directory);
    for n in 0..3 {
        record(&store, &format!("Entry {n}."));
    }
    let first = store.entries()[2].id;
    drop(store);
    fs::remove_file(history(&directory).join("index.json")).unwrap();
    fs::remove_file(history(&directory).join(format!("{}.wav", first.get()))).unwrap();
    fs::write(
        history(&directory).join(".index.json.1.2.0.tmp"),
        b"{\"version\":1,\"entries\":[",
    )
    .unwrap();

    let reopened = open(&directory);
    assert!(reopened.entries().is_empty());
    assert!(
        directory.names("history").is_empty(),
        "no audio or transcript outlives the clear"
    );
    record(&reopened, "After.");
    assert_eq!(texts(&reopened), vec!["After."]);
}

#[test]
fn a_crash_after_the_index_named_a_new_entry_leaves_the_evicted_audio_to_be_removed() {
    // The index is written before the evicted entry's audio is deleted. A crash between the two leaves 21 audio
    // files for 20 entries; the extra one is removed when the log opens.
    let directory = TempDir::new();
    let store = open(&directory);
    for n in 0..21 {
        record(&store, &format!("Entry {n}."));
    }
    let kept: Vec<String> = store
        .entries()
        .iter()
        .map(|e| format!("{}.wav", e.id.get()))
        .collect();
    drop(store);
    let evicted = history(&directory).join("1.wav");
    fs::write(&evicted, wav((1, 1, 16_000, 2, 16), &[], &[0, 0])).unwrap();
    let reopened = open(&directory);
    assert_eq!(reopened.entries().len(), 20);
    let mut expected = kept;
    expected.sort();
    assert_eq!(wav_names(&directory), expected);
}

#[test]
fn an_index_from_a_later_version_with_an_added_field_loads() {
    // A later version that adds a name keeps `version: 1` (the contract raises it only when a meaning changes), so
    // this version must read such a file, and its audio, which may carry a longer format chunk and more chunks.
    let directory = TempDir::new();
    fs::create_dir_all(history(&directory)).unwrap();
    let index = json!({
        "version": 1,
        "written_by": "a later version",
        "entries": [{ "id": 7, "date_ms": 7, "heard": "invented", "text": "Invented.", "outcome": "inserted",
                      "duration_ms": 0, "pinned": true }]
    });
    fs::write(
        history(&directory).join("index.json"),
        serde_json::to_vec(&index).unwrap(),
    )
    .unwrap();
    // WAVEFORMATEX: the 16 bytes of PCMWAVEFORMAT and a zero `cbSize`; then the data; then a trailing chunk.
    let mut audio = b"RIFF\0\0\0\0WAVEfmt ".to_vec();
    audio.extend_from_slice(&18u32.to_le_bytes());
    for field in [1u16, 1] {
        audio.extend_from_slice(&field.to_le_bytes());
    }
    audio.extend_from_slice(&16_000u32.to_le_bytes());
    audio.extend_from_slice(&32_000u32.to_le_bytes());
    for field in [2u16, 16, 0] {
        audio.extend_from_slice(&field.to_le_bytes());
    }
    audio.extend_from_slice(b"data");
    audio.extend_from_slice(&2u32.to_le_bytes());
    audio.extend_from_slice(&32_767i16.to_le_bytes());
    audio.extend_from_slice(b"LIST\x01\0\0\0x\0");
    fs::write(history(&directory).join("7.wav"), &audio).unwrap();

    let store = open(&directory);
    assert_eq!(texts(&store), vec!["Invented."]);
    assert_eq!(samples(&store, LogEntryId::new(7)), Some(vec![1.0]));
}

#[test]
fn the_largest_id_in_an_index_does_not_stop_the_log() {
    // An id cannot be raised past u64::MAX. A hand-edited index may hold that id; the writer must go on working
    // (no file content may make the store panic), refusing only what it cannot name.
    let directory = TempDir::new();
    fs::create_dir_all(history(&directory)).unwrap();
    let index = json!({ "version": 1, "entries": [{ "id": u64::MAX, "date_ms": 1, "heard": "", "text": "Last.",
                                                    "outcome": "inserted", "duration_ms": 0 }] });
    fs::write(
        history(&directory).join("index.json"),
        serde_json::to_vec(&index).unwrap(),
    )
    .unwrap();
    fs::write(
        history(&directory).join(format!("{}.wav", u64::MAX)),
        wav((1, 1, 16_000, 2, 16), &[], &[0, 0]),
    )
    .unwrap();
    let (diagnostics, heard) = recording_diagnostics();
    let store = RunLogStore::open(directory.path(), true, diagnostics);
    assert!(store.flush(WAIT));
    store
        .recorder()
        .record(draft("Refused.", RunLogOutcome::Inserted, tone(16)));
    assert!(store.flush(WAIT), "the writer is still running");
    assert_eq!(
        texts(&store),
        vec!["Last."],
        "nothing is saved under a reused id"
    );
    assert!(
        heard
            .lock()
            .unwrap()
            .iter()
            .any(|e| e == "RunLogAudioNotSaved"),
        "the refusal is recorded"
    );
    store.delete(LogEntryId::new(u64::MAX));
    assert!(store.flush(WAIT));
    assert!(store.entries().is_empty());
}

#[test]
fn a_clear_leaves_files_it_does_not_own_and_says_everything_went() {
    // Opening the log leaves a file it does not own alone; a clear must do the same, and must not report that
    // something remains because of a folder that was never Sorello's.
    let directory = TempDir::new();
    let store = open(&directory);
    record(&store, "One.");
    fs::write(history(&directory).join("notes.txt"), b"x").unwrap();
    fs::create_dir(history(&directory).join("folder")).unwrap();
    fs::write(
        history(&directory).join(".12.wav.1.2.0.tmp"),
        b"left by a crash",
    )
    .unwrap();
    assert_eq!(clear(&store), Cleared::Everything);
    assert!(store.flush(WAIT));
    assert!(store.entries().is_empty());
    assert_eq!(directory.names("history"), vec!["folder", "notes.txt"]);
}

#[test]
fn a_recording_as_long_as_the_capture_limit_plays_back() {
    let directory = TempDir::new();
    let store = open(&directory);
    let limit = sorello_core::timing::CAPTURE_LIMIT;
    assert!(RunLogStore::LONGEST_RECORDING >= limit);
    let count = usize::try_from(limit.as_secs()).unwrap() * 16_000;
    store
        .recorder()
        .record(draft("Long.", RunLogOutcome::Inserted, vec![0.25; count]));
    assert!(store.flush(WAIT));
    let id = store.entries()[0].id;
    assert_eq!(store.entries()[0].duration, limit);
    assert_eq!(samples(&store, id).map(|s| s.len()), Some(count));
}

#[test]
fn a_recording_longer_than_the_log_keeps_is_not_saved() {
    // Whatever the store writes it must be able to read back; a recording past the bound is refused whole.
    let directory = TempDir::new();
    let (diagnostics, heard) = recording_diagnostics();
    let store = RunLogStore::open(directory.path(), true, diagnostics);
    let count = usize::try_from(RunLogStore::LONGEST_RECORDING.as_secs()).unwrap() * 16_000 + 1;
    store.recorder().record(draft(
        "Too long.",
        RunLogOutcome::Inserted,
        vec![0.0; count],
    ));
    assert!(store.flush(WAIT));
    assert!(store.entries().is_empty());
    assert!(directory.names("history").is_empty());
    assert!(
        heard
            .lock()
            .unwrap()
            .iter()
            .any(|e| e == "RunLogAudioNotSaved")
    );
}

#[cfg(unix)]
#[test]
fn a_clear_asked_while_an_operation_runs_hides_what_that_operation_found() {
    use std::io::Write as _;
    use std::process::Command;
    use std::thread;

    // Two entries on disk, then the index replaced by a pipe holding the same bytes, so the writer's first read
    // waits inside the operation until this test writes into it.
    let directory = TempDir::new();
    let store = open(&directory);
    record(&store, "One.");
    record(&store, "Two.");
    drop(store);
    let index_path = history(&directory).join("index.json");
    let index_bytes = fs::read(&index_path).unwrap();
    fs::remove_file(&index_path).unwrap();
    assert!(
        Command::new("mkfifo")
            .arg(&index_path)
            .status()
            .unwrap()
            .success()
    );

    let store = RunLogStore::open(directory.path(), true, Diagnostics::silent());
    // Opening a pipe to write returns only once a reader has opened it: then the writer is inside its read.
    let (sender, opened) = mpsc::channel();
    let path = index_path.clone();
    thread::spawn(move || {
        let _ = sender.send(fs::OpenOptions::new().write(true).open(path));
    });
    let mut pipe = opened.recv_timeout(WAIT).unwrap().unwrap();

    let heard: Arc<Mutex<Vec<usize>>> = Arc::default();
    let sink = heard.clone();
    store.subscribe(move |entries| sink.lock().unwrap().push(entries.len()));
    let (sender, cleared) = mpsc::channel();
    store.clear(move |c| sender.send(c).unwrap());
    pipe.write_all(&index_bytes).unwrap();
    drop(pipe);

    assert_eq!(cleared.recv_timeout(WAIT).unwrap(), Cleared::Everything);
    assert!(store.flush(WAIT));
    let heard = heard.lock().unwrap().clone();
    assert!(!heard.is_empty());
    assert!(
        heard.iter().all(|&n| n == 0),
        "once a clear is asked, no one is shown what it clears: {heard:?}"
    );
    assert!(store.entries().is_empty());
    assert!(directory.names("history").is_empty());
}

// MARK: The writer's life

#[test]
fn the_writer_finishes_what_was_asked_and_ends_when_the_store_and_its_recorders_are_dropped() {
    let directory = TempDir::new();
    let store = open(&directory);
    let mut recorder = store.recorder();
    // The listener lives on the writer's thread: it is dropped when the writer ends.
    let (alive, ended) = mpsc::channel::<()>();
    store.subscribe(move |_| {
        let _ = &alive;
    });
    drop(store);
    // A recorder alone keeps the log going.
    recorder.record(draft("Kept.", RunLogOutcome::Inserted, tone(1_600)));
    drop(recorder);
    assert_eq!(
        ended.recv_timeout(WAIT),
        Err(mpsc::RecvTimeoutError::Disconnected),
        "the writer ended"
    );
    let reopened = open(&directory);
    assert_eq!(
        texts(&reopened),
        ["Kept."],
        "what was asked before the drop was saved"
    );
}

#[test]
fn a_callback_that_panics_does_not_stop_the_log_and_is_recorded() {
    let directory = TempDir::new();
    let (diagnostics, heard) = recording_diagnostics();
    let store = RunLogStore::open(directory.path(), true, diagnostics);
    assert!(store.flush(WAIT));
    let calls = Arc::new(Mutex::new(0));
    let counted = calls.clone();
    store.subscribe(move |_| {
        *counted.lock().unwrap() += 1;
        panic!("a listener's own bug");
    });
    let lists: Arc<Mutex<Vec<usize>>> = Arc::default();
    let sink = lists.clone();
    store.subscribe(move |entries| sink.lock().unwrap().push(entries.len()));
    store.samples(LogEntryId::new(1), |_| panic!("a done callback's own bug"));
    store.clear(|_| panic!("a clear callback's own bug"));
    record(&store, "Still kept.");
    assert_eq!(texts(&store), ["Still kept."]);
    assert_eq!(
        *calls.lock().unwrap(),
        1,
        "a listener that panicked is not called again"
    );
    assert_eq!(
        *lists.lock().unwrap(),
        [0, 1],
        "the other listener goes on hearing"
    );
    assert_eq!(
        heard
            .lock()
            .unwrap()
            .iter()
            .filter(|e| *e == "RunLogCallbackPanicked")
            .count(),
        3
    );
}
