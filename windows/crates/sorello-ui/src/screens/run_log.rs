//! Run Log (ui.md, 4.8; ruling U1): the last 20 dictations, to play, transcribe again, copy or delete; Clear All…
//! with its in-window dialog; and the off and empty states. Times are worded here, from the value's `now` and
//! offset, by [`crate::run_log_time`].
//!
//! The value carries everything the Run Log store gives an entry (`sorello-persistence`'s `LogEntry`) without
//! naming it (ruling U13). The app builds a row from an entry so: `words` is `Text(text)` when the text is not
//! empty, else `CommandOnly { heard }` when something was heard, else `None`; `outcome` maps `inserted`,
//! `left_on_clipboard`, `insertion_failed` and `transcription_failed` one to one; `saved_at` is the date in whole
//! seconds and `duration_seconds` the length rounded to the nearest second; `activity` is the app's (which entry
//! plays, which are transcribed again).

use rune::{El, Tx, col, row, text};

use crate::components::{
    Button, IconButton, Inset, card, dialog, empty_state, glacier_bar, indicator, page,
};
use crate::glyph::Glyph;
use crate::main_window::MainWindow;
use crate::run_log_time::{duration, when};
use crate::status::Indicator;
use crate::strings::{main_window as titles, run_log as words};
use crate::theme::{self, metrics, text as style};

/// An entry's identifier, as the Run Log store gives it.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct EntryId(pub u64);

/// How a dictation ended, as the Run Log shows it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Outcome {
    /// Pasted (for a command alone: Return pressed).
    Pasted,
    /// Left on the clipboard.
    LeftOnClipboard,
    /// The paste failed.
    CouldNotPaste,
    /// Transcription failed.
    CouldNotTranscribe,
}

/// An entry's words.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Words {
    /// What was inserted.
    Text(String),
    /// A command alone ("press enter"), with what was heard.
    CommandOnly {
        /// What was heard.
        heard: String,
    },
    /// Nothing: nothing was heard, or transcription failed. Such an entry cannot be copied.
    None,
}

/// What an entry is doing now.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Activity {
    /// Nothing.
    Idle,
    /// Its recording is playing: its button stops it.
    Playing,
    /// It is being transcribed again: its details show a bar and its actions wait.
    Retrying,
}

/// An entry.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct RunLogRow {
    /// Names it in actions.
    pub id: EntryId,
    /// When it was saved: seconds since the Unix epoch.
    pub saved_at: i64,
    /// Its words.
    pub words: Words,
    /// How it ended.
    pub outcome: Outcome,
    /// How long the recording was, in whole seconds.
    pub duration_seconds: u32,
    /// What it is doing now.
    pub activity: Activity,
}

/// What the Run Log shows.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum RunLogValue {
    /// Keeping a Run Log is off.
    Off,
    /// On, with the entries newest first (at most 20), worded against `now` (seconds since the Unix epoch) at
    /// `utc_offset` seconds east of UTC (ruling U1).
    On {
        /// The entries.
        entries: Vec<RunLogRow>,
        /// The time now. The app replaces the value at least once a minute while the Run Log is shown, so "5 min
        /// ago" moves on.
        now: i64,
        /// The local time's offset from UTC, in seconds.
        utc_offset: i32,
        /// Whether Clear All is asking to be confirmed: the dialog shows while this is true.
        confirming_clear: bool,
    },
}

/// What the user did on the Run Log.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum RunLogAction {
    /// Play an entry's recording.
    Play(EntryId),
    /// Stop playing.
    StopPlayback,
    /// Transcribe an entry again.
    Retry(EntryId),
    /// Copy an entry's words (its text, or what was heard for a command alone).
    Copy(EntryId),
    /// Delete an entry.
    Delete(EntryId),
    /// Ask to clear everything: the app sets `confirming_clear`.
    AskClearAll,
    /// Clear everything.
    ConfirmClearAll,
    /// Don't (Cancel or Escape in the dialog).
    DismissClearAll,
    /// Turn the Run Log on.
    TurnOn,
}

/// How long Copy says "Copied" after a press, on the window's clock.
const COPIED_FOR: f64 = 1.4;

/// The diameter of an entry's play button.
const PLAY_DIAMETER: f32 = 28.0;

/// What the Run Log keeps for itself: which entry was copied a moment ago, and until when (`Tx::clock` seconds).
#[derive(Debug, Default)]
pub(crate) struct Local {
    copied: Option<Copied>,
}

