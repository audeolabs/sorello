//! Quitting in every state the user can be in (the session contract's "Quitting", rulings A8,
//! S4 and W12). Each test quits the composition over a simulated platform and asserts, through what a caller can
//! observe: that `Sorello::quit` returned within its bound and said which waits it met; that what the user saw
//! pasted is in the Run Log on disk, with its audio; that nothing not yet pasted is pasted after quitting; and that
//! nothing is left running (the hook stopped first, so a press reaches nothing and Escape passes through; no
//! capture open; no handle dropped unreported).
//!
//! Quitting while idle needs nothing. Every other state needs a dictation, so the real engine: those tests need
//! `SORELLO_MODEL_DIR` and `SORELLO_GOLDEN_DIR` and are skipped loudly without them.

mod support;

use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use sorello_app::simulated::{Pasted, Simulation, Target, simulated};
use sorello_app::{
    APP_THREAD_AT_QUIT, DICTIONARY_FILE, INSERTER_AT_QUIT, MODELS_FOLDER, QuitReport,
    RUN_LOG_AT_QUIT,
};
use sorello_core::timing::{PASTE_AT_QUIT, SESSION_AT_QUIT};
use sorello_core::{InsertionContext, InsertionOutcome, ReleaseOrigin, RunLogOutcome, Trigger};
use sorello_dictionary::DictionaryStore;
use sorello_model::{MakeTransport, ModelStore, Pin, TENSOR_FILE};
use sorello_persistence::{LogEntry, RunLogStore};
use sorello_ui::main_window::MainAction;
use sorello_ui::pill::PillValue;
use sorello_ui::screens::dictionary::DictionaryAction;
use sorello_ui::setup::SetupAction;
use sorello_ui::status::{Download, ModelStatus};
use sorello_win_insertion::front_app::FrontApp;
use support::{Kept, PATIENCE, Recording, Running, Scratch};

/// The shortest bound quitting can wait out. A quit that waited out any bound took at least this, so it is the
/// threshold for "waited for nothing" and the margin above an expected wait for "and for nothing more": every mistake
/// the tests guard against adds a bound (1 s or more) or the inserter's teardown. The threshold is the contract's,
/// not this machine's speed; the test's own overhead and a loaded machine's scheduling must stay below it, as they
/// did at load averages near 100 on the Mac.
const SHORTEST_BOUND: Duration = APP_THREAD_AT_QUIT;

/// The longest quitting may take at all: each of its bounded waits run out in turn (ruling A24).
const WORST: Duration = SESSION_AT_QUIT
    .saturating_add(INSERTER_AT_QUIT)
    .saturating_add(RUN_LOG_AT_QUIT)
    .saturating_add(APP_THREAD_AT_QUIT);

/// How early a bounded wait may seem to end, measured from outside: timers' and clocks' granularity. Lower bounds
/// count only waits that begin after `quit` is called, so a slow machine can only lengthen them.
const SLACK: Duration = Duration::from_millis(50);

/// Every wait ended within its bound.
const ALL_MET: QuitReport = QuitReport {
    session_ended: true,
    inserter_idle: true,
    run_log_flushed: true,
    app_thread_ended: true,
};

/// A Notepad-like window with text before the cursor.
fn notepad() -> Target {
    Target {
        app: Some(FrontApp {
            executable: "notepad.exe".to_owned(),
            name: "Notepad".to_owned(),
        }),
        context: InsertionContext {
            before: Some("Notes:".to_owned()),
            after: Some(String::new()),
        },
        elevated: false,
    }
}

/// A data folder with the model installed, the app running on it with its model ready and Notepad in front, and the
/// golden data. `None` when the test is skipped.
fn ready_app(test: &str) -> Option<(Scratch, Running, PathBuf)> {
    let (model_dir, golden) = support::model_and_golden(test)?;
    let scratch = Scratch::new(test);
    support::install_model(&scratch.0, &model_dir);
    let (platform, simulation) = simulated(None);
    simulation.set_target(notepad());
    let running = support::start(&scratch.0, platform, simulation);
    assert_eq!(
        running.surface.wait_model(PATIENCE),
        Some(ModelStatus::Ready),
        "the installed model did not become ready"
    );
    Some((scratch, running, golden))
}

