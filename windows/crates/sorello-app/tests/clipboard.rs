//! Copying for the user (ruling A6), through the app's public ways in (`Sorello::tray`, `Sorello::main`) over the
//! simulated platform and real stores in a scratch folder: the tray's Copy Last Dictation, enabled exactly when the
//! session remembers a text and copying exactly that text; the Run Log's Copy, copying an entry's words as its
//! screen shows them; and a copy the clipboard refuses.
//!
//! Copy Last Dictation needs a real dictation, so its test needs `SORELLO_MODEL_DIR` and `SORELLO_GOLDEN_DIR` and
//! is skipped loudly without them. The Run Log's Copy reads entries put on disk beforehand, with invented text and
//! synthetic audio, and needs no model.

mod support;

use std::path::Path;
use std::time::{Duration, Instant};

use sorello_app::Window;
use sorello_app::simulated::{Target, simulated};
use sorello_core::{
    Diagnostics, InsertionContext, ReleaseOrigin, RunLogDraft, RunLogOutcome, Trigger,
};
use sorello_persistence::{LogEntry, RunLogStore};
use sorello_ui::main_window::MainAction;
use sorello_ui::screens::run_log::{EntryId, RunLogAction, RunLogValue};
use sorello_ui::status::ModelStatus;
use sorello_ui::tray::{TrayCommand, TrayRow};
use sorello_win_insertion::front_app::FrontApp;

use support::{PATIENCE, Recording, Running, Scratch};

/// How long an action takes to show; bounds a hung app thread.
const SOON: Duration = Duration::from_secs(5);

/// Whether the tray's last value offers Copy Last Dictation, as its row is drawn.
fn copy_enabled(surface: &Recording) -> Option<bool> {
    let tray = surface.last_tray()?;
    let row = tray.rows().into_iter().find_map(|row| match row {
        TrayRow::Command {
            command: TrayCommand::CopyLastDictation,
            enabled,
            ..
        } => Some(enabled),
        _ => None,
    });
    assert_eq!(
        row,
        Some(tray.has_last_dictation),
        "the row follows the value"
    );
    row
}

/// Waits until the tray shows Copy Last Dictation `enabled`; fails with what it shows otherwise.
fn wait_copy_enabled(surface: &Recording, enabled: bool, limit: Duration) {
    assert!(
        surface.wait(limit, |s| copy_enabled(s) == Some(enabled)),
        "Copy Last Dictation should be {}: the tray shows {:?}",
        if enabled { "enabled" } else { "disabled" },
        copy_enabled(surface)
    );
}

/// Everything queued to the app thread before this has been handled, and so has the answer to every copy it asked
/// for. A copy is answered on the inserter's line, after whatever is under way there (ruling A35), so the app thread
/// is settled, then the line, then the app thread again for the answer.
fn settle(running: &Running) {
    settle_app_thread(running);
    assert!(
        running.simulation.wait_inserter_idle(SOON),
        "the inserter's line did not go idle"
    );
    settle_app_thread(running);
}

/// Everything queued to the app thread before this has been handled: the tray's Settings… is queued behind it, and
/// the window it opens is the sign.
fn settle_app_thread(running: &Running) {
    let opened = running.surface.opened().len();
    running.app.tray(TrayCommand::OpenSettings);
    assert!(
        running.surface.wait(SOON, |s| s.opened().len() > opened),
        "the app thread did not answer"
    );
    assert_eq!(running.surface.opened().last(), Some(&Window::Main(None)));
}

/// Saves entries in order (the last is the newest) through the Run Log's recorder, as the session would, with a
/// second of silence each, and waits for them to reach the disk.
fn put_on_disk(data: &Path, entries: &[(&str, &str, RunLogOutcome)]) {
    let log = RunLogStore::open(data, true, Diagnostics::silent());
    let mut recorder = log.recorder();
    for (heard, text, outcome) in entries {
        sorello_core::RunLog::record(
            &mut recorder,
            RunLogDraft {
                heard: (*heard).to_owned(),
                text: (*text).to_owned(),
                outcome: *outcome,
                samples: vec![0.0; 16_000],
            },
        );
    }
    assert!(log.flush(SOON), "the seeded entries were not written");
}

/// The Run Log's entries as the app lists them (newest first), once it shows `count`.
fn listed(running: &Running, data: &Path, count: usize) -> Vec<LogEntry> {
    assert!(
        running.surface.wait(SOON, |s| matches!(
            s.last_main().map(|m| m.run_log),
            Some(RunLogValue::On { entries, .. }) if entries.len() == count
        )),
        "the Run Log does not show {count} entries"
    );
    let log = RunLogStore::open(data, true, Diagnostics::silent());
    let (sender, lists) = std::sync::mpsc::channel();
    log.subscribe(move |entries| {
        let _ = sender.send(entries.to_vec());
    });
    lists
        .recv_timeout(SOON)
        .expect("the Run Log listed its entries")
}

fn copy(running: &Running, entry: &LogEntry) {
    running
        .app
        .main(MainAction::RunLog(RunLogAction::Copy(EntryId(
            entry.id.get(),
        ))));
}

/// The entry whose text is `text`.
fn entry<'a>(entries: &'a [LogEntry], text: &str, heard: &str) -> &'a LogEntry {
    entries
        .iter()
        .find(|entry| entry.text == text && entry.heard == heard)
        .unwrap_or_else(|| panic!("no entry {text:?} / {heard:?}"))
}

fn running_on(data: &Path) -> Running {
    let (platform, simulation) = simulated(None);
    support::start(data, platform, simulation)
}

