//! Setup (ui.md, 5): the window a new user sees first. Welcome, the speech model and its download (only when the
//! model was missing as setup opened), the microphone (only while Windows blocks it, ruling W1), Hold to Talk's
//! shortcut, and a live test into a field of its own.
//!
//! Its Rune state is a [`SetupWindow`]. `sorello-app` makes it with the first [`SetupValue`] and the sending end of
//! a channel, registers [`view`] and [`on_key`] in a window of [`WINDOW_SIZE`] that cannot be resized, replaces the
//! value whole with [`SetupWindow::set`] whenever anything it shows changes, and handles every [`SetupAction`]. The
//! app owns which step shows: the window reports [`SetupAction::Next`] and [`SetupAction::Back`], and the app
//! answers with a value at the step [`SetupSteps::next`] or [`SetupSteps::previous`] names.

use std::fmt;
use std::sync::mpsc::Sender;

use rune::{Cx, El, Key, KeyEvent, Spring, SpringPair, Transition, Tx, col, el, row, text};

use crate::components::{
    Button, ButtonSize, FieldText, Inset, RecorderClear, Row, TextField, card, glacier_bar,
    indicator, inline_message, mark_emblem, recorder_row, status_label,
};
use crate::glyph::Glyph;
use crate::keys::KeyCombo;
use crate::screens::shortcuts::{Recorder, ShortcutKind};
use crate::status::{
    AppStatus, Download, DownloadProblem, Indicator, MicrophoneAccess, ModelProblem, ModelStatus,
    megabytes, size_megabytes,
};
use crate::strings::{general as shared, setup as words, shortcuts as shortcut_words};
use crate::theme::{self, tabular, text as style};

/// The setup window's size in DIPs, at every step and in every state. It cannot be resized.
pub const WINDOW_SIZE: (f32, f32) = (600.0, 620.0);

/// The pips' spring when the step changes: the body spring (response 0.26 s, damping 0.88).
fn pip_spring() -> Spring {
    Spring::from_response(0.26, 0.88)
}

/// The step's slide and fade (response 0.3 s, damping 0.9). With animations off Rune turns it into a short fade in
/// place.
fn step_spring() -> Spring {
    Spring::from_response(0.3, 0.9)
}

/// How far a step slides as it comes and goes.
const SLIDE: f32 = 24.0;

/// A step of setup, in setup's order.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum SetupStep {
    /// The mark, the app's name and its three promises.
    Welcome,
    /// The speech model's download.
    Model,
    /// Windows' microphone privacy setting, while it blocks Sorello.
    Microphone,
    /// Hold to Talk's keys.
    Shortcut,
    /// A dictation into a field of setup's own.
    Test,
}

impl SetupStep {
    /// Every step, in order.
    pub const ALL: [SetupStep; 5] = [
        SetupStep::Welcome,
        SetupStep::Model,
        SetupStep::Microphone,
        SetupStep::Shortcut,
        SetupStep::Test,
    ];

    fn key(self) -> &'static str {
        match self {
            SetupStep::Welcome => "welcome",
            SetupStep::Model => "model",
            SetupStep::Microphone => "microphone",
            SetupStep::Shortcut => "shortcut",
            SetupStep::Test => "test",
        }
    }
}

/// Which of the two optional steps a setup has. Welcome, the shortcut and the test are in every setup, and the
/// order is always [`SetupStep::ALL`]'s, so a setup's steps cannot be out of order, repeated or missing one of the
/// three. The app decides both when setup opens and keeps them for that setup.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct SetupSteps {
    /// The model was not on the PC as setup opened (or setup, already open, was brought forward to the model).
    pub model: bool,
    /// Windows blocked the microphone as setup opened.
    pub microphone: bool,
}

impl SetupSteps {
    fn has(self, step: SetupStep) -> bool {
        match step {
            SetupStep::Model => self.model,
            SetupStep::Microphone => self.microphone,
            SetupStep::Welcome | SetupStep::Shortcut | SetupStep::Test => true,
        }
    }

    /// This setup's steps in order, `showing` among them: a step the setup lacks joins the list in its place while
    /// it shows.
    pub fn list(self, showing: SetupStep) -> Vec<SetupStep> {
        SetupStep::ALL
            .into_iter()
            .filter(|step| self.has(*step) || *step == showing)
            .collect()
    }

    /// The step after `from` in this setup; `None` after the test.
    pub fn next(self, from: SetupStep) -> Option<SetupStep> {
        let list = self.list(from);
        let index = list.iter().position(|s| *s == from)?;
        list.get(index + 1).copied()
    }