/// Holds Hold to Talk while the microphone plays `samples`, and releases it as long after the press as they last.
fn hold(simulation: &Simulation, samples: &[f32]) {
    simulation.speak(samples.to_vec());
    let pressed = Instant::now();
    assert!(simulation.press(Trigger::HoldPressed, pressed));
    assert!(
        simulation.wait_heard(Duration::from_secs(10)),
        "the microphone did not deliver the clip"
    );
    assert!(simulation.press(
        Trigger::HoldReleased(ReleaseOrigin::KeyUp),
        pressed + support::duration(samples)
    ));
}

/// What is left to look at once the app has quit.
struct Quitted {
    report: QuitReport,
    took: Duration,
    simulation: Simulation,
    surface: Recording,
    kept: Kept,
}

/// Quits, timing it. Whatever the state, it returns within the sum of its bounds.
fn quit(running: Running) -> Quitted {
    let Running {
        app,
        simulation,
        surface,
        kept,
    } = running;
    let began = Instant::now();
    let report = app.quit();
    let took = began.elapsed();
    assert!(
        took <= WORST,
        "quitting took {took:?}, past every bound: {report:?}"
    );
    Quitted {
        report,
        took,
        simulation,
        surface,
        kept,
    }
}

impl Quitted {
    /// Nothing quitting should leave: the hook stopped, so a press reaches nothing and Escape is not swallowed; no
    /// capture open once `microphone` has passed (an open in progress cannot be interrupted); no handle dropped
    /// unreported; and nothing drawn after quitting returned.
    fn assert_nothing_left(&self, microphone: Duration) {
        assert!(
            self.simulation.keyboard_stopped(),
            "the keyboard hook is still running"
        );
        assert!(
            !self.simulation.press(Trigger::HoldPressed, Instant::now()),
            "a press after quitting reached the session"
        );
        assert_eq!(
            self.simulation.escape(Instant::now()),
            None,
            "Escape after quitting was not passed through"
        );
        assert!(
            self.simulation.wait_microphone_closed(microphone),
            "a capture is still open {microphone:?} after quitting"
        );
        let drawn = self.surface.shown().len();
        thread::sleep(Duration::from_millis(100));
        assert_eq!(
            self.surface.shown().len(),
            drawn,
            "something was drawn after quitting: {:?}",
            &self.surface.shown()[drawn..]
        );
        let diagnostics = self.kept.all();
        assert!(
            !diagnostics
                .iter()
                .any(|event| event.contains("HandleDropped")),
            "an adapter dropped a handle: {diagnostics:?}"
        );
    }

    /// Nothing is pasted for `window` after quitting, on top of the `already` pastes made before it.
    fn assert_nothing_pasted_for(&self, window: Duration, already: usize) {
        assert!(
            !self.simulation.wait_pasted(already + 1, window),
            "pasted after quitting: {:?}",
            self.simulation.pasted()
        );
    }
}

/// The Run Log on disk, read by a store opened afresh.
fn run_log(data: &Path) -> (RunLogStore, Vec<LogEntry>) {
    let log = RunLogStore::open(data, true, sorello_core::Diagnostics::silent());
    let (sender, lists) = mpsc::channel();
    log.subscribe(move |entries| {
        let _ = sender.send(entries.to_vec());
    });
    let entries = lists
        .recv_timeout(Duration::from_secs(10))
        .unwrap_or_else(|error| panic!("the Run Log did not list its entries: {error}"));
    (log, entries)
}

/// The audio the Run Log on disk keeps for `entry`.
fn audio(log: &RunLogStore, entry: &LogEntry) -> Vec<f32> {
    let (sender, audio) = mpsc::channel();
    log.samples(entry.id, move |samples| {
        let _ = sender.send(samples);
    });
    audio
        .recv_timeout(Duration::from_secs(10))
        .unwrap_or_else(|error| panic!("the Run Log did not give the audio: {error}"))
        .unwrap_or_else(|| panic!("the entry has no audio"))
}

