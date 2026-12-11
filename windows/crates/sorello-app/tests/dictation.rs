//! Whole dictations through the composition with the real engine. In the first: the keyboard
//! reports Hold to Talk, the microphone plays a golden clip in device-sized pieces, the key is released, the real
//! engine with the real model transcribes through the real chunker, the real text rules compose with the context
//! the inserter read, and the inserter receives the reference engine's text passed through those rules. The Run Log on
//! disk holds the entry and its audio, the pill went hidden, listening, waiting, hidden, and quitting leaves
//! nothing running. Then the variants: Tap to Toggle, the double tap, Escape, a dictionary entry, a blocked
//! microphone, an elevated window, and no model.
//!
//! Needs `SORELLO_MODEL_DIR` and `SORELLO_GOLDEN_DIR`; skipped loudly without them.

mod support;

use std::collections::BTreeSet;
use std::path::Path;
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use sorello_app::simulated::{MicrophoneAccess, Target, simulated};
use sorello_app::{DICTIONARY_FILE, MODELS_FOLDER};
use sorello_core::{
    ClipboardReason, Destination, InsertionContext, InsertionOutcome, ReleaseOrigin, RunLogOutcome,
    Trigger,
};
use sorello_dictionary::{DictionaryStore, Edit, Tokenizer};
use sorello_model::{ModelStore, Pin};
use sorello_persistence::{LogEntry, RunLogStore, Settings};
use sorello_text::{CursorContext, DictationStyle, ProcessedText, TextRules};
use sorello_ui::pill::{PillEvent, PillValue};
use sorello_ui::status::{Download, ModelStatus};
use sorello_win_insertion::front_app::FrontApp;
use support::{PATIENCE, Running, Scratch};

/// The text before the cursor in the window the tests dictate into.
const BEFORE: &str = "Notes:";

/// A Notepad-like window with "Notes:" before the cursor and nothing after.
fn notepad(elevated: bool) -> Target {
    Target {
        app: Some(FrontApp {
            executable: "notepad.exe".to_owned(),
            name: "Notepad".to_owned(),
        }),
        context: InsertionContext {
            before: Some(BEFORE.to_owned()),
            after: Some(String::new()),
        },
        elevated,
    }
}

/// What a new installation's rules make of `heard` in that window.
fn composed(heard: &str) -> ProcessedText {
    TextRules::new(&Settings::default().rule_options(), []).process(
        heard,
        DictationStyle::Plain,
        CursorContext {
            before: Some(BEFORE),
            after: Some(""),
        },
    )
}

/// The pill's values with consecutive values of one kind (a listening pill's elapsed time, say) counted once.
fn kinds(values: &[PillValue]) -> Vec<&'static str> {
    let mut kinds: Vec<&'static str> = Vec::new();
    for value in values {
        let kind = match value {
            PillValue::Hidden => "hidden",
            PillValue::Listening(_) => "listening",
            PillValue::Waiting(_) => "waiting",
            PillValue::Notice(_) => "notice",
        };
        if kinds.last() != Some(&kind) {
            kinds.push(kind);
        }
    }
    kinds
}

/// A data folder with the model installed, the app running on it over a simulated platform dictating into
/// `target` with its model ready, and the golden data. `None` when the test is skipped.
fn ready_app(test: &str, target: Target) -> Option<(Scratch, Running, std::path::PathBuf)> {
    let (model_dir, golden) = support::model_and_golden(test)?;
    let scratch = Scratch::new(test);
    support::install_model(&scratch.0, &model_dir);
    let running = started(&scratch.0, target);
    Some((scratch, running, golden))
}

/// The app on `data`, model ready.
fn started(data: &Path, target: Target) -> Running {
    let (platform, simulation) = simulated(None);
    simulation.set_target(target);
    let running = support::start(data, platform, simulation);
    assert_eq!(
        running.surface.wait_model(PATIENCE),
        Some(ModelStatus::Ready),
        "the installed model did not become ready"
    );
    running
}

/// Holds Hold to Talk while the microphone plays `samples`, and releases it as long after the press as they last.
fn hold(running: &Running, samples: &[f32]) {
    running.simulation.speak(samples.to_vec());
    let pressed = Instant::now();
    assert!(running.simulation.press(Trigger::HoldPressed, pressed));
    assert!(
        running.simulation.wait_heard(Duration::from_secs(10)),
        "the microphone did not deliver the clip"
    );
    assert!(running.simulation.press(
        Trigger::HoldReleased(ReleaseOrigin::KeyUp),
        pressed + support::duration(samples)
    ));
}

