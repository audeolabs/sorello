//! The Run Log screen through the app's public way in (`Sorello::main`) over the simulated platform and real
//! stores in a scratch folder: what the screen shows for the entries on disk, and what each of its actions does to
//! the store (read again from disk) and to the screen's next value.
//!
//! Entries are put on disk before the app starts by the Run Log's own recorder, with synthetic audio and invented
//! text. The tests that transcribe need `SORELLO_MODEL_DIR` and `SORELLO_GOLDEN_DIR` and are skipped loudly
//! without them.

mod support;

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, PoisonError, mpsc};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use sorello_app::Window;
use sorello_app::simulated::simulated;
use sorello_chunk::{Chunk, HeardWord};
use sorello_core::{Diagnostics, ReleaseOrigin, RunLog, RunLogDraft, RunLogOutcome, Trigger};
use sorello_dictionary::{BiasGraph, Tokenizer};
use sorello_engine::{Cancel, Model, Recognise, RecogniseError};
use sorello_persistence::{LogEntry, MacroStore, RunLogStore, Settings, SettingsStore};
use sorello_ui::main_window::MainAction;
use sorello_ui::pill::{PillValue, Waiting};
use sorello_ui::screens::run_log::{
    Activity, EntryId, Outcome, RunLogAction, RunLogRow, RunLogValue, Words,
};
use sorello_ui::status::ModelStatus;
use sorello_win_shell::{AudioOut, PlayEnd, PlaybackFailure, to_pcm16};

use sorello_text::{CursorContext, DictationStyle, TextRules};
use support::{PATIENCE, Recording, Running, Scratch};

/// How long an action takes to show; bounds a hung app thread.
const SOON: Duration = Duration::from_secs(5);

/// One entry to put on disk: invented words, how it ended, and a synthetic recording of `seconds` at one level, so
/// the speaker can tell which entry it was given.
struct Seed {
    heard: &'static str,
    text: &'static str,
    outcome: RunLogOutcome,
    samples: Vec<f32>,
}

fn seed(
    heard: &'static str,
    text: &'static str,
    outcome: RunLogOutcome,
    seconds: f64,
    level: f32,
) -> Seed {
    Seed {
        heard,
        text,
        outcome,
        samples: vec![level; (seconds * 16_000.0).round() as usize],
    }
}

/// Saves `seeds` in order (the last is the newest) through the Run Log's recorder, as the session would, and waits
/// for them to reach the disk.
fn put_on_disk(data: &Path, seeds: Vec<Seed>) {
    let log = RunLogStore::open(data, true, Diagnostics::silent());
    let mut recorder = log.recorder();
    for seed in seeds {
        recorder.record(RunLogDraft {
            heard: seed.heard.to_owned(),
            text: seed.text.to_owned(),
            outcome: seed.outcome,
            samples: seed.samples,
        });
    }
    assert!(log.flush(SOON), "the seeded entries were not written");
}

/// The Run Log on disk, read by a store opened afresh.
fn on_disk(data: &Path) -> Vec<LogEntry> {
    let log = RunLogStore::open(data, true, Diagnostics::silent());
    let (sender, lists) = mpsc::channel();
    log.subscribe(move |entries| {
        let _ = sender.send(entries.to_vec());
    });
    lists
        .recv_timeout(SOON)
        .unwrap_or_else(|error| panic!("the Run Log did not list its entries: {error}"))
}

/// Turns the "Keep a Run Log" setting on disk to `keeping`.
fn keep_run_log(data: &Path, keeping: bool) {
    let (mut settings, _) = SettingsStore::open(data, Diagnostics::silent());
    settings
        .update(|settings| settings.keep_run_log = keeping)
        .expect("the settings were saved");
}

/// The app on `data` over a simulated platform whose speaker is `speaker`, when given.
fn start(data: &Path, speaker: Option<Arc<dyn AudioOut>>) -> Running {
    let (mut platform, simulation) = simulated(None);
    if let Some(speaker) = speaker {
        platform.speaker = speaker;
    }
    support::start(data, platform, simulation)
}

/// The Run Log as the main window last showed it.
fn shown(surface: &Recording) -> Option<RunLogValue> {
    surface.last_main().map(|main| main.run_log)
}

/// Waits until the Run Log shown satisfies `done`, and returns it; fails with what was shown otherwise.
fn wait_for(surface: &Recording, what: &str, done: impl Fn(&RunLogValue) -> bool) -> RunLogValue {
    let met = surface.wait(SOON, |surface| {
        shown(surface).is_some_and(|value| done(&value))
    });
    let value = shown(surface);
    assert!(met, "{what}: the Run Log shows {value:?}");
    value.unwrap_or_else(|| unreachable!())
}

/// The rows of an On value.
fn rows(value: &RunLogValue) -> &[RunLogRow] {
    match value {
        RunLogValue::On { entries, .. } => entries,
        RunLogValue::Off => panic!("the Run Log is off"),
    }
}

/// Waits until the Run Log shows `count` rows.
fn wait_rows(surface: &Recording, count: usize) -> Vec<RunLogRow> {
    let value = wait_for(
        surface,
        &format!("{count} rows"),
        |value| matches!(value, RunLogValue::On { entries, .. } if entries.len() == count),
    );
    rows(&value).to_vec()
}

fn act(running: &Running, action: RunLogAction) {
    running.app.main(MainAction::RunLog(action));
}

/// The id the UI names an entry by.
fn ui_id(entry: &LogEntry) -> EntryId {
    EntryId(entry.id.get())
}

fn activity(value: &RunLogValue, id: EntryId) -> Option<Activity> {
    rows(value)
        .iter()
        .find(|row| row.id == id)
        .map(|row| row.activity)
}

fn seconds_since_epoch(time: SystemTime) -> i64 {
    match time.duration_since(UNIX_EPOCH) {
        Ok(after) => after.as_secs() as i64,
        Err(before) => -(before.duration().as_secs_f64().ceil() as i64),
    }
}