/// The pill's last value, which says what the user sees.
fn last_pill(surface: &Recording) -> Option<PillValue> {
    surface.pills().last().cloned()
}

// MARK: 1. Idle

#[test]
fn quitting_while_idle_is_prompt_and_leaves_nothing() {
    let scratch = Scratch::new("quitting_while_idle_is_prompt_and_leaves_nothing");
    let (platform, simulation) = simulated(None);
    let running = support::start(&scratch.0, platform, simulation);
    // Wait for the app to settle (no model: the engine says so), so the quit is from idle, not from start-up.
    assert!(
        running
            .surface
            .wait_model(Duration::from_secs(10))
            .is_some()
    );
    let quitted = quit(running);
    assert_eq!(quitted.report, ALL_MET);
    assert!(quitted.took < SHORTEST_BOUND, "took {:?}", quitted.took);
    quitted.assert_nothing_left(Duration::ZERO);
    assert!(quitted.simulation.pasted().is_empty());
    assert!(run_log(&scratch.0).1.is_empty());
}

// MARK: 2. A capture starting

#[test]
fn quitting_while_a_capture_starts_records_and_pastes_nothing() {
    let test = "quitting_while_a_capture_starts_records_and_pastes_nothing";
    let Some((scratch, running, golden)) = ready_app(test) else {
        return;
    };
    // An open that takes this long cannot be interrupted: the capture's thread ends only when it returns.
    let open = Duration::from_millis(600);
    running.simulation.slow_opens(open);
    running.simulation.speak(support::clip(&golden, "short"));
    assert!(
        running
            .simulation
            .press(Trigger::HoldPressed, Instant::now())
    );
    assert!(
        running.simulation.wait_opening(Duration::from_secs(5)),
        "the premise: no capture was asked for"
    );
    let quitted = quit(running);
    assert_eq!(quitted.report, ALL_MET);
    assert!(quitted.took < SHORTEST_BOUND, "took {:?}", quitted.took);
    // The capture's thread ends when its open returns, which may be up to `open` after quitting began.
    quitted.assert_nothing_left(open + SHORTEST_BOUND);
    quitted.assert_nothing_pasted_for(Duration::from_millis(500), 0);
    assert!(
        run_log(&scratch.0).1.is_empty(),
        "a dictation that never recorded was logged"
    );
}

// MARK: 3. Recording

/// Starts a recording with `press`, lets the microphone deliver a clip, and quits while still recording.
fn quit_while_recording(test: &str, press: Trigger) {
    let Some((scratch, running, golden)) = ready_app(test) else {
        return;
    };
    running.simulation.speak(support::clip(&golden, "short"));
    assert!(running.simulation.press(press, Instant::now()));
    assert!(running.simulation.wait_heard(Duration::from_secs(10)));
    assert!(
        running
            .surface
            .wait(Duration::from_secs(5), |shown| matches!(
                last_pill(shown),
                Some(PillValue::Listening(_))
            )),
        "the premise: the pill is not listening: {:?}",
        running.surface.pills()
    );
    let quitted = quit(running);
    assert_eq!(quitted.report, ALL_MET);
    assert!(quitted.took < SHORTEST_BOUND, "took {:?}", quitted.took);
    quitted.assert_nothing_left(Duration::from_secs(1));
    quitted.assert_nothing_pasted_for(Duration::from_secs(1), 0);
    assert!(
        run_log(&scratch.0).1.is_empty(),
        "a recording discarded by quitting was logged"
    );
}

#[test]
fn quitting_while_holding_to_talk_discards_the_recording() {
    quit_while_recording(
        "quitting_while_holding_to_talk_discards_the_recording",
        Trigger::HoldPressed,
    );
}

#[test]
fn quitting_while_a_toggle_records_discards_the_recording() {
    quit_while_recording(
        "quitting_while_a_toggle_records_discards_the_recording",
        Trigger::TogglePressed,
    );
}

// MARK: 4. Draining