#[derive(Clone, Copy, Debug)]
struct Copied {
    entry: EntryId,
    until: f64,
}

/// Ends the "Copied" moment once the window's clock passes it, and says whether that changed what is drawn. The main
/// window's poll calls this each frame (it is woken for it with `Tx::wake_at` when Copy is pressed); without a poll,
/// Copy goes on saying "Copied" until something else redraws the page.
pub fn poll(w: &mut MainWindow, clock: f64, _tx: &mut Tx) -> bool {
    match w.local.run_log.copied {
        Some(copied) if clock >= copied.until => {
            w.local.run_log.copied = None;
            true
        }
        _ => false,
    }
}

const KEY: &str = "run-log";

fn report(action: RunLogAction) -> impl Fn(&mut MainWindow, &mut Tx) + 'static {
    move |w: &mut MainWindow, _: &mut Tx| w.report(action)
}

/// The page.
pub(crate) fn view(w: &MainWindow) -> El {
    let RunLogValue::On {
        entries,
        now,
        utc_offset,
        confirming_clear,
    } = &w.value().run_log
    else {
        return page(KEY, titles::RUN_LOG, None, [off_state()]);
    };
    if entries.is_empty() {
        let empty = empty_state(
            "run-log/empty",
            Glyph::History,
            words::EMPTY_TITLE,
            words::EMPTY_SENTENCE,
            None,
        );
        return with_dialog(page(KEY, titles::RUN_LOG, None, [empty]), *confirming_clear);
    }
    let copied = w.local.run_log.copied.map(|c| c.entry);
    let clear_all = Button::destructive("run-log/clear-all", words::CLEAR_ALL)
        .build(report(RunLogAction::AskClearAll));
    let list = card(
        "run-log/entries",
        Inset::Custom((metrics::ROW_SIDE + PLAY_DIAMETER + 12.0) as u16),
        entries
            .iter()
            .map(|entry| entry_row(entry, *now, *utc_offset, copied == Some(entry.id))),
    );
    with_dialog(
        page(KEY, titles::RUN_LOG, Some(clear_all), [list]),
        *confirming_clear,
    )
}

fn off_state() -> El {
    empty_state(
        "run-log/off",
        Glyph::HistoryOff,
        words::OFF_TITLE,
        words::OFF_SENTENCE,
        Some(
            Button::primary("run-log/turn-on", words::TURN_ON).build(report(RunLogAction::TurnOn)),
        ),
    )
}

/// The page, with the Clear All dialog over the whole window while it is asked for.
fn with_dialog(page: El, confirming: bool) -> El {
    if !confirming {
        return page;
    }
    let buttons = vec![
        Button::quiet("run-log/clear-dialog/cancel", words::CANCEL)
            .build(report(RunLogAction::DismissClearAll)),
        Button::primary_destructive("run-log/clear-dialog/confirm", words::CLEAR_ALL_CONFIRM)
            .build(report(RunLogAction::ConfirmClearAll)),
    ];
    page.portal(
        "main-window",
        dialog(
            "run-log/clear-dialog",
            words::CLEAR_TITLE,
            words::CLEAR_SENTENCE,
            buttons,
            report(RunLogAction::DismissClearAll),
        ),
    )
}