    /// The step before `from` in this setup; `None` before the welcome.
    pub fn previous(self, from: SetupStep) -> Option<SetupStep> {
        let list = self.list(from);
        let index = list.iter().position(|s| *s == from)?;
        index.checked_sub(1).map(|i| list[i])
    }
}

/// Everything setup shows, replaced whole.
#[derive(Clone, PartialEq, Debug)]
pub struct SetupValue {
    /// The app's name as the build gives it, for the welcome.
    pub app_name: String,
    /// The optional steps this setup has.
    pub steps: SetupSteps,
    /// The step showing.
    pub step: SetupStep,
    /// The app's state: the model and its download, the microphone's access. The same value the main window shows.
    pub status: AppStatus,
    /// Hold to Talk's recorder. Idle with no keys is not drawn as anything but "Not set": the app never sends it.
    pub hold: Recorder,
    /// Hold to Talk's default keys, for the recorder's Undo button.
    pub default_hold: KeyCombo,
    /// What the test field holds, as the app last heard it. Applied to the field only when the app changes it, so
    /// the caret never jumps.
    pub test_text: String,
}

/// What the user did in setup.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum SetupAction {
    /// Go on to the next step (Get Started, Continue, Not Now).
    Next,
    /// Go back to the previous step.
    Back,
    /// Start the model's download, or start it again after it failed or a file was found damaged.
    Download,
    /// Load the model again.
    RetryModel,
    /// Open Windows' microphone privacy settings (`ms-settings:privacy-microphone`).
    OpenMicrophoneSettings,
    /// The test field's text changed to this (typed, or a dictation pasted in).
    EditTestText(String),
    /// Setup is done: close it.
    Finish,
    /// Start listening for Hold to Talk's new keys.
    RecordShortcut,
    /// Stop listening without changing anything: the well clicked again, or the shortcut step left while it listened.
    CancelRecording,
    /// Put Hold to Talk back on its default keys.
    ResetShortcut,
}

/// Setup's Rune state.
pub struct SetupWindow {
    value: SetupValue,
    actions: Sender<SetupAction>,
    test: FieldText,
}

impl fmt::Debug for SetupWindow {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SetupWindow")
            .field("value", &self.value)
            .finish_non_exhaustive()
    }
}

impl SetupWindow {
    /// The window showing `value`, reporting on `actions`.
    pub fn new(value: SetupValue, actions: Sender<SetupAction>) -> Self {
        let test = FieldText::default();
        test.observe(&value.test_text);
        SetupWindow {
            value,
            actions,
            test,
        }
    }

    /// Replaces the value. Returns whether it changed, for `AppHandle::update_if(|w, tx| w.set(value, tx))`.
    ///
    /// A new step slides in: the change comes from the app, not from input in this window, so Rune would otherwise
    /// apply it at once, and `set` asks `tx` to animate it. Leaving the shortcut step while its recorder still
    /// listens reports [`SetupAction::CancelRecording`], since the recorder is no longer on the screen. The test
    /// field takes the value's text only when the app changed it, so a change elsewhere in the value (the
    /// download's progress) never takes back typing the app has not echoed yet.
    pub fn set(&mut self, value: SetupValue, tx: &mut Tx) -> bool {
        if value == self.value {
            return false;
        }
        if self.value.step == SetupStep::Shortcut
            && value.step != SetupStep::Shortcut
            && value.hold == Recorder::Listening
        {
            self.report(SetupAction::CancelRecording);
        }
        if value.step != self.value.step {
            tx.animated();
        }
        self.test.observe(&value.test_text);
        self.value = value;
        true
    }

    /// The value shown now.
    pub fn value(&self) -> &SetupValue {
        &self.value
    }

    /// Reports `action` to `sorello-app`. Never waits. A closed channel (the app is quitting) drops it.
    pub fn report(&self, action: SetupAction) {
        let _ = self.actions.send(action);
    }
}

/// Setup's keys: Enter presses the step's primary button, except on the test (a dictation ending in "press enter"
/// posts Return into the test field, and that must not close setup) and while the shortcut is being recorded.
/// Register it with `AppSpec::on_key`; a focused control that takes Enter itself keeps it.
pub fn on_key(w: &mut SetupWindow, event: &KeyEvent, _tx: &mut Tx) -> bool {
    let plain = !(event.mods.ctrl || event.mods.alt || event.mods.shift || event.mods.cmd);
    if event.key != Key::Enter || !plain || !answers_enter(&w.value) {
        return false;
    }
    w.report(buttons(&w.value).primary.1);
    true
}