#[test]
fn quitting_while_the_capture_drains_discards_the_dictation() {
    let test = "quitting_while_the_capture_drains_discards_the_dictation";
    let Some((scratch, running, golden)) = ready_app(test) else {
        return;
    };
    // The capture hands over its end this long after it is stopped; dropping it ends it at once.
    let drain = Duration::from_secs(4);
    running.simulation.slow_drains(drain);
    hold(&running.simulation, &support::clip(&golden, "short"));
    assert!(
        !running.simulation.wait_microphone_closed(Duration::ZERO),
        "the premise: the capture has already ended"
    );
    let quitted = quit(running);
    assert_eq!(quitted.report, ALL_MET);
    assert!(quitted.took < SHORTEST_BOUND, "took {:?}", quitted.took);
    // Dropped, not drained: well before the drain would have ended.
    quitted.assert_nothing_left(drain / 2);
    quitted.assert_nothing_pasted_for(drain + Duration::from_secs(1), 0);
    assert!(
        run_log(&scratch.0).1.is_empty(),
        "a dictation discarded by quitting was logged"
    );
}

// MARK: 5. Transcribing

#[test]
fn quitting_while_transcribing_pastes_nothing_afterwards() {
    let test = "quitting_while_transcribing_pastes_nothing_afterwards";
    let Some((scratch, running, golden)) = ready_app(test) else {
        return;
    };
    // 51 s of speech: four chunks for the engine, still recognising when the key is released.
    hold(&running.simulation, &support::clip(&golden, "long_passage"));
    // The capture has ended, so the dictation is past draining: only the engine is left.
    assert!(
        running
            .simulation
            .wait_microphone_closed(Duration::from_secs(1)),
        "the premise: the capture did not end"
    );
    assert!(
        running.simulation.pasted().is_empty() && !running.simulation.wait_pasting(Duration::ZERO),
        "the premise: the transcript was ready before quitting"
    );
    assert!(
        running
            .surface
            .wait(Duration::from_secs(5), |shown| matches!(
                last_pill(shown),
                Some(PillValue::Waiting(_))
            )),
        "the premise: the pill is not waiting for the transcript: {:?}",
        running.surface.pills()
    );
    let quitted = quit(running);
    assert_eq!(quitted.report, ALL_MET);
    assert!(quitted.took < SHORTEST_BOUND, "took {:?}", quitted.took);
    quitted.assert_nothing_left(Duration::ZERO);
    // Nothing can reach the inserter now: the session thread has ended (`session_ended`) and dropped its insertion
    // port with it. This window only shows it; it is shorter than the engine would take to finish this clip (between
    // a few seconds on an idle Mac and over a minute on a loaded one).
    quitted.assert_nothing_pasted_for(Duration::from_secs(5), 0);
    assert!(
        run_log(&scratch.0).1.is_empty(),
        "a dictation discarded by quitting was logged"
    );
}

// MARK: 6. Pasting

/// The insertion adapter's worst path to a paste's outcome (modifiers 1 s, field 0.3 s, snapshot 1 s, write 2 s,
/// second check 0.3 s), and after it to idle (Enter 0.38 s, about 1 s until the restore is due, the restore 2 s):
/// the core contract's "Quitting".
const WORST_REPORT: Duration = Duration::from_millis(4600);
const WORST_RESTORE: Duration = Duration::from_millis(3400);

/// Dictates the clip `short` into a window whose paste is under way when this returns, and gives its samples.
fn dictate_until_pasting(running: &Running, golden: &Path) -> Vec<f32> {
    let samples = support::clip(golden, "short");
    hold(&running.simulation, &samples);
    assert!(
        running.simulation.wait_pasting(PATIENCE),
        "the premise: nothing began to paste"
    );
    samples
}

/// The Run Log on disk holds one entry, the dictation of the clip `short` the inserter carried out, with its audio.
fn assert_logged(data: &Path, golden: &Path, pasted: &Pasted, samples: &[f32]) {
    let (log, entries) = run_log(data);
    assert_eq!(
        entries.len(),
        1,
        "the paste under way was not logged: {entries:?}"
    );
    assert_eq!(entries[0].outcome, RunLogOutcome::Inserted);
    assert_eq!(entries[0].heard, support::heard(golden, "short"));
    assert_eq!(entries[0].text, pasted.composed.text);
    assert_eq!(
        audio(&log, &entries[0]).len(),
        samples.len(),
        "the whole recording is kept"
    );
}