/// Waits for the one paste a dictation makes, and for the pill to stop waiting after it: hidden, or a notice.
fn one_paste(running: &Running) -> sorello_app::simulated::Pasted {
    assert!(
        running.simulation.wait_pasted(1, PATIENCE),
        "nothing was pasted"
    );
    assert!(
        running.surface.wait(Duration::from_secs(5), |shown| {
            let pills = shown.pills();
            pills.len() > 1
                && matches!(pills.last(), Some(PillValue::Hidden | PillValue::Notice(_)))
        }),
        "the pill did not settle after the paste: {:?}",
        running.surface.pills()
    );
    let pasted = running.simulation.pasted();
    assert_eq!(pasted.len(), 1, "one dictation, one paste: {pasted:?}");
    pasted[0].clone()
}

/// Quits, asserting every bound held and nothing was left running or dropped unreported.
fn quit(running: Running) {
    let Running {
        app,
        simulation,
        kept,
        ..
    } = running;
    let report = app.quit();
    assert!(report.session_ended, "{report:?}");
    assert!(report.inserter_idle, "{report:?}");
    assert!(report.run_log_flushed, "{report:?}");
    assert!(report.app_thread_ended, "{report:?}");
    assert!(
        simulation.keyboard_stopped(),
        "the keyboard hook is still running"
    );
    assert!(
        simulation.wait_microphone_closed(Duration::from_secs(1)),
        "a capture is still open"
    );
    let diagnostics = kept.all();
    assert!(
        !diagnostics
            .iter()
            .any(|event| event.contains("HandleDropped")),
        "an adapter dropped a handle: {diagnostics:?}"
    );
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

#[test]
fn a_hold_to_talk_dictation_pastes_the_engines_text_through_the_rules() {
    let Some((scratch, running, golden)) = ready_app(
        "a_hold_to_talk_dictation_pastes_the_engines_text_through_the_rules",
        notepad(false),
    ) else {
        return;
    };
    let samples = support::clip(&golden, "short");
    hold(&running, &samples);
    let pasted = one_paste(&running);

    let heard = support::heard(&golden, "short");
    let expected = composed(&heard);
    assert_eq!(
        pasted.destination,
        Destination::Cursor(notepad(false).context)
    );
    assert_eq!(pasted.composed.text, expected.text);
    assert_eq!(pasted.composed.press_enter, expected.press_enter);
    assert_eq!(pasted.outcome, InsertionOutcome::Inserted);

    let pills = running.surface.pills();
    assert_eq!(
        kinds(&pills),
        ["hidden", "listening", "waiting", "hidden"],
        "{pills:?}"
    );
    assert!(
        pills.iter().any(
            |value| matches!(value, PillValue::Listening(l) if l.dictation == 1 && !l.toggle && !l.prompt)
        ),
        "the listening pill was not dictation 1, held, plain: {pills:?}"
    );
    quit(running);

    let (log, entries) = run_log(&scratch.0);
    assert_eq!(entries.len(), 1, "{entries:?}");
    assert_eq!(entries[0].heard, heard);
    assert_eq!(entries[0].text, expected.text);
    assert_eq!(entries[0].outcome, RunLogOutcome::Inserted);
    let (sender, audio) = mpsc::channel();
    log.samples(entries[0].id, move |samples| {
        let _ = sender.send(samples);
    });
    let stored = audio
        .recv_timeout(Duration::from_secs(10))
        .unwrap_or_else(|error| panic!("the Run Log did not give the audio: {error}"))
        .unwrap_or_else(|| panic!("the entry has no audio"));
    assert_eq!(stored.len(), samples.len(), "the whole recording is kept");
    // The Run Log keeps 16-bit samples: each is the clip's to within one step.
    let step = 1.0 / 32_767.0;
    let worst = stored
        .iter()
        .zip(&samples)
        .map(|(kept, heard)| (kept - heard.clamp(-1.0, 1.0)).abs())
        .fold(0.0_f32, f32::max);
    assert!(worst <= step, "a kept sample is {worst} from the clip's");
}

#[test]
fn tap_to_toggle_records_until_pressed_again() {
    let Some((_scratch, running, golden)) =
        ready_app("tap_to_toggle_records_until_pressed_again", notepad(false))
    else {
        return;
    };
    let samples = support::clip(&golden, "short");
    running.simulation.speak(samples.clone());
    let pressed = Instant::now();
    assert!(running.simulation.press(Trigger::TogglePressed, pressed));
    assert!(running.simulation.wait_heard(Duration::from_secs(10)));
    assert!(running.simulation.press(
        Trigger::TogglePressed,
        pressed + support::duration(&samples)
    ));
    let pasted = one_paste(&running);
    assert_eq!(
        pasted.composed.text,
        composed(&support::heard(&golden, "short")).text
    );
    assert!(
        running
            .surface
            .pills()
            .iter()
            .any(|value| matches!(value, PillValue::Listening(l) if l.toggle)),
        "the pill never showed a toggle recording"
    );
    quit(running);
}

#[test]
fn a_double_tap_starts_a_hands_free_dictation() {
    let Some((_scratch, running, golden)) =
        ready_app("a_double_tap_starts_a_hands_free_dictation", notepad(false))
    else {
        return;
    };
    let samples = support::clip(&golden, "short");
    // The tap's own capture hears nothing; the hands-free one hears the clip.
    running.simulation.speak(Vec::new());
    running.simulation.speak(samples.clone());
    let tapped = Instant::now();
    let simulation = &running.simulation;
    assert!(simulation.press(Trigger::HoldPressed, tapped));
    assert!(simulation.press(
        Trigger::HoldReleased(ReleaseOrigin::KeyUp),
        tapped + Duration::from_millis(100)
    ));
    assert!(simulation.press(Trigger::HoldPressed, tapped + Duration::from_millis(300)));
    // Releasing the press that started it does nothing (rule 5).
    assert!(simulation.press(
        Trigger::HoldReleased(ReleaseOrigin::KeyUp),
        tapped + Duration::from_millis(400)
    ));
    assert!(simulation.wait_heard(Duration::from_secs(10)));
    // Hold to Talk pressed and released again stops it.
    let stop = tapped + Duration::from_millis(400) + support::duration(&samples);
    assert!(simulation.press(Trigger::HoldPressed, stop));
    assert!(simulation.press(
        Trigger::HoldReleased(ReleaseOrigin::KeyUp),
        stop + Duration::from_millis(50)
    ));
    let pasted = one_paste(&running);
    assert_eq!(
        pasted.composed.text,
        composed(&support::heard(&golden, "short")).text
    );
    let pills = running.surface.pills();
    assert!(
        pills
            .iter()
            .any(|value| matches!(value, PillValue::Listening(l) if l.toggle && l.dictation == 2)),
        "the second press did not start a hands-free dictation: {pills:?}"
    );
    quit(running);
}

#[test]
fn escape_discards_the_recording() {
    let Some((scratch, running, golden)) =
        ready_app("escape_discards_the_recording", notepad(false))
    else {
        return;
    };
    running.simulation.speak(support::clip(&golden, "short"));
    assert!(
        running
            .simulation
            .press(Trigger::HoldPressed, Instant::now())
    );
    assert!(running.simulation.wait_heard(Duration::from_secs(10)));
    assert_eq!(
        running.simulation.escape(Instant::now()),
        Some(true),
        "Escape was not swallowed though it discarded the recording"
    );
    assert!(running.surface.wait(Duration::from_secs(5), |shown| {
        shown.pills().last() == Some(&PillValue::Hidden) && shown.pills().len() > 1
    }));
    assert!(
        !running
            .simulation
            .wait_pasted(1, Duration::from_millis(500))
    );
    assert_eq!(
        kinds(&running.surface.pills()),
        ["hidden", "listening", "hidden"]
    );
    // A second Escape, with nothing to discard, passes through.
    assert_eq!(running.simulation.escape(Instant::now()), Some(false));
    quit(running);
    assert!(
        run_log(&scratch.0).1.is_empty(),
        "a discarded dictation was recorded"
    );
}

/// The pill's Stop and Cancel (`Sorello::pill`) act on the dictation in progress (ruling U16): Stop ends a toggle
/// dictation, which is transcribed and pasted; Cancel ends one, and nothing is pasted or recorded for it.
#[test]
fn the_pills_stop_pastes_a_toggle_dictation_and_its_cancel_discards_one() {
    let Some((scratch, running, golden)) = ready_app(
        "the_pills_stop_pastes_a_toggle_dictation_and_its_cancel_discards_one",
        notepad(false),
    ) else {
        return;
    };
    let samples = support::clip(&golden, "short");
    let toggle_then = |event: PillEvent| {
        running.simulation.speak(samples.clone());
        assert!(
            running
                .simulation
                .press(Trigger::TogglePressed, Instant::now())
        );
        assert!(running.simulation.wait_heard(Duration::from_secs(10)));
        running.app.pill(event);
    };
    toggle_then(PillEvent::Stop);
    let pasted = one_paste(&running);
    assert_eq!(
        pasted.composed.text,
        composed(&support::heard(&golden, "short")).text
    );

    let shown = running.surface.pills().len();
    toggle_then(PillEvent::Cancel);
    assert!(
        running.surface.wait(Duration::from_secs(5), |s| {
            let pills = s.pills();
            pills.len() > shown + 1 && pills.last() == Some(&PillValue::Hidden)
        }),
        "the cancelled dictation's pill did not hide: {:?}",
        running.surface.pills()
    );
    assert!(
        !running
            .simulation
            .wait_pasted(2, Duration::from_millis(500)),
        "a cancelled dictation was pasted"
    );
    quit(running);
    assert_eq!(
        run_log(&scratch.0).1.len(),
        1,
        "only the stopped dictation was recorded"
    );
}

#[test]
fn a_dictionary_entry_changes_the_text() {
    let test = "a_dictionary_entry_changes_the_text";
    let Some((model_dir, golden)) = support::model_and_golden(test) else {
        return;
    };
    let scratch = Scratch::new(test);
    support::install_model(&scratch.0, &model_dir);
    // Saved before launch, as the Dictionary screen would have: limited to no app, so it applies in Notepad.
    {
        let pieces = ModelStore::new(scratch.0.join(MODELS_FOLDER), Pin::bundled())
            .vocabulary()
            .unwrap_or_else(|error| panic!("the vocabulary: {error:?}"));
        let tokenizer = Tokenizer::from_pieces(&pieces)
            .unwrap_or_else(|error| panic!("the tokenizer: {error:?}"));
        let (store, _) =
            DictionaryStore::open(scratch.0.join(DICTIONARY_FILE), Some(Arc::new(tokenizer)));
        for (text, strength) in [("Zorvek", 2.0), ("Quillamore Station", 1.0)] {
            store
                .apply(Edit::Save {
                    text: text.to_owned(),
                    strength,
                    apps: BTreeSet::new(),
                    replacing: None,
                })
                .unwrap_or_else(|error| panic!("{text} was refused: {error:?}"));
        }
    }
    let heard_without = support::heard(&golden, "bias_names");
    assert!(
        heard_without.contains("Quillimor station"),
        "the premise: without the dictionary the engine hears {heard_without:?}"
    );
    let running = started(&scratch.0, notepad(false));
    hold(&running, &support::clip(&golden, "bias_names"));
    let pasted = one_paste(&running);
    assert_eq!(
        pasted.composed.text,
        composed("Take the shuttle to Quillamore Station and ask for Zorvek at the front desk.")
            .text
    );
    quit(running);
}

#[test]
fn a_blocked_microphone_says_where_to_allow_it() {
    let Some((_scratch, running, _golden)) = ready_app(
        "a_blocked_microphone_says_where_to_allow_it",
        notepad(false),
    ) else {
        return;
    };
    running.simulation.set_microphone(MicrophoneAccess::Denied);
    assert!(
        running
            .simulation
            .press(Trigger::HoldPressed, Instant::now())
    );
    assert!(
        running.surface.wait(Duration::from_secs(5), |shown| {
            shown.pills().iter().any(|value| {
                matches!(value, PillValue::Notice(n) if n.text == "Microphone access is off in Windows Settings")
            })
        }),
        "no notice: {:?}",
        running.surface.pills()
    );
    assert!(
        !running
            .simulation
            .wait_pasted(1, Duration::from_millis(300))
    );
    quit(running);
}

#[test]
fn an_elevated_window_gets_the_text_on_the_clipboard() {
    let Some((scratch, running, golden)) = ready_app(
        "an_elevated_window_gets_the_text_on_the_clipboard",
        notepad(true),
    ) else {
        return;
    };
    hold(&running, &support::clip(&golden, "short"));
    let pasted = one_paste(&running);
    assert_eq!(
        pasted.destination,
        Destination::Clipboard(ClipboardReason::TargetElevated)
    );
    assert_eq!(
        pasted.outcome,
        InsertionOutcome::LeftOnClipboard(ClipboardReason::TargetElevated)
    );
    assert!(
        running.surface.wait(Duration::from_secs(5), |shown| {
            shown.pills().iter().any(|value| {
                matches!(value, PillValue::Notice(n)
                    if n.text == "That window runs as administrator. Press Ctrl+V to paste.")
            })
        }),
        "no notice: {:?}",
        running.surface.pills()
    );
    quit(running);
    let entries = run_log(&scratch.0).1;
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].outcome, RunLogOutcome::LeftOnClipboard);
}

#[test]
fn without_a_model_a_press_says_so_and_the_status_offers_the_download() {
    let test = "without_a_model_a_press_says_so_and_the_status_offers_the_download";
    let scratch = Scratch::new(test);
    let (platform, simulation) = simulated(None);
    let running = support::start(&scratch.0, platform, simulation);
    assert_eq!(
        running.surface.wait_model(Duration::from_secs(10)),
        Some(ModelStatus::Missing {
            size: Pin::bundled().size(),
            download: Download::NotStarted
        })
    );
    assert!(
        running
            .simulation
            .press(Trigger::HoldPressed, Instant::now())
    );
    assert!(
        running.surface.wait(Duration::from_secs(5), |shown| {
            shown.pills().iter().any(|value| {
                matches!(value, PillValue::Notice(n)
                    if n.text == "The speech model isn\u{2019}t downloaded yet")
            })
        }),
        "no notice: {:?}",
        running.surface.pills()
    );
    quit(running);
}