fn answers_enter(value: &SetupValue) -> bool {
    match value.step {
        SetupStep::Test => false,
        SetupStep::Shortcut => value.hold != Recorder::Listening,
        SetupStep::Welcome | SetupStep::Model | SetupStep::Microphone => true,
    }
}

/// A step's buttons: the primary, and the quiet one beside it.
struct Buttons {
    primary: (&'static str, SetupAction),
    secondary: Option<(&'static str, SetupAction)>,
}

/// Every step can be left without granting anything; once the download has started the way on is Continue, and it
/// goes on behind the later steps. The model's step offers the remedy for the state it shows, and Continue only while
/// the model is ready or loading (ruling A31).
fn buttons(value: &SetupValue) -> Buttons {
    let only = |label, action| Buttons {
        primary: (label, action),
        secondary: None,
    };
    let or_not_now = |label, action| Buttons {
        primary: (label, action),
        secondary: Some((words::NOT_NOW, SetupAction::Next)),
    };
    match value.step {
        SetupStep::Welcome => only(words::GET_STARTED, SetupAction::Next),
        SetupStep::Model => match value.status.model {
            ModelStatus::Missing {
                download: Download::NotStarted,
                ..
            } => or_not_now(shared::DOWNLOAD, SetupAction::Download),
            ModelStatus::Missing {
                download: Download::Failed(_),
                ..
            } => or_not_now(shared::TRY_AGAIN, SetupAction::Download),
            // A damaged copy is not done: downloading it again is the way on (ruling A19).
            ModelStatus::Damaged { .. } => or_not_now(shared::DOWNLOAD, SetupAction::Download),
            ModelStatus::Failed(_) => or_not_now(shared::RETRY, SetupAction::RetryModel),
            ModelStatus::Missing {
                download: Download::Downloading { .. },
                ..
            }
            | ModelStatus::Ready
            | ModelStatus::Preparing => only(words::CONTINUE, SetupAction::Next),
        },
        SetupStep::Microphone => match value.status.microphone {
            MicrophoneAccess::Blocked => {
                or_not_now(shared::OPEN_SETTINGS, SetupAction::OpenMicrophoneSettings)
            }
            MicrophoneAccess::Allowed | MicrophoneAccess::Unknown => {
                only(words::CONTINUE, SetupAction::Next)
            }
        },
        SetupStep::Shortcut => only(words::CONTINUE, SetupAction::Next),
        SetupStep::Test => only(words::DONE, SetupAction::Finish),
    }
}

fn report(action: SetupAction) -> impl Fn(&mut SetupWindow, &mut Tx) + 'static {
    move |w: &mut SetupWindow, _: &mut Tx| w.report(action.clone())
}

/// Setup's view: the pips, the step, the buttons, over the screen colour.
pub fn view(w: &SetupWindow, _cx: &mut Cx<SetupWindow>) -> El {
    let value = &w.value;
    let content = match value.step {
        SetupStep::Welcome => welcome(value),
        SetupStep::Model => model_step(value),
        SetupStep::Microphone => microphone_step(value),
        SetupStep::Shortcut => shortcut_step(value),
        SetupStep::Test => test_step(w),
    };
    let slide = Transition::asymmetric(
        Transition::offset(SLIDE, 0.0).combined(Transition::opacity()),
        Transition::offset(-SLIDE, 0.0).combined(Transition::opacity()),
    )
    .springs(SpringPair::new(step_spring(), step_spring()));
    let step = content
        .key(format!("setup/step/{}", value.step.key()))
        .transition(slide);
    col()
        .key("setup")
        .w_full()
        .h_full()
        .fill(theme::screen())
        .child(pips(value).mt(18.0))
        .child(
            col()
                .key("setup/body")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .center()
                .child(step),
        )
        .child(button_row(value))
}

/// One capsule per step: the current one 22 wide in white, those before it at half white, those after at a fifth.
fn pips(value: &SetupValue) -> El {
    let list = value.steps.list(value.step);
    let current = list.iter().position(|s| *s == value.step).unwrap_or(0);
    let mut pips = row()
        .key("setup/pips")
        .gap(6.0)
        .center_y()
        .role("progressbar")
        .label(words::PROGRESS)
        .a11y_value(words::position(current + 1, list.len()))
        .range_value((current + 1) as f64, 1.0, list.len() as f64);
    for (index, step) in list.iter().enumerate() {
        let opacity = match index.cmp(&current) {
            std::cmp::Ordering::Less => 0.5,
            std::cmp::Ordering::Equal => 1.0,
            std::cmp::Ordering::Greater => 0.2,
        };
        let width = if index == current { 22.0 } else { 6.0 };
        pips = pips.child(
            el().key(format!("setup/pips/{}", step.key()))
                .size(width, 6.0)
                .radius(3.0)
                .fill(theme::ink_alpha(opacity))
                .motion(pip_spring())
                .a11y_hidden(),
        );
    }
    row().w_full().center().child(pips)
}

fn button_row(value: &SetupValue) -> El {
    let buttons = buttons(value);
    let mut line = row()
        .key("setup/buttons")
        .w_full()
        .px(24.0)
        .py(20.0)
        .gap(10.0)
        .center_y();
    if value.steps.previous(value.step).is_some() {
        line = line.child(
            Button::quiet("setup/back", words::BACK)
                .glyph(Glyph::Back)
                .build(report(SetupAction::Back)),
        );
    }
    line = line.child(el().grow(1.0));
    if let Some((label, action)) = buttons.secondary {
        line = line.child(Button::quiet("setup/secondary", label).build(report(action)));
    }
    let (label, action) = buttons.primary;
    line.child(
        Button::primary("setup/primary", label)
            .size(ButtonSize::Large)
            .build(report(action)),
    )
}

/// A step's column: at most 440 wide with 32 at each side, its glyph, title and line centred, then its content.
fn column() -> El {
    col()
        .w_full()
        .max_w(440.0 + 2.0 * 32.0)
        .px(32.0)
        .items_center()
}

fn step_layout(glyph: Glyph, title: &str, line: String, content: Option<El>) -> El {
    let mut step = column()
        .child(
            row()
                .h(44.0)
                .center()
                .child(glyph.el(34.0, theme::ink()))
                .mb(18.0),
        )
        .child(
            text(title.to_string())
                .key("setup/title")
                .font(theme::display(32.0))
                .color(theme::ink())
                .align(rune::Align::Center)
                .role("heading"),
        )
        .child(
            text(line)
                .key("setup/line")
                .font(theme::body(14.0, 400.0))
                .color(theme::secondary())
                .wrap()
                .align(rune::Align::Center)
                .w_full()
                .mt(10.0),
        );
    if let Some(content) = content {
        step = step.child(content.mt(28.0));
    }
    step
}

fn welcome(value: &SetupValue) -> El {
    let promise = |glyph: Glyph, words: &'static str| {
        col()
            .grow(1.0)
            .gap(8.0)
            .items_center()
            .child(row().h(24.0).center().child(glyph.el(18.0, theme::ink())))
            .child(
                text(words)
                    .font(theme::body(11.5, 500.0))
                    .color(theme::secondary())
                    .align(rune::Align::Center)
                    .wrap(),
            )
    };
    column()
        .child(mark_emblem("setup/welcome/mark", 1.4).mb(30.0))
        .child(
            text(value.app_name.clone())
                .key("setup/welcome/name")
                .font(theme::display(52.0))
                .color(theme::ink())
                .role("heading"),
        )
        .child(
            row()
                .key("setup/welcome/promises")
                .w_full()
                .mt(30.0)
                .px(12.0)
                .py(18.0)
                .gap(8.0)
                .items_start()
                .radius(16.0)
                .fill(theme::card())
                .role("group")
                .label(words::PROMISES)
                .child(promise(Glyph::Laptop, words::ON_THIS_PC).a11y_hidden())
                .child(promise(Glyph::EyeOff, words::NOTHING_SENT).a11y_hidden())
                .child(promise(Glyph::Lock, words::KEPT_ONLY_HERE).a11y_hidden()),
        )
}