#[test]
fn quitting_while_pasting_waits_out_the_inserters_worst_path_and_logs_the_paste() {
    let test = "quitting_while_pasting_waits_out_the_inserters_worst_path_and_logs_the_paste";
    let Some((scratch, running, golden)) = ready_app(test) else {
        return;
    };
    assert!(WORST_REPORT < PASTE_AT_QUIT && WORST_RESTORE < INSERTER_AT_QUIT);
    running.simulation.slow_pastes(WORST_REPORT, WORST_RESTORE);
    let samples = dictate_until_pasting(&running, &golden);
    // While quitting waits for the paste, the hook has already stopped: keys pressed meanwhile reach nothing and are
    // not swallowed (ruling A8).
    let meanwhile = {
        let simulation = running.simulation.clone();
        thread::spawn(move || {
            thread::sleep(Duration::from_millis(300));
            (
                simulation.press(Trigger::HoldPressed, Instant::now()),
                simulation.escape(Instant::now()),
            )
        })
    };
    let quitted = quit(running);
    // It waited for the outcome (the paste is there the moment quitting returns) and for the restore (the inserter
    // was idle), and for nothing more: at most the paste's worst path, which began before quitting did.
    let pasted = quitted.simulation.pasted();
    assert_eq!(quitted.report, ALL_MET);
    assert_eq!(
        pasted.len(),
        1,
        "quitting returned before the paste's outcome"
    );
    let waited = WORST_REPORT + WORST_RESTORE;
    assert!(
        quitted.took < waited + SHORTEST_BOUND,
        "took {:?}",
        quitted.took
    );
    let (pressed, escaped) = meanwhile
        .join()
        .unwrap_or_else(|_| panic!("the presser panicked"));
    assert!(!pressed, "a press while quitting reached the session");
    assert_eq!(escaped, None, "Escape while quitting was swallowed");
    quitted.assert_nothing_left(Duration::ZERO);
    assert_eq!(pasted[0].outcome, InsertionOutcome::Inserted);
    quitted.assert_nothing_pasted_for(Duration::from_millis(500), 1);
    assert_logged(&scratch.0, &golden, &pasted[0], &samples);
}

// MARK: 7. Pasting, overrunning

#[test]
fn quitting_while_a_paste_never_reports_gives_up_on_it_within_its_bounds() {
    let test = "quitting_while_a_paste_never_reports_gives_up_on_it_within_its_bounds";
    let Some((scratch, running, golden)) = ready_app(test) else {
        return;
    };
    running.simulation.hang_pastes();
    dictate_until_pasting(&running, &golden);
    let quitted = quit(running);
    // The session gave up on the outcome 5 s after quitting began, then quitting gave up on the inserter after its own
    // wait, and did not wait for the inserter's teardown (10 s more here); the Run Log and the app thread were prompt.
    assert_eq!(
        quitted.report,
        QuitReport {
            inserter_idle: false,
            ..ALL_MET
        }
    );
    let waited = PASTE_AT_QUIT + INSERTER_AT_QUIT;
    assert!(
        quitted.took + SLACK >= waited && quitted.took < waited + SHORTEST_BOUND,
        "took {:?}",
        quitted.took
    );
    assert!(
        quitted
            .kept
            .all()
            .iter()
            .any(|event| event.contains("InserterBusyAtQuit")),
        "the missed bound was not recorded: {:?}",
        quitted.kept.all()
    );
    // What the contract says is lost when the outcome does not come within 5 s: the Run Log entry.
    assert!(
        run_log(&scratch.0).1.is_empty(),
        "a paste that never reported was logged"
    );

    // When the inserter comes back, its report reaches nothing: nothing is logged, and it is no adapter's mistake.
    quitted.simulation.release_pastes();
    assert!(quitted.simulation.wait_pasted(1, Duration::from_secs(5)));
    quitted.assert_nothing_left(Duration::ZERO);
    quitted.assert_nothing_pasted_for(Duration::from_millis(500), 1);
    assert!(run_log(&scratch.0).1.is_empty());
}