fn entry_row(entry: &RunLogRow, now: i64, utc_offset: i32, copied: bool) -> El {
    let id = entry.id;
    let key = |part: &str| format!("run-log/entry/{}/{part}", id.0);
    let retrying = entry.activity == Activity::Retrying;
    let playing = entry.activity == Activity::Playing;

    let (glyph, name, action) = if playing {
        (Glyph::Stop, words::STOP, RunLogAction::StopPlayback)
    } else {
        (Glyph::Play, words::PLAY, RunLogAction::Play(id))
    };
    let play = IconButton::new(key("play"), glyph, name)
        .diameter(PLAY_DIAMETER)
        .island()
        .nudge(if playing { 0.0 } else { 1.0 })
        .help(words::PLAY_HELP)
        .build(report(action));

    let details = if retrying {
        row()
            .key(key("retrying"))
            .gap(8.0)
            .center_y()
            .role("status")
            .label(words::TRANSCRIBING_AGAIN)
            .child(glacier_bar(key("bar"), 80.0, None))
            .child(
                text(words::TRANSCRIBING_AGAIN)
                    .font(style::DETAIL)
                    .color(theme::secondary())
                    .a11y_hidden(),
            )
    } else {
        details(entry, now, utc_offset).key(key("details"))
    };
    let body = col()
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .gap(5.0)
        .child(entry_words(&entry.words).key(key("words")))
        .child(details);

    let has_words = entry.words != Words::None;
    let (copy_glyph, copy_name) = if copied {
        (Glyph::Check, words::COPIED)
    } else {
        (Glyph::Copy, words::COPY)
    };
    let actions = row()
        .gap(2.0)
        .center_y()
        .child(
            IconButton::new(key("retry"), Glyph::Retry, words::TRANSCRIBE_AGAIN)
                .enabled(!retrying)
                .help(words::TRANSCRIBE_AGAIN_HELP)
                .build(report(RunLogAction::Retry(id))),
        )
        .child(
            IconButton::new(key("copy"), copy_glyph, copy_name)
                .enabled(!retrying && has_words)
                .build(move |w: &mut MainWindow, tx: &mut Tx| {
                    w.report(RunLogAction::Copy(id));
                    let until = tx.clock() + COPIED_FOR;
                    w.local.run_log.copied = Some(Copied { entry: id, until });
                    tx.wake_at(until);
                }),
        )
        .child(
            IconButton::new(key("delete"), Glyph::Trash, words::DELETE)
                .destructive()
                .enabled(!retrying)
                .build(report(RunLogAction::Delete(id))),
        );

    row()
        .key(key("row"))
        .w_full()
        .px(metrics::ROW_SIDE)
        .py(11.0)
        .gap(12.0)
        .items_start()
        .child(play)
        .child(body)
        .child(actions)
}

/// The entry's words: the text (at most three lines, selectable); what was heard for a command alone, quoted and
/// quieter; or "No text".
fn entry_words(entry_words: &Words) -> El {
    let quiet = theme::body(13.0, 400.0).italic();
    match entry_words {
        Words::Text(inserted) => text(inserted.as_str())
            .font(style::ROW_TITLE)
            .color(theme::ink())
            .wrap()
            .max_lines(3)
            .selectable(true),
        Words::CommandOnly { heard } => row()
            .gap(6.0)
            .items_baseline()
            .child(Glyph::Return.el(11.0, theme::secondary()))
            .child(
                text(words::heard(heard))
                    .font(quiet)
                    .color(theme::secondary())
                    .truncate()
                    .shrink(),
            )
            .child(
                text(words::COMMAND_ONLY)
                    .font(style::DETAIL)
                    .color(theme::secondary())
                    .truncate()
                    .shrink(),
            ),
        Words::None => text(words::NO_TEXT).font(quiet).color(theme::secondary()),
    }
}

/// "Just now · Pasted · 0:03": when, how it ended (with an ember warning when it went wrong), and how long, on one
/// line. Read as one phrase, the separators unspoken.
fn details(entry: &RunLogRow, now: i64, utc_offset: i32) -> El {
    let time = when(entry.saved_at, now, utc_offset);
    let outcome = match (&entry.words, entry.outcome) {
        (Words::CommandOnly { .. }, Outcome::Pasted) => words::RETURN_PRESSED,
        (_, Outcome::Pasted) => words::PASTED,
        (_, Outcome::LeftOnClipboard) => words::LEFT_ON_CLIPBOARD,
        (_, Outcome::CouldNotPaste) => words::COULD_NOT_PASTE,
        (_, Outcome::CouldNotTranscribe) => words::COULD_NOT_TRANSCRIBE,
    };
    let problem = matches!(
        entry.outcome,
        Outcome::CouldNotPaste | Outcome::CouldNotTranscribe
    );
    let length = duration(entry.duration_seconds);
    let part = |content: String, font| {
        text(content)
            .font(font)
            .color(theme::secondary())
            .truncate()
            .a11y_hidden()
    };
    let separator = || part(words::SEPARATOR.to_string(), style::DETAIL);
    let mut outcome_el = row().gap(3.0).center_y();
    if problem {
        outcome_el = outcome_el.child(indicator(Indicator::Problem, 7.0));
    }
    outcome_el = outcome_el.child(part(outcome.to_string(), style::DETAIL));
    row()
        .gap(6.0)
        .center_y()
        .role("group")
        .label(format!("{time}, {outcome}, {}", words::long(&length)))
        .child(part(time, style::DETAIL))
        .child(separator())
        .child(outcome_el)
        .child(separator())
        .child(part(length, theme::tabular(style::DETAIL)))
}