/// The download's reason for stopping, as General words it.
fn download_problem(why: DownloadProblem, size: u64) -> String {
    match why {
        DownloadProblem::Connection => shared::DOWNLOAD_CONNECTION.to_string(),
        DownloadProblem::Server => shared::DOWNLOAD_SERVER.to_string(),
        DownloadProblem::Check => shared::DOWNLOAD_CHECK.to_string(),
        DownloadProblem::Disk => shared::download_disk(&size_megabytes(size)),
    }
}

/// Why a model on the PC does not work, as General words it.
fn model_problem(problem: ModelProblem) -> &'static str {
    match problem {
        ModelProblem::CouldNotLoad => shared::MODEL_COULD_NOT_LOAD,
        ModelProblem::Stopped => shared::MODEL_STOPPED,
    }
}

/// "62 MB of 106 MB": what has arrived, never rounded up, of the size.
fn progress(received: u64, size: u64) -> String {
    shared::model_progress(&megabytes(received.min(size)), &size_megabytes(size))
}

/// An aurora check before words in ink: something is done.
fn done_line(key: &str, words: &'static str) -> El {
    row()
        .key(key.to_string())
        .gap(6.0)
        .center_y()
        .role("status")
        .label(words)
        // The Mac's check is 11 bold; the kit's small check is drawn inside a padded 16-unit box with a thin
        // stroke, and at 16 its mark is about the Mac's 11.
        .child(Glyph::Check.el(16.0, theme::aurora()))
        .child(
            text(words)
                .font(theme::body(12.5, 500.0))
                .color(theme::ink())
                .a11y_hidden(),
        )
}