#[test]
fn quitting_while_a_clipboard_restore_overruns_logs_the_paste_and_gives_up_on_the_restore() {
    let test =
        "quitting_while_a_clipboard_restore_overruns_logs_the_paste_and_gives_up_on_the_restore";
    let Some((scratch, running, golden)) = ready_app(test) else {
        return;
    };
    // The outcome comes at once; putting the clipboard back takes much longer than quitting waits, so waiting for the
    // teardown as well would add seconds.
    let report = Duration::from_millis(200);
    running
        .simulation
        .slow_pastes(report, INSERTER_AT_QUIT + Duration::from_secs(6));
    let samples = dictate_until_pasting(&running, &golden);
    let quitted = quit(running);
    assert_eq!(
        quitted.report,
        QuitReport {
            inserter_idle: false,
            ..ALL_MET
        }
    );
    // The inserter's bound, which began after quitting did, and not the inserter's teardown; the outcome may have come
    // before quitting began.
    assert!(
        quitted.took + SLACK >= INSERTER_AT_QUIT
            && quitted.took < report + INSERTER_AT_QUIT + SHORTEST_BOUND,
        "took {:?}",
        quitted.took
    );
    assert!(
        quitted
            .kept
            .all()
            .iter()
            .any(|event| event.contains("InserterBusyAtQuit")),
        "the missed bound was not recorded: {:?}",
        quitted.kept.all()
    );
    quitted.assert_nothing_left(Duration::ZERO);
    // What the contract says is kept: the paste, whose outcome came, was posted and is in the Run Log.
    let pasted = quitted.simulation.pasted();
    assert_eq!(pasted.len(), 1, "{pasted:?}");
    assert_eq!(pasted[0].outcome, InsertionOutcome::Inserted);
    assert_logged(&scratch.0, &golden, &pasted[0], &samples);
}

// MARK: 8. Paste Again

#[test]
fn quitting_during_paste_again_neither_waits_for_it_nor_logs_it() {
    let test = "quitting_during_paste_again_neither_waits_for_it_nor_logs_it";
    let Some((scratch, running, golden)) = ready_app(test) else {
        return;
    };
    hold(&running.simulation, &support::clip(&golden, "short"));
    assert!(
        running.simulation.wait_pasted(1, PATIENCE),
        "the premise: the first dictation was not pasted"
    );
    // A Paste Again that never answers: had the session waited for it, quitting would take its `PASTE_AT_QUIT` on top
    // of the inserter's wait.
    running.simulation.hang_pastes();
    assert!(
        running
            .simulation
            .press(Trigger::PasteAgainPressed, Instant::now())
    );
    assert!(
        running.simulation.wait_pasting(Duration::from_secs(5)),
        "the premise: Paste Again did not begin"
    );
    let quitted = quit(running);
    assert_eq!(
        quitted.report,
        QuitReport {
            inserter_idle: false,
            ..ALL_MET
        }
    );
    assert!(
        quitted.took + SLACK >= INSERTER_AT_QUIT
            && quitted.took < INSERTER_AT_QUIT + SHORTEST_BOUND,
        "took {:?}: quitting waited for more than the inserter",
        quitted.took
    );
    quitted.simulation.release_pastes();
    assert!(quitted.simulation.wait_pasted(2, Duration::from_secs(5)));
    quitted.assert_nothing_left(Duration::ZERO);
    let entries = run_log(&scratch.0).1;
    assert_eq!(
        entries.len(),
        1,
        "only the dictation is logged, never its Paste Again: {entries:?}"
    );
    assert_eq!(entries[0].heard, support::heard(&golden, "short"));
}

// MARK: 9. A download running

/// The app on a fresh `data`, its download going through `transport`.
fn start_downloading(data: &Path, transport: MakeTransport) -> Running {
    let (mut platform, simulation) = simulated(None);
    platform.transport = transport;
    let running = support::start(data, platform, simulation);
    running.app.setup(SetupAction::Download);
    assert!(
        running
            .surface
            .wait(Duration::from_secs(30), |shown| matches!(
                shown.last_status().map(|status| status.model),
                Some(ModelStatus::Missing {
                    download: Download::Downloading { received },
                    ..
                }) if received > 0
            )),
        "the premise: the download did not get going: {:?}",
        running.surface.last_status()
    );
    running
}