/// Every Run Log value the main window was given, in order.
fn history(surface: &Recording) -> Vec<RunLogValue> {
    surface
        .shown()
        .into_iter()
        .filter_map(|shown| match shown {
            support::Shown::Main(main) => Some(main.run_log),
            _ => None,
        })
        .collect()
}

#[test]
fn each_entry_is_shown_newest_first_with_its_words_outcome_length_and_date() {
    let data = Scratch::new("run-log-rows");
    put_on_disk(
        &data.0,
        vec![
            seed("", "", RunLogOutcome::TranscriptionFailed, 0.4, 0.1),
            seed("press enter", "", RunLogOutcome::Inserted, 2.4, 0.2),
            seed(
                "the tide is low",
                "The tide is low.",
                RunLogOutcome::LeftOnClipboard,
                2.6,
                0.3,
            ),
            seed(
                "bring the map",
                "Bring the map.",
                RunLogOutcome::InsertionFailed,
                1.0,
                0.4,
            ),
            seed(
                "the kettle sings",
                "The kettle sings.",
                RunLogOutcome::Inserted,
                61.6,
                0.5,
            ),
        ],
    );
    let stored = on_disk(&data.0);
    assert_eq!(stored.len(), 5);

    let before = seconds_since_epoch(SystemTime::now());
    let running = start(&data.0, None);
    // Ruling U1: the offset is the one the UI thread read when a window last came forward.
    running.app.window_shown(Window::Main(None), 19_800);
    let value = wait_for(
        &running.surface,
        "five rows at +5:30",
        |value| matches!(value, RunLogValue::On { entries, utc_offset: 19_800, .. } if entries.len() == 5),
    );
    let after = seconds_since_epoch(SystemTime::now());
    let RunLogValue::On {
        entries,
        now,
        confirming_clear,
        ..
    } = &value
    else {
        unreachable!()
    };
    assert!(
        (before..=after + 1).contains(now),
        "now is {now}, not between {before} and {after}"
    );
    assert!(!confirming_clear);

    let expected = [
        (
            Words::Text("The kettle sings.".to_owned()),
            Outcome::Pasted,
            62,
        ),
        (
            Words::Text("Bring the map.".to_owned()),
            Outcome::CouldNotPaste,
            1,
        ),
        (
            Words::Text("The tide is low.".to_owned()),
            Outcome::LeftOnClipboard,
            3,
        ),
        (
            Words::CommandOnly {
                heard: "press enter".to_owned(),
            },
            Outcome::Pasted,
            2,
        ),
        (Words::None, Outcome::CouldNotTranscribe, 0),
    ];
    assert_eq!(entries.len(), expected.len());
    for ((row, entry), (words, outcome, seconds)) in entries.iter().zip(&stored).zip(expected) {
        assert_eq!(
            row.id,
            ui_id(entry),
            "newest first, as the store lists them"
        );
        assert_eq!(row.words, words, "{row:?}");
        assert_eq!(row.outcome, outcome, "{row:?}");
        assert_eq!(
            row.duration_seconds, seconds,
            "rounded to the nearest second: {row:?}"
        );
        assert_eq!(row.saved_at, seconds_since_epoch(entry.date), "{row:?}");
        assert_eq!(row.activity, Activity::Idle, "{row:?}");
    }
    running.app.quit();
}

#[test]
fn at_most_twenty_entries_are_shown_the_newest() {
    let data = Scratch::new("run-log-twenty");
    put_on_disk(
        &data.0,
        (0..21)
            .map(|n| {
                seed(
                    "a heron waits",
                    "A heron waits.",
                    RunLogOutcome::Inserted,
                    0.5,
                    n as f32 / 100.0,
                )
            })
            .collect(),
    );
    let stored = on_disk(&data.0);
    let running = start(&data.0, None);
    let rows = wait_rows(&running.surface, stored.len().min(20));
    assert_eq!(rows.len(), 20);
    let ids: Vec<EntryId> = rows.iter().map(|row| row.id).collect();
    let newest: Vec<EntryId> = stored.iter().take(20).map(ui_id).collect();
    assert_eq!(ids, newest);
    running.app.quit();
}

#[test]
fn off_shows_off_and_turn_on_keeps_a_run_log_again() {
    let data = Scratch::new("run-log-off");
    put_on_disk(
        &data.0,
        vec![seed(
            "a quiet morning",
            "A quiet morning.",
            RunLogOutcome::Inserted,
            1.0,
            0.2,
        )],
    );
    keep_run_log(&data.0, false);
    let running = start(&data.0, None);
    wait_for(&running.surface, "off", |value| *value == RunLogValue::Off);

    act(&running, RunLogAction::TurnOn);
    // Turning it off deleted nothing: the entry is there again.
    let rows = wait_rows(&running.surface, 1);
    assert_eq!(rows[0].words, Words::Text("A quiet morning.".to_owned()));
    running.app.quit();

    let (settings, _) = SettingsStore::open(&data.0, Diagnostics::silent());
    assert!(settings.settings().keep_run_log, "Turn On was not saved");
}

#[test]
fn delete_removes_the_entry_from_the_screen_and_the_disk() {
    let data = Scratch::new("run-log-delete");
    put_on_disk(
        &data.0,
        vec![
            seed(
                "first light",
                "First light.",
                RunLogOutcome::Inserted,
                1.0,
                0.1,
            ),
            seed(
                "second wind",
                "Second wind.",
                RunLogOutcome::Inserted,
                1.0,
                0.2,
            ),
        ],
    );
    let stored = on_disk(&data.0);
    let running = start(&data.0, None);
    wait_rows(&running.surface, 2);

    act(&running, RunLogAction::Delete(ui_id(&stored[0])));
    let rows = wait_rows(&running.surface, 1);
    assert_eq!(rows[0].id, ui_id(&stored[1]));

    // An entry the log does not have (a stale row) changes nothing.
    act(
        &running,
        RunLogAction::Delete(EntryId(stored[0].id.get() + 1000)),
    );
    running.app.quit();

    let left = on_disk(&data.0);
    assert_eq!(
        left.iter().map(|e| e.id).collect::<Vec<_>>(),
        [stored[1].id]
    );
}