fn model_step(value: &SetupValue) -> El {
    // The model's step exists only when the model was missing or damaged as setup opened; its size then comes from
    // the pin through the status (rulings U15, A19). Once the model is whole on the PC the status no longer carries
    // a size, and the line says only what the step promises; the content says whether it works (ruling A31).
    let (line, content) = match value.status.model {
        ModelStatus::Missing { size, download } => {
            let content = match download {
                Download::NotStarted => None,
                Download::Downloading { received } => {
                    let fraction = if size == 0 {
                        0.0
                    } else {
                        received.min(size) as f64 / size as f64
                    };
                    let progress = progress(received, size);
                    Some(
                        col()
                            .key("setup/model/download")
                            .w(280.0)
                            .gap(10.0)
                            .items_center()
                            .role("progressbar")
                            .label(words::DOWNLOADING)
                            .a11y_value(progress.clone())
                            .range_value(fraction, 0.0, 1.0)
                            .child(glacier_bar("setup/model/bar", 280.0, Some(fraction)))
                            .child(
                                text(progress)
                                    .key("setup/model/progress")
                                    .font(tabular(style::DETAIL))
                                    .color(theme::secondary())
                                    .a11y_hidden(),
                            ),
                    )
                }
                Download::Failed(why) => Some(inline_message(
                    "setup/model/problem",
                    &download_problem(why, size),
                )),
            };
            (words::model_line(&size_megabytes(size)), content)
        }
        ModelStatus::Damaged { size } => (
            words::model_line(&size_megabytes(size)),
            Some(inline_message("setup/model/problem", shared::MODEL_DAMAGED)),
        ),
        // On the PC but not working: not done, and the reason is the one General and the test step give (A31).
        ModelStatus::Failed(problem) => (
            words::MODEL_LINE_DONE.to_string(),
            Some(inline_message(
                "setup/model/problem",
                model_problem(problem),
            )),
        ),
        ModelStatus::Ready | ModelStatus::Preparing => (
            words::MODEL_LINE_DONE.to_string(),
            Some(done_line("setup/model/done", words::MODEL_DONE)),
        ),
    };
    step_layout(Glyph::Download, words::MODEL_TITLE, line, content)
}

fn microphone_step(value: &SetupValue) -> El {
    let row = Row::new("setup/microphone", shared::MICROPHONE);
    let row = match value.status.microphone {
        MicrophoneAccess::Blocked => row
            .glyph(Glyph::MicOff)
            .detail(shared::MICROPHONE_BLOCKED_DETAIL)
            .accessory(status_label(
                "setup/microphone/state",
                Indicator::Problem,
                shared::NOT_ALLOWED,
            )),
        MicrophoneAccess::Allowed => row.glyph(Glyph::Mic).accessory(status_label(
            "setup/microphone/state",
            Indicator::Ready,
            shared::ALLOWED,
        )),
        MicrophoneAccess::Unknown => row.glyph(Glyph::Mic).accessory(status_label(
            "setup/microphone/state",
            Indicator::Neutral,
            shared::NOT_CHECKED,
        )),
    };
    step_layout(
        Glyph::Mic,
        words::MICROPHONE_TITLE,
        words::MICROPHONE_LINE.to_string(),
        Some(card("setup/microphone-card", Inset::Glyphs, [row.build()])),
    )
}