#[test]
fn quitting_while_the_model_downloads_cancels_it_and_keeps_what_it_fetched() {
    let test = "quitting_while_the_model_downloads_cancels_it_and_keeps_what_it_fetched";
    let Some((model_dir, _golden)) = support::model_and_golden(test) else {
        return;
    };
    let scratch = Scratch::new(test);
    // About ten seconds for the tensor file, so quitting comes in the middle of it.
    let mirror = Simulation::mirror(model_dir.clone());
    mirror.slow(TENSOR_FILE, Duration::from_millis(100));
    let running = start_downloading(&scratch.0, mirror.transport());
    let quitted = quit(running);
    assert_eq!(quitted.report, ALL_MET);
    assert!(
        quitted.took < SHORTEST_BOUND,
        "took {:?}: quitting waited for the download",
        quitted.took
    );
    quitted.assert_nothing_left(Duration::ZERO);

    // The download stops, and what it fetched stays.
    let store = ModelStore::new(scratch.0.join(MODELS_FOLDER), Pin::bundled());
    let settled = |store: &ModelStore| {
        let before = store.bytes_on_disk();
        thread::sleep(Duration::from_millis(500));
        (before, store.bytes_on_disk())
    };
    let (mut before, mut after) = settled(&store);
    for _ in 0..10 {
        if before == after {
            break;
        }
        (before, after) = settled(&store);
    }
    assert_eq!(before, after, "the download went on after quitting");
    assert!(!store.is_installed());
    assert!(
        after > 0 && after < Pin::bundled().size(),
        "{after} bytes kept"
    );

    // The next run continues the file from where it stopped.
    let next = Simulation::mirror(model_dir);
    next.slow(TENSOR_FILE, Duration::from_millis(100));
    let running = start_downloading(&scratch.0, next.transport());
    let requests = next.requests(TENSOR_FILE);
    let range = requests
        .first()
        .and_then(|request| request.headers.iter().find(|(name, _)| *name == "Range"))
        .map(|(_, value)| value.clone());
    let offset = range.as_deref().and_then(|value| {
        value
            .strip_prefix("bytes=")?
            .strip_suffix('-')?
            .parse::<u64>()
            .ok()
    });
    assert!(
        offset.is_some_and(|offset| offset > 0),
        "the next run did not continue the file: {range:?}"
    );
    let quitted = quit(running);
    assert_eq!(quitted.report, ALL_MET);
}

// MARK: 10. The app thread busy

#[test]
fn quitting_while_the_app_thread_applies_a_dictionary_edit_keeps_the_edit() {
    let test = "quitting_while_the_app_thread_applies_a_dictionary_edit_keeps_the_edit";
    let Some((scratch, running, _golden)) = ready_app(test) else {
        return;
    };
    assert!(
        running.surface.wait(Duration::from_secs(10), |shown| shown
            .last_main()
            .is_some_and(|main| main.dictionary.editable)),
        "the premise: the dictionary is not editable with the model"
    );
    // Queued to the app thread, then quit at once: the app thread is still on the edit (or has not reached it).
    for action in [
        DictionaryAction::EditDraft("Velmoraine".to_owned()),
        DictionaryAction::Add,
    ] {
        running.app.main(MainAction::Dictionary(action));
    }
    let quitted = quit(running);
    assert_eq!(quitted.report, ALL_MET);
    assert!(quitted.took < SHORTEST_BOUND, "took {:?}", quitted.took);
    quitted.assert_nothing_left(Duration::ZERO);
    let (store, _) = DictionaryStore::open(scratch.0.join(DICTIONARY_FILE), None);
    let texts: Vec<String> = store
        .dictionary()
        .entries()
        .iter()
        .map(|entry| entry.text().to_owned())
        .collect();
    assert_eq!(
        texts,
        ["Velmoraine"],
        "the edit queued before quitting is not on disk"
    );
}