#[test]
fn clear_all_asks_first_and_can_be_dismissed() {
    let data = Scratch::new("run-log-clear");
    put_on_disk(
        &data.0,
        vec![
            seed("one", "One.", RunLogOutcome::Inserted, 1.0, 0.1),
            seed("two", "Two.", RunLogOutcome::LeftOnClipboard, 1.0, 0.2),
        ],
    );
    let running = start(&data.0, None);
    wait_rows(&running.surface, 2);
    let confirming = |value: &RunLogValue| {
        matches!(
            value,
            RunLogValue::On {
                confirming_clear: true,
                ..
            }
        )
    };

    // Confirming what was never asked (a stale dialog) clears nothing.
    act(&running, RunLogAction::ConfirmClearAll);
    act(&running, RunLogAction::AskClearAll);
    let value = wait_for(&running.surface, "asking", confirming);
    assert_eq!(
        rows(&value).len(),
        2,
        "a clear nobody confirmed removed entries"
    );

    act(&running, RunLogAction::DismissClearAll);
    let value = wait_for(&running.surface, "dismissed", |value| !confirming(value));
    assert_eq!(rows(&value).len(), 2, "dismissing cleared entries");

    act(&running, RunLogAction::AskClearAll);
    wait_for(&running.surface, "asking again", confirming);
    act(&running, RunLogAction::ConfirmClearAll);
    let value = wait_for(
        &running.surface,
        "cleared",
        |value| matches!(value, RunLogValue::On { entries, confirming_clear: false, .. } if entries.is_empty()),
    );
    assert_eq!(rows(&value).len(), 0);
    running.app.quit();

    assert!(
        on_disk(&data.0).is_empty(),
        "the clear did not reach the disk"
    );
}

#[test]
fn copy_puts_the_words_on_the_clipboard_and_changes_neither_the_log_nor_the_screen() {
    let data = Scratch::new("run-log-copy");
    put_on_disk(
        &data.0,
        vec![seed(
            "pale blue",
            "Pale blue.",
            RunLogOutcome::Inserted,
            1.0,
            0.1,
        )],
    );
    let stored = on_disk(&data.0);
    let running = start(&data.0, None);
    let before = wait_rows(&running.surface, 1);
    act(&running, RunLogAction::Copy(ui_id(&stored[0])));
    assert!(
        running.simulation.wait_copied(1, SOON),
        "nothing was copied"
    );
    assert_eq!(running.simulation.copied(), ["Pale blue."]);
    // An action queued after it has been handled once it shows.
    act(&running, RunLogAction::AskClearAll);
    let value = wait_for(&running.surface, "asking", |value| {
        matches!(
            value,
            RunLogValue::On {
                confirming_clear: true,
                ..
            }
        )
    });
    assert_eq!(rows(&value), before.as_slice());
    running.app.quit();
    assert_eq!(on_disk(&data.0), stored);
}

/// Whether `played` is `kept` after the Run Log's 16-bit file: the same length, each sample within one step.
fn same_recording(played: &[i16], kept: &[i16]) -> bool {
    played.len() == kept.len()
        && played
            .iter()
            .zip(kept)
            .all(|(a, b)| (i32::from(*a) - i32::from(*b)).abs() <= 1)
}

/// A speaker that plays until it is stopped, and keeps what it was given.
#[derive(Default)]
struct HeldSpeaker {
    plays: Mutex<Vec<Played>>,
    changed: Condvar,
    /// How long it takes to stop once asked, as a device can.
    stopping: Duration,
}

#[derive(Clone, Debug)]
struct Played {
    pcm: Vec<i16>,
    stopped: bool,
}