fn shortcut_step(value: &SetupValue) -> El {
    let title = ShortcutKind::HoldToTalk.title();
    let (refusal, at_default) = match &value.hold {
        Recorder::Idle { keys, refusal } => (
            refusal.map(|r| r.message()),
            keys.as_ref() == Some(&value.default_hold),
        ),
        Recorder::Listening => (None, false),
    };
    let clear = RecorderClear::Undo {
        name: shortcut_words::use_default(&value.default_hold.inline_label(), title),
        visible: !at_default,
    };
    let recorder = recorder_row(
        "setup/hold",
        title,
        &value.hold,
        refusal.as_deref(),
        clear,
        |w: &mut SetupWindow, _: &mut Tx| {
            let action = match w.value.hold {
                Recorder::Listening => SetupAction::CancelRecording,
                Recorder::Idle { .. } => SetupAction::RecordShortcut,
            };
            w.report(action);
        },
        report(SetupAction::ResetShortcut),
    );
    step_layout(
        Glyph::Keyboard,
        words::SHORTCUT_TITLE,
        words::SHORTCUT_LINE.to_string(),
        Some(card("setup/hold-card", Inset::Words, [recorder])),
    )
}

const TEST_FIELD: &str = "setup/test/field";

fn test_step(w: &SetupWindow) -> El {
    let value = &w.value;
    let keys = match &value.hold {
        Recorder::Idle {
            keys: Some(keys), ..
        } => keys.inline_label(),
        _ => value.default_hold.inline_label(),
    };
    let field = TextField::synced(
        TEST_FIELD,
        w,
        |w: &mut SetupWindow| &mut w.test,
        &w.test,
        |w: &SetupWindow| w.value.test_text.as_str(),
    )
    .placeholder(words::TEST_PLACEHOLDER)
    .label(words::TEST_FIELD)
    .lines(4, 6)
    .large()
    .on_change(|w: &mut SetupWindow, text: &str| {
        w.report(SetupAction::EditTestText(text.to_string()));
    })
    .build();
    let mut content = col().w_full().gap(12.0).child(field);
    if let Some(outcome) = test_outcome(value) {
        content = content.child(outcome);
    }
    step_layout(
        Glyph::TextCursor,
        words::TEST_TITLE,
        words::test_line(&keys),
        Some(content),
    )
    // The field takes focus as the step appears, so a dictation lands in it by the ordinary paste.
    .on_mount(|_: &mut SetupWindow, tx: &mut Tx| tx.focus(TEST_FIELD, false))
}

/// What the test waits for, or that it worked; nothing while the model is ready and the field is empty.
fn test_outcome(value: &SetupValue) -> Option<El> {
    let waiting = |words: String| {
        row()
            .key("setup/test/outcome")
            .w_full()
            .gap(8.0)
            .items_start()
            .role("status")
            .label(words.clone())
            .child(indicator(Indicator::Preparing, 7.0))
            .child(
                text(words)
                    .font(style::DETAIL)
                    .color(theme::secondary())
                    .wrap()
                    .shrink()
                    .a11y_hidden(),
            )
    };
    let remedy = |message: &str, button: El| {
        row()
            .key("setup/test/outcome")
            .w_full()
            .gap(8.0)
            .items_baseline()
            .child(
                inline_message("setup/test/problem", message)
                    .grow(1.0)
                    .shrink(),
            )
            .child(button)
    };
    let download = || {
        Button::primary("setup/test/download", shared::DOWNLOAD)
            .size(ButtonSize::Compact)
            .help(shared::DOWNLOAD_HELP)
            .build(report(SetupAction::Download))
    };
    Some(match value.status.model {
        ModelStatus::Missing {
            size,
            download: Download::Downloading { received },
        } => waiting(words::test_downloading(&progress(received, size))),
        ModelStatus::Missing { .. } => remedy(words::TEST_NOT_DOWNLOADED, download()),
        ModelStatus::Failed(problem) => remedy(
            model_problem(problem),
            Button::primary("setup/test/retry", shared::RETRY)
                .size(ButtonSize::Compact)
                .help(shared::RETRY_HELP)
                .build(report(SetupAction::RetryModel)),
        ),
        ModelStatus::Damaged { size } => {
            remedy(&shared::model_damaged(&size_megabytes(size)), download())
        }
        ModelStatus::Preparing => waiting(words::TEST_PREPARING.to_string()),
        ModelStatus::Ready if value.test_text.is_empty() => return None,
        ModelStatus::Ready => done_line("setup/test/works", words::IT_WORKS),
    })
}