/// A data folder whose Run Log holds one invented entry, its index then made a pipe that will hold the same bytes:
/// the Run Log's writer, at its first read, waits until something writes into the pipe, as a disk that does not answer
/// would hold it. Returns the folder, the pipe and the bytes that let the writer go.
#[cfg(unix)]
fn held_run_log(name: &str) -> (Scratch, PathBuf, Vec<u8>) {
    use sorello_core::{RunLog, RunLogDraft};
    use std::fs;
    use std::process::Command;

    let scratch = Scratch::new(name);
    {
        let log = RunLogStore::open(&scratch.0, true, sorello_core::Diagnostics::silent());
        let mut recorder = log.recorder();
        recorder.record(RunLogDraft {
            heard: "a quiet harbour".to_owned(),
            text: "A quiet harbour.".to_owned(),
            outcome: RunLogOutcome::Inserted,
            samples: vec![0.1; 16_000],
        });
        assert!(
            log.flush(Duration::from_secs(10)),
            "the entry was not written"
        );
    }
    let index = scratch
        .0
        .join(RunLogStore::DIRECTORY_NAME)
        .join("index.json");
    let bytes = fs::read(&index).unwrap_or_else(|error| panic!("the index: {error}"));
    fs::remove_file(&index).unwrap_or_else(|error| panic!("the index: {error}"));
    let made = Command::new("mkfifo")
        .arg(&index)
        .status()
        .unwrap_or_else(|error| panic!("mkfifo: {error}"));
    assert!(made.success(), "mkfifo failed");
    (scratch, index, bytes)
}

/// Writes `bytes` into the pipe the Run Log's writer reads, so its read finishes. Opening the pipe waits for the
/// writer to open it.
#[cfg(unix)]
fn let_the_run_log_go(pipe: &Path, bytes: &[u8]) {
    use std::io::Write;

    let mut pipe = std::fs::OpenOptions::new()
        .write(true)
        .open(pipe)
        .unwrap_or_else(|error| panic!("the pipe: {error}"));
    pipe.write_all(bytes)
        .unwrap_or_else(|error| panic!("the pipe: {error}"));
}

/// Quitting waits for the Run Log to finish writing (the contract's step 3): with its writer held for a while, `quit`
/// returns only once the writer has been let go, and says the Run Log was flushed. Needs no model.
#[cfg(unix)]
#[test]
fn quitting_waits_for_the_run_log_to_finish_writing() {
    const HELD: Duration = Duration::from_millis(1500);
    let (scratch, pipe, bytes) = held_run_log("quit-run-log-held");
    let (platform, simulation) = simulated(None);
    let running = support::start(&scratch.0, platform, simulation);
    let letting_go = thread::spawn(move || {
        thread::sleep(HELD);
        let_the_run_log_go(&pipe, &bytes);
    });
    let quitted = quit(running);
    let _ = letting_go.join();
    assert_eq!(quitted.report, ALL_MET);
    assert!(
        quitted.took + SLACK >= HELD,
        "quitting returned after {:?}, while the Run Log's writer was still held",
        quitted.took
    );
}

/// A Run Log that does not finish writing within `RUN_LOG_AT_QUIT` is given up on: `quit` returns after that bound,
/// says the Run Log was not flushed, and records the diagnostic; every other wait still ends within its own. Needs no
/// model.
#[cfg(unix)]
#[test]
fn quitting_gives_up_on_a_run_log_that_does_not_finish_writing_and_says_so() {
    let (scratch, pipe, bytes) = held_run_log("quit-run-log-stuck");
    let (platform, simulation) = simulated(None);
    let running = support::start(&scratch.0, platform, simulation);
    let quitted = quit(running);
    // Let the writer go, so its thread can end.
    let_the_run_log_go(&pipe, &bytes);
    assert_eq!(
        quitted.report,
        QuitReport {
            run_log_flushed: false,
            ..ALL_MET
        }
    );
    assert!(
        quitted.took + SLACK >= RUN_LOG_AT_QUIT,
        "quitting gave up after {:?}, before its bound",
        quitted.took
    );
    let diagnostics = quitted.kept.all();
    assert!(
        diagnostics
            .iter()
            .any(|event| event.contains("RunLogUnflushedAtQuit")),
        "{diagnostics:?}"
    );
}