impl HeldSpeaker {
    fn plays(&self) -> Vec<Played> {
        self.plays
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    fn wait(&self, done: impl Fn(&[Played]) -> bool) -> Vec<Played> {
        let plays = self.plays.lock().unwrap_or_else(PoisonError::into_inner);
        let (plays, _) = self
            .changed
            .wait_timeout_while(plays, SOON, |plays| !done(plays))
            .unwrap_or_else(PoisonError::into_inner);
        plays.clone()
    }
}

impl AudioOut for HeldSpeaker {
    fn play(
        &self,
        pcm: Vec<i16>,
        stop: &AtomicBool,
        started: &mut dyn FnMut(),
    ) -> Result<PlayEnd, PlaybackFailure> {
        let index = {
            let mut plays = self.plays.lock().unwrap_or_else(PoisonError::into_inner);
            plays.push(Played {
                pcm,
                stopped: false,
            });
            plays.len() - 1
        };
        self.changed.notify_all();
        started();
        while !stop.load(Ordering::Acquire) {
            std::thread::sleep(Duration::from_millis(2));
        }
        std::thread::sleep(self.stopping);
        self.plays.lock().unwrap_or_else(PoisonError::into_inner)[index].stopped = true;
        self.changed.notify_all();
        Ok(PlayEnd::Stopped)
    }
}

#[test]
fn play_plays_the_entrys_recording_until_stopped_or_another_is_played() {
    let data = Scratch::new("run-log-play");
    let seeds = vec![
        seed("low tide", "Low tide.", RunLogOutcome::Inserted, 0.5, 0.25),
        seed(
            "high tide",
            "High tide.",
            RunLogOutcome::Inserted,
            0.75,
            -0.5,
        ),
    ];
    let pcm: Vec<Vec<i16>> = seeds.iter().map(|seed| to_pcm16(&seed.samples)).collect();
    put_on_disk(&data.0, seeds);
    let stored = on_disk(&data.0);
    let (older, newer) = (ui_id(&stored[1]), ui_id(&stored[0]));
    let speaker = Arc::new(HeldSpeaker::default());
    let running = start(&data.0, Some(speaker.clone()));
    wait_rows(&running.surface, 2);

    act(&running, RunLogAction::Play(older));
    let value = wait_for(&running.surface, "older playing", |value| {
        activity(value, older) == Some(Activity::Playing)
    });
    assert_eq!(activity(&value, newer), Some(Activity::Idle));
    let plays = speaker.wait(|plays| !plays.is_empty());
    assert_eq!(plays.len(), 1);
    assert!(
        same_recording(&plays[0].pcm, &pcm[0]),
        "the speaker was not given the older entry's recording"
    );

    // Another entry's Play stops the first.
    act(&running, RunLogAction::Play(newer));
    let value = wait_for(&running.surface, "newer playing", |value| {
        activity(value, newer) == Some(Activity::Playing)
    });
    assert_eq!(activity(&value, older), Some(Activity::Idle));
    let plays = speaker.wait(|plays| plays.len() == 2 && plays[0].stopped);
    assert!(plays[0].stopped, "the older entry went on playing");
    assert!(
        same_recording(&plays[1].pcm, &pcm[1]),
        "the speaker was not given the newer entry's recording"
    );
    assert!(!plays[1].stopped);

    act(&running, RunLogAction::StopPlayback);
    wait_for(&running.surface, "nothing playing", |value| {
        rows(value).iter().all(|row| row.activity == Activity::Idle)
    });
    assert!(
        speaker.wait(|plays| plays[1].stopped)[1].stopped,
        "Stop did not stop the speaker"
    );
    running.app.quit();
}

/// An entry played again just after it was stopped, before the speaker has finished stopping it, is shown playing,
/// and Stop stops it: the end of the playback stopped is not taken for the end of the new one.
#[test]
fn an_entry_played_again_while_its_last_playback_stops_shows_playing_and_stop_stops_it() {
    let data = Scratch::new("run-log-play-again");
    put_on_disk(
        &data.0,
        vec![seed(
            "a long swell",
            "A long swell.",
            RunLogOutcome::Inserted,
            0.5,
            0.25,
        )],
    );
    let id = ui_id(&on_disk(&data.0)[0]);
    let speaker = Arc::new(HeldSpeaker {
        stopping: Duration::from_millis(300),
        ..HeldSpeaker::default()
    });
    let running = start(&data.0, Some(speaker.clone()));
    wait_rows(&running.surface, 1);
    act(&running, RunLogAction::Play(id));
    wait_for(&running.surface, "playing", |value| {
        activity(value, id) == Some(Activity::Playing)
    });
    assert_eq!(speaker.wait(|plays| plays.len() == 1).len(), 1);

    act(&running, RunLogAction::StopPlayback);
    act(&running, RunLogAction::Play(id));
    // The new playback starts once the one stopped has ended, and so after its end was reported.
    assert_eq!(
        speaker.wait(|plays| plays.len() == 2).len(),
        2,
        "the entry was not played again"
    );
    // Once a later action shows, every report sent before it has been handled.
    act(&running, RunLogAction::AskClearAll);
    wait_for(&running.surface, "asked to clear", |value| {
        matches!(
            value,
            RunLogValue::On {
                confirming_clear: true,
                ..
            }
        )
    });
    act(&running, RunLogAction::DismissClearAll);
    let value = wait_for(&running.surface, "clear dismissed", |value| {
        matches!(
            value,
            RunLogValue::On {
                confirming_clear: false,
                ..
            }
        )
    });
    assert_eq!(
        activity(&value, id),
        Some(Activity::Playing),
        "the entry plays again, but its row does not say so"
    );

    act(&running, RunLogAction::StopPlayback);
    wait_for(&running.surface, "nothing playing", |value| {
        activity(value, id) == Some(Activity::Idle)
    });
    assert!(
        speaker.wait(|plays| plays[1].stopped)[1].stopped,
        "Stop did not stop the new playback"
    );
    running.app.quit();
}

/// Play on one entry and then at once on another plays only the other: the first one's recording, read after the
/// second Play, is not played.
#[test]
fn an_entry_played_and_another_at_once_plays_only_the_other() {
    let data = Scratch::new("run-log-play-other-at-once");
    let seeds = vec![
        seed("low tide", "Low tide.", RunLogOutcome::Inserted, 0.5, 0.25),
        seed(
            "high tide",
            "High tide.",
            RunLogOutcome::Inserted,
            0.75,
            -0.5,
        ),
    ];
    let pcm: Vec<Vec<i16>> = seeds.iter().map(|seed| to_pcm16(&seed.samples)).collect();
    put_on_disk(&data.0, seeds);
    let stored = on_disk(&data.0);
    let (older, newer) = (ui_id(&stored[1]), ui_id(&stored[0]));
    let speaker = Arc::new(HeldSpeaker::default());
    let running = start(&data.0, Some(speaker.clone()));
    wait_rows(&running.surface, 2);
    // The app thread is held inside its next drawing, so both Plays wait in its inbox together and the first one's
    // recording arrives after the second Play.
    running.surface.hold();
    act(&running, RunLogAction::AskClearAll);
    assert!(
        running.surface.wait_held(SOON),
        "the app thread did not draw"
    );
    act(&running, RunLogAction::Play(older));
    act(&running, RunLogAction::Play(newer));
    running.surface.release();
    let value = wait_for(&running.surface, "newer playing", |value| {
        activity(value, newer) == Some(Activity::Playing)
    });
    assert_eq!(activity(&value, older), Some(Activity::Idle));
    speaker.wait(|plays| !plays.is_empty());
    // Once a later action shows, the older recording has arrived and been dealt with.
    act(&running, RunLogAction::DismissClearAll);
    wait_for(&running.surface, "clear dismissed", |value| {
        matches!(
            value,
            RunLogValue::On {
                confirming_clear: false,
                ..
            }
        )
    });
    let plays = speaker.plays();
    assert_eq!(
        plays.len(),
        1,
        "the speaker was given {} recordings",
        plays.len()
    );
    assert!(
        same_recording(&plays[0].pcm, &pcm[1]),
        "the speaker was not given the newer entry's recording"
    );
    running.app.quit();
}

/// Play, Retry and Delete for an entry that is gone (a stale screen) change nothing: no sound, no activity, nothing
/// on disk; the entries that are there still play.
#[test]
fn actions_on_an_entry_that_is_gone_change_nothing() {
    let data = Scratch::new("run-log-gone");
    let seeds = vec![seed("a reed", "A reed.", RunLogOutcome::Inserted, 0.5, 0.3)];
    let pcm = to_pcm16(&seeds[0].samples);
    put_on_disk(&data.0, seeds);
    let before = on_disk(&data.0);
    let there = ui_id(&before[0]);
    let gone = EntryId(before[0].id.get() + 1000);
    let speaker = Arc::new(HeldSpeaker::default());
    let running = start(&data.0, Some(speaker.clone()));
    wait_rows(&running.surface, 1);

    for action in [
        RunLogAction::Play(gone),
        RunLogAction::Retry(gone),
        RunLogAction::Delete(gone),
    ] {
        act(&running, action);
    }
    // Actions are handled in order: once the entry that is there plays, the three before it have been.
    act(&running, RunLogAction::Play(there));
    wait_for(&running.surface, "the entry playing", |value| {
        activity(value, there) == Some(Activity::Playing)
    });
    let plays = speaker.wait(|plays| !plays.is_empty());
    assert_eq!(plays.len(), 1, "something else was played: {plays:?}");
    assert!(same_recording(&plays[0].pcm, &pcm));
    act(&running, RunLogAction::StopPlayback);
    let value = wait_for(&running.surface, "nothing playing", |value| {
        rows(value).iter().all(|row| row.activity == Activity::Idle)
    });
    assert_eq!(rows(&value).len(), 1);
    running.app.quit();
    let after = on_disk(&data.0);
    assert_eq!(after.len(), 1);
    assert_eq!(
        (after[0].id, &after[0].text),
        (before[0].id, &before[0].text)
    );
}

#[test]
fn deleting_the_entry_playing_stops_it_and_a_finished_one_shows_idle() {
    let data = Scratch::new("run-log-play-delete");
    put_on_disk(
        &data.0,
        vec![
            seed("a bell", "A bell.", RunLogOutcome::Inserted, 0.5, 0.1),
            seed("a gong", "A gong.", RunLogOutcome::Inserted, 0.5, 0.2),
        ],
    );
    let stored = on_disk(&data.0);
    let speaker = Arc::new(HeldSpeaker::default());
    let running = start(&data.0, Some(speaker.clone()));
    wait_rows(&running.surface, 2);
    let playing = ui_id(&stored[0]);
    act(&running, RunLogAction::Play(playing));
    wait_for(&running.surface, "playing", |value| {
        activity(value, playing) == Some(Activity::Playing)
    });
    speaker.wait(|plays| !plays.is_empty());
    act(&running, RunLogAction::Delete(playing));
    let rows = wait_rows(&running.surface, 1);
    assert_eq!(rows[0].activity, Activity::Idle);
    assert!(
        speaker.wait(|plays| plays[0].stopped)[0].stopped,
        "the deleted entry went on playing"
    );
    running.app.quit();
    assert_eq!(speaker.plays().len(), 1);

    // The simulated platform's own speaker plays to the end at once: Playing is shown, then Idle again.
    let data = Scratch::new("run-log-play-finish");
    put_on_disk(
        &data.0,
        vec![seed("a drum", "A drum.", RunLogOutcome::Inserted, 0.5, 0.3)],
    );
    let id = ui_id(&on_disk(&data.0)[0]);
    let running = start(&data.0, None);
    wait_rows(&running.surface, 1);
    act(&running, RunLogAction::Play(id));
    wait_for(&running.surface, "played to the end", |value| {
        activity(value, id) == Some(Activity::Idle)
    });
    assert!(
        running.surface.wait(SOON, |surface| {
            history(surface).iter().any(|value| {
                matches!(value, RunLogValue::On { .. })
                    && activity(value, id) == Some(Activity::Playing)
            }) && shown(surface).is_some_and(|value| activity(&value, id) == Some(Activity::Idle))
        }),
        "the entry was never shown playing, or did not go back to idle: {:?}",
        history(&running.surface)
    );
    running.app.quit();
}

#[test]
fn a_retry_without_the_model_shows_transcribing_then_leaves_the_entry_as_it_was() {
    let data = Scratch::new("run-log-retry-no-model");
    put_on_disk(
        &data.0,
        vec![seed(
            "a long road",
            "A long road.",
            RunLogOutcome::Inserted,
            1.0,
            0.1,
        )],
    );
    let stored = on_disk(&data.0);
    let id = ui_id(&stored[0]);
    let running = start(&data.0, None);
    let before = wait_rows(&running.surface, 1);
    act(&running, RunLogAction::Retry(id));
    assert!(
        running.surface.wait(SOON, |surface| {
            history(surface).iter().any(|value| {
                matches!(value, RunLogValue::On { .. })
                    && activity(value, id) == Some(Activity::Retrying)
            })
        }),
        "the entry was never shown being transcribed again"
    );
    let value = wait_for(&running.surface, "the retry given up", |value| {
        activity(value, id) == Some(Activity::Idle)
    });
    assert_eq!(rows(&value), before.as_slice());
    running.app.quit();
    assert_eq!(on_disk(&data.0), stored);
}

/// With the model: an entry whose transcription failed is transcribed again with today's rules (a macro saved
/// after it was recorded), its words replaced on the screen and on disk, and its outcome become a paste that
/// failed (a retry pastes nothing).
#[test]
fn a_retry_transcribes_the_recording_again_with_todays_rules() {
    let test = "a_retry_transcribes_the_recording_again_with_todays_rules";
    let Some((model_dir, golden)) = support::model_and_golden(test) else {
        return;
    };
    let data = Scratch::new("run-log-retry");
    support::install_model(&data.0, &model_dir);
    let heard = support::heard(&golden, "short");
    let log = RunLogStore::open(&data.0, true, Diagnostics::silent());
    let mut recorder = log.recorder();
    recorder.record(RunLogDraft {
        heard: String::new(),
        text: String::new(),
        outcome: RunLogOutcome::TranscriptionFailed,
        samples: support::clip(&golden, "short"),
    });
    assert!(log.flush(SOON));
    drop((recorder, log));
    {
        let (mut macros, _) = MacroStore::open(&data.0, Diagnostics::silent());
        macros
            .add(&heard, "Macro text.")
            .expect("the macro was saved");
    }
    let id = ui_id(&on_disk(&data.0)[0]);

    let running = start(&data.0, None);
    assert_eq!(
        running.surface.wait_model(PATIENCE),
        Some(ModelStatus::Ready)
    );
    let before = wait_rows(&running.surface, 1);
    assert_eq!(before[0].words, Words::None);
    act(&running, RunLogAction::Retry(id));
    assert!(
        running
            .surface
            .wait(PATIENCE, |surface| shown(surface).is_some_and(|value| {
                rows(&value)[0].words == Words::Text("Macro text.".to_owned())
                    && rows(&value)[0].activity == Activity::Idle
            })),
        "the retry's words were not shown: {:?}",
        shown(&running.surface)
    );
    assert!(
        history(&running.surface)
            .iter()
            .any(|value| matches!(value, RunLogValue::On { .. })
                && activity(value, id) == Some(Activity::Retrying)),
        "the entry was never shown being transcribed again"
    );
    assert_eq!(
        rows(&shown(&running.surface).unwrap_or(RunLogValue::Off))[0].outcome,
        Outcome::CouldNotPaste
    );
    running.app.quit();

    let entries = on_disk(&data.0);
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].heard, heard);
    assert_eq!(entries[0].text, "Macro text.");
    assert_eq!(entries[0].outcome, RunLogOutcome::InsertionFailed);
}