#[test]
fn copy_last_dictation_follows_the_remembered_text_and_copies_exactly_it() {
    let test = "copy_last_dictation_follows_the_remembered_text_and_copies_exactly_it";
    let Some((model_dir, golden)) = support::model_and_golden(test) else {
        return;
    };
    let data = Scratch::new("clipboard-last");
    support::install_model(&data.0, &model_dir);
    let (platform, simulation) = simulated(None);
    simulation.set_target(Target {
        app: Some(FrontApp {
            executable: "notepad.exe".to_owned(),
            name: "Notepad".to_owned(),
        }),
        context: InsertionContext {
            before: Some("Notes:".to_owned()),
            after: Some(String::new()),
        },
        elevated: false,
    });
    let running = support::start(&data.0, platform, simulation);
    assert_eq!(
        running.surface.wait_model(PATIENCE),
        Some(ModelStatus::Ready)
    );

    // Before any dictation there is nothing to copy, and a stray pick copies nothing.
    wait_copy_enabled(&running.surface, false, SOON);
    running.app.tray(TrayCommand::CopyLastDictation);
    settle(&running);
    assert!(running.simulation.copied().is_empty());

    let samples = support::clip(&golden, "short");
    running.simulation.speak(samples.clone());
    let pressed = Instant::now();
    assert!(running.simulation.press(Trigger::HoldPressed, pressed));
    assert!(running.simulation.wait_heard(Duration::from_secs(10)));
    assert!(running.simulation.press(
        Trigger::HoldReleased(ReleaseOrigin::KeyUp),
        pressed + support::duration(&samples)
    ));
    assert!(
        running.simulation.wait_pasted(1, PATIENCE),
        "nothing was pasted"
    );
    let pasted = running.simulation.pasted()[0].composed.text.clone();
    assert!(!pasted.is_empty());

    wait_copy_enabled(&running.surface, true, SOON);
    running.app.tray(TrayCommand::CopyLastDictation);
    assert!(
        running.simulation.wait_copied(1, SOON),
        "nothing was copied"
    );
    assert_eq!(running.simulation.copied(), std::slice::from_ref(&pasted));
    assert!(
        !running
            .kept
            .all()
            .iter()
            .any(|event| event.contains(&pasted)),
        "the text reached a diagnostic"
    );

    // Clearing the Run Log forgets the text: nothing to copy again.
    running
        .app
        .main(MainAction::RunLog(RunLogAction::AskClearAll));
    running
        .app
        .main(MainAction::RunLog(RunLogAction::ConfirmClearAll));
    wait_copy_enabled(&running.surface, false, SOON);
    running.app.tray(TrayCommand::CopyLastDictation);
    settle(&running);
    assert_eq!(running.simulation.copied(), [pasted]);
    running.app.quit();
}

#[test]
fn the_run_logs_copy_copies_an_entrys_text_or_what_a_command_alone_heard() {
    let data = Scratch::new("clipboard-run-log");
    put_on_disk(
        &data.0,
        &[
            (
                "velmoraine notes",
                "Velmoraine notes.",
                RunLogOutcome::Inserted,
            ),
            ("press enter", "", RunLogOutcome::Inserted),
            ("", "", RunLogOutcome::TranscriptionFailed),
        ],
    );
    let running = running_on(&data.0);
    let entries = listed(&running, &data.0, 3);

    copy(
        &running,
        entry(&entries, "Velmoraine notes.", "velmoraine notes"),
    );
    assert!(running.simulation.wait_copied(1, SOON));
    copy(&running, entry(&entries, "", "press enter"));
    assert!(running.simulation.wait_copied(2, SOON));
    // Neither words nor a command: nothing to copy.
    copy(&running, entry(&entries, "", ""));
    settle(&running);
    assert_eq!(
        running.simulation.copied(),
        ["Velmoraine notes.", "press enter"]
    );

    // An entry the log no longer lists (deleted since the row was drawn) copies nothing.
    let gone = entry(&entries, "Velmoraine notes.", "velmoraine notes").clone();
    running
        .app
        .main(MainAction::RunLog(RunLogAction::Delete(EntryId(
            gone.id.get(),
        ))));
    assert!(running.surface.wait(SOON, |s| matches!(
        s.last_main().map(|m| m.run_log),
        Some(RunLogValue::On { entries, .. }) if entries.len() == 2
    )));
    copy(&running, &gone);
    settle(&running);
    assert_eq!(running.simulation.copied().len(), 2);
    running.app.quit();
}

#[test]
fn a_refused_copy_copies_nothing_says_so_in_a_diagnostic_and_the_next_one_works() {
    let data = Scratch::new("clipboard-refused");
    put_on_disk(
        &data.0,
        &[(
            "quillamore station",
            "Quillamore Station.",
            RunLogOutcome::Inserted,
        )],
    );
    let running = running_on(&data.0);
    let entries = listed(&running, &data.0, 1);

    running.simulation.refuse_copies(true);
    copy(&running, &entries[0]);
    settle(&running);
    assert!(running.simulation.copied().is_empty());
    let diagnostics = running.kept.all();
    assert_eq!(
        diagnostics
            .iter()
            .filter(|event| event.contains("NotCopied"))
            .count(),
        1,
        "{diagnostics:?}"
    );
    assert!(
        !diagnostics.iter().any(|event| event.contains("Quillamore")),
        "the text reached a diagnostic: {diagnostics:?}"
    );

    running.simulation.refuse_copies(false);
    copy(&running, &entries[0]);
    assert!(running.simulation.wait_copied(1, SOON));
    assert_eq!(running.simulation.copied(), ["Quillamore Station."]);
    running.app.quit();
}