/// The real model, whose every chunk waits at a gate for a ticket the test gives, so a test decides how many chunks
/// are recognised and what the model thread has been sent before each, however fast the model is.
struct Gated {
    model: Model,
    gate: Arc<Gate>,
}

/// Lets through as many chunks as it has been given tickets for, and counts the chunks waiting at it.
#[derive(Default)]
struct Gate {
    /// The tickets not yet used, and the chunks waiting.
    state: Mutex<(usize, usize)>,
    changed: Condvar,
}

impl Gate {
    /// Waits for a ticket and uses it; bounded, so a test that never gives one fails instead of hanging.
    fn pass(&self) {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        state.1 += 1;
        self.changed.notify_all();
        let (mut state, _) = self
            .changed
            .wait_timeout_while(state, PATIENCE, |(tickets, _)| *tickets == 0)
            .unwrap_or_else(PoisonError::into_inner);
        state.0 = state.0.saturating_sub(1);
        state.1 -= 1;
        self.changed.notify_all();
    }

    /// Waits, at most `limit`, until a chunk is waiting at the gate. True when one is.
    fn wait_for_a_chunk(&self, limit: Duration) -> bool {
        let state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        let (state, _) = self
            .changed
            .wait_timeout_while(state, limit, |(_, waiting)| *waiting == 0)
            .unwrap_or_else(PoisonError::into_inner);
        state.1 > 0
    }

    /// Waits, at most `limit`, until no chunk is waiting at the gate: those let through have gone on. True when none
    /// is.
    fn wait_for_none(&self, limit: Duration) -> bool {
        let state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        let (state, _) = self
            .changed
            .wait_timeout_while(state, limit, |(_, waiting)| *waiting > 0)
            .unwrap_or_else(PoisonError::into_inner);
        state.1 == 0
    }

    /// Lets `chunks` more chunks through.
    fn allow(&self, chunks: usize) {
        self.state.lock().unwrap_or_else(PoisonError::into_inner).0 += chunks;
        self.changed.notify_all();
    }
}

impl Recognise for Gated {
    fn chunk_words(
        &self,
        chunk: &Chunk,
        graph: Option<&BiasGraph>,
        cancel: &Cancel,
    ) -> Result<Vec<HeardWord>, RecogniseError> {
        self.gate.pass();
        self.model.chunk_words(chunk, graph, cancel)
    }

    fn tokenizer(&self) -> &Arc<Tokenizer> {
        self.model.tokenizer()
    }
}

/// With the model (ruling E20): a dictation made while a long recording is being transcribed again waits behind at
/// most one chunk of it. The model is held at a gate: the retry's first chunk waits there while the dictation is
/// spoken and released, then two chunks are let through, the retry's first and whichever comes next. The dictation
/// is pasted with the retry's other three chunks still held, so the order does not depend on how fast the model is.
#[test]
fn a_retry_of_a_long_recording_does_not_hold_up_a_dictation() {
    let test = "a_retry_of_a_long_recording_does_not_hold_up_a_dictation";
    let Some((model_dir, golden)) = support::model_and_golden(test) else {
        return;
    };
    let data = Scratch::new("run-log-retry-turns");
    support::install_model(&data.0, &model_dir);
    // About 51 s: four 15 s chunks, so after the dictation has waited behind the first, three are left.
    let long = support::clip(&golden, "long_passage");
    let log = RunLogStore::open(&data.0, true, Diagnostics::silent());
    let mut recorder = log.recorder();
    recorder.record(RunLogDraft {
        heard: String::new(),
        text: String::new(),
        outcome: RunLogOutcome::TranscriptionFailed,
        samples: long,
    });
    // Writing 51 s of audio in a debug build can take longer than an ordinary action.
    assert!(log.flush(PATIENCE), "the long recording was not written");
    drop((recorder, log));
    let stored = on_disk(&data.0);
    assert_eq!(
        stored.len(),
        1,
        "the long recording was not kept: {stored:?}"
    );
    let id = ui_id(&stored[0]);

    let gate = Arc::new(Gate::default());
    let running = {
        let gate = Arc::clone(&gate);
        support::start_recognising(&data.0, move |model| {
            Box::new(Gated {
                model,
                gate: Arc::clone(&gate),
            })
        })
    };
    assert_eq!(
        running.surface.wait_model(PATIENCE),
        Some(ModelStatus::Ready)
    );
    wait_rows(&running.surface, 1);
    act(&running, RunLogAction::Retry(id));
    assert!(
        gate.wait_for_a_chunk(PATIENCE),
        "the retry's first chunk never reached the model"
    );

    // The dictation is spoken and released while the model is busy with the retry's first chunk.
    let short = support::clip(&golden, "short");
    running.simulation.speak(short.clone());
    let pressed = Instant::now();
    assert!(running.simulation.press(Trigger::HoldPressed, pressed));
    assert!(running.simulation.wait_heard(SOON));
    assert!(running.simulation.press(
        Trigger::HoldReleased(ReleaseOrigin::KeyUp),
        pressed + support::duration(&short)
    ));
    assert!(
        running.surface.wait(SOON, |s| matches!(
            s.pills().last(),
            Some(PillValue::Waiting(Waiting::Transcribing))
        )),
        "the dictation is not waiting for its text: {:?}",
        running.surface.pills()
    );
    // Once the capture has closed, the session has the recording's end and hands it to the engine at once; the
    // margin covers that hand-over on the session's thread. Only the session is waited for here, never the model,
    // and the gate holds the retry meanwhile, so a longer margin costs only time: it is wide because a hand-over
    // later than the margin fails the test after `PATIENCE`, on a loaded machine, for no fault of the app.
    assert!(
        running.simulation.wait_microphone_closed(SOON),
        "the capture did not end"
    );
    std::thread::sleep(Duration::from_secs(2));
    gate.allow(2);

    assert!(
        running.simulation.wait_pasted(1, PATIENCE),
        "the dictation was not pasted: the chunk after the retry's first was not the dictation's"
    );
    let retried = |value: &RunLogValue| {
        rows(value)
            .iter()
            .find(|row| row.id == id)
            .is_some_and(|row| row.activity == Activity::Idle && row.words != Words::None)
    };
    assert!(
        shown(&running.surface)
            .is_some_and(|value| activity(&value, id) == Some(Activity::Retrying)),
        "the retry ended before the dictation was pasted: {:?}",
        shown(&running.surface)
    );
    gate.allow(3);
    assert!(
        running.surface.wait(PATIENCE, |surface| shown(surface)
            .is_some_and(|value| retried(&value))),
        "the retry did not finish: {:?}",
        shown(&running.surface)
    );
    running.app.quit();
}

/// How long a test watches the gate for a chunk that must not come. A chunk of a retry still alive reaches the gate as
/// soon as the one before it is let through, so a wait of this length sees it on any machine this suite runs on; on
/// one slower still, the test can only pass wrongly, never fail wrongly.
const NOTHING_MORE: Duration = Duration::from_secs(10);

/// A data folder with the model installed and `count` entries on disk, each holding `long_passage` (about 51 s, four
/// 15 s chunks), and the ids the screen names them by, newest first.
fn long_entries(
    name: &str,
    model_dir: &Path,
    golden: &Path,
    count: usize,
) -> (Scratch, Vec<EntryId>) {
    let data = Scratch::new(name);
    support::install_model(&data.0, model_dir);
    let long = support::clip(golden, "long_passage");
    let log = RunLogStore::open(&data.0, true, Diagnostics::silent());
    let mut recorder = log.recorder();
    for _ in 0..count {
        recorder.record(RunLogDraft {
            heard: String::new(),
            text: String::new(),
            outcome: RunLogOutcome::TranscriptionFailed,
            samples: long.clone(),
        });
    }
    // Writing 51 s of audio in a debug build can take longer than an ordinary action.
    assert!(log.flush(PATIENCE), "the long recordings were not written");
    drop((recorder, log));
    let ids: Vec<EntryId> = on_disk(&data.0).iter().map(ui_id).collect();
    assert_eq!(ids.len(), count, "the long recordings were not kept");
    (data, ids)
}

/// The app on `data` with every chunk the model is given held at a gate, once the model is ready and the Run Log
/// shows `rows` rows.
fn start_gated(data: &Path, rows: usize) -> (Arc<Gate>, Running) {
    let gate = Arc::new(Gate::default());
    let running = {
        let gate = Arc::clone(&gate);
        support::start_recognising(data, move |model| {
            Box::new(Gated {
                model,
                gate: Arc::clone(&gate),
            })
        })
    };
    assert_eq!(
        running.surface.wait_model(PATIENCE),
        Some(ModelStatus::Ready)
    );
    wait_rows(&running.surface, rows);
    (gate, running)
}

/// With the model (ruling A39): deleting an entry while it is transcribed again stops its retry. The retry's first
/// chunk is held at the gate while the entry is deleted; once that chunk has been let through and has gone on, nothing
/// more of the recording reaches the model.
#[test]
fn deleting_an_entry_stops_its_retry() {
    let test = "deleting_an_entry_stops_its_retry";
    let Some((model_dir, golden)) = support::model_and_golden(test) else {
        return;
    };
    let (data, ids) = long_entries("run-log-delete-retrying", &model_dir, &golden, 1);
    let (gate, running) = start_gated(&data.0, 1);
    act(&running, RunLogAction::Retry(ids[0]));
    assert!(
        gate.wait_for_a_chunk(PATIENCE),
        "the retry's first chunk never reached the model"
    );
    act(&running, RunLogAction::Delete(ids[0]));
    wait_rows(&running.surface, 0);
    gate.allow(1);
    assert!(
        gate.wait_for_none(SOON),
        "the chunk let through did not go on"
    );
    assert!(
        !gate.wait_for_a_chunk(NOTHING_MORE),
        "a deleted entry's recording is still being recognised"
    );
    running.app.quit();
}

/// With the model (ruling A39): Clear All stops every retry under way. Two entries are transcribed again, taking
/// turns at the model; with the first chunk held at the gate the log is cleared, and once that chunk is let through
/// nothing more of either recording reaches the model.
#[test]
fn clear_all_stops_every_retry_under_way() {
    let test = "clear_all_stops_every_retry_under_way";
    let Some((model_dir, golden)) = support::model_and_golden(test) else {
        return;
    };
    let (data, ids) = long_entries("run-log-clear-retrying", &model_dir, &golden, 2);
    let (gate, running) = start_gated(&data.0, 2);
    act(&running, RunLogAction::Retry(ids[0]));
    act(&running, RunLogAction::Retry(ids[1]));
    assert!(
        gate.wait_for_a_chunk(PATIENCE),
        "no retry's chunk reached the model"
    );
    wait_for(&running.surface, "both retrying", |value| {
        ids.iter()
            .all(|id| activity(value, *id) == Some(Activity::Retrying))
    });
    act(&running, RunLogAction::AskClearAll);
    act(&running, RunLogAction::ConfirmClearAll);
    wait_rows(&running.surface, 0);
    gate.allow(1);
    assert!(
        gate.wait_for_none(SOON),
        "the chunk let through did not go on"
    );
    assert!(
        !gate.wait_for_a_chunk(NOTHING_MORE),
        "a cleared entry's recording is still being recognised"
    );
    running.app.quit();
}

/// With the model: a retry composes its words in plain style with no cursor context: the transcript as the text
/// rules give it on its own (here capitalised and ended), never with the prompt tag a prompt-style dictation starts
/// with.
#[test]
fn a_retry_composes_its_words_in_plain_style_with_no_context() {
    let test = "a_retry_composes_its_words_in_plain_style_with_no_context";
    let Some((model_dir, golden)) = support::model_and_golden(test) else {
        return;
    };
    let data = Scratch::new("run-log-retry-plain");
    support::install_model(&data.0, &model_dir);
    let heard = support::heard(&golden, "short");
    let log = RunLogStore::open(&data.0, true, Diagnostics::silent());
    let mut recorder = log.recorder();
    recorder.record(RunLogDraft {
        heard: String::new(),
        text: String::new(),
        outcome: RunLogOutcome::TranscriptionFailed,
        samples: support::clip(&golden, "short"),
    });
    assert!(log.flush(SOON));
    drop((recorder, log));
    let id = ui_id(&on_disk(&data.0)[0]);
    let rules = TextRules::new(&Settings::default().rule_options(), []);
    let compose = |style| {
        rules
            .process(
                &heard,
                style,
                CursorContext {
                    before: None,
                    after: None,
                },
            )
            .text
    };
    let plain = compose(DictationStyle::Plain);
    assert_ne!(
        plain,
        compose(DictationStyle::Prompt),
        "the two styles must differ for this test to tell them apart"
    );

    let running = start(&data.0, None);
    assert_eq!(
        running.surface.wait_model(PATIENCE),
        Some(ModelStatus::Ready)
    );
    wait_rows(&running.surface, 1);
    act(&running, RunLogAction::Retry(id));
    let value = wait_for(&running.surface, "the retry's words", |value| {
        rows(value)[0].activity == Activity::Idle && rows(value)[0].words != Words::None
    });
    assert_eq!(rows(&value)[0].words, Words::Text(plain));
    running.app.quit();
}

/// With the model: Clear All, confirmed, also makes the session forget the text Paste Again would insert. Paste
/// Again pastes the dictation again before the clear, and nothing after it; the tray's Copy Last Dictation, which
/// follows the same remembered text (ruling A6), is enabled before the clear and disabled after it.
#[test]
fn clear_all_forgets_the_text_for_paste_again() {
    let test = "clear_all_forgets_the_text_for_paste_again";
    let Some((model_dir, golden)) = support::model_and_golden(test) else {
        return;
    };
    let data = Scratch::new("run-log-clear-forget");
    support::install_model(&data.0, &model_dir);
    let running = start(&data.0, None);
    assert_eq!(
        running.surface.wait_model(PATIENCE),
        Some(ModelStatus::Ready)
    );
    let short = support::clip(&golden, "short");
    running.simulation.speak(short.clone());
    let pressed = Instant::now();
    assert!(running.simulation.press(Trigger::HoldPressed, pressed));
    assert!(running.simulation.wait_heard(SOON));
    assert!(running.simulation.press(
        Trigger::HoldReleased(ReleaseOrigin::KeyUp),
        pressed + support::duration(&short)
    ));
    assert!(
        running.simulation.wait_pasted(1, PATIENCE),
        "the dictation was not pasted"
    );
    wait_rows(&running.surface, 1);
    assert!(
        running.surface.wait(SOON, |s| s
            .last_tray()
            .is_some_and(|tray| tray.has_last_dictation)),
        "the tray does not offer the dictation to copy"
    );

    // Remembered: Paste Again pastes it a second time.
    assert!(
        running
            .simulation
            .press(Trigger::PasteAgainPressed, Instant::now())
    );
    assert!(
        running.simulation.wait_pasted(2, SOON),
        "Paste Again did not paste before the clear"
    );
    let pasted = running.simulation.pasted();
    assert_eq!(pasted[1].composed, pasted[0].composed);

    act(&running, RunLogAction::AskClearAll);
    act(&running, RunLogAction::ConfirmClearAll);
    wait_rows(&running.surface, 0);
    assert!(
        running.surface.wait(SOON, |s| s
            .last_tray()
            .is_some_and(|tray| !tray.has_last_dictation)),
        "the tray still offers a dictation to copy after the clear"
    );
    assert!(
        running
            .simulation
            .press(Trigger::PasteAgainPressed, Instant::now())
    );
    assert!(
        !running
            .simulation
            .wait_pasted(3, Duration::from_millis(500)),
        "Paste Again pasted after the clear: {:?}",
        running.simulation.pasted()
    );
    running.app.quit();
    assert!(on_disk(&data.0).is_empty());
}
