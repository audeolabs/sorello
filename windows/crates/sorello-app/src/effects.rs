//! What a window's action or another thread's event asks the app to do, as a closed set of values, and the one place
//! they are done.
//!
//! Each window's effect function (`screens`, `setup`, `tray`) and each event's (`events`, ruling A36) is pure: it
//! reads [`Facts`](crate::facts::Facts) and answers a list of [`Effect`]s. The app thread performs the list in order
//! with `AppState::perform_all`, which is the only code that writes a store, tells the session, the engine, the
//! download, the player or the keyboard what changed, or asks the surface to open something. A refused effect (a
//! change a store would not take) is recorded where its screen shows it, and ends the list: the effects after it
//! assumed it was made.

use std::fmt;
use std::time::Instant;

use sorello_core::bindings::{ShortcutAction, ShortcutBinding};
use sorello_core::{
    DictationStyle, DoubleTap, EngineReadiness, InsertionContext, MicrophoneId, Trigger,
};
use sorello_dictionary::Edit;
use sorello_persistence::{LogEntryId, MacroError, MacroId, Settings};
use sorello_ui::screens::about::NoticeId;
use sorello_ui::screens::run_log::Words;
use sorello_win_shortcuts::binding_problem;

use crate::app::{AppEvent, AppState, Arming, SamplesFor, Window};
use crate::diagnostics::AppDiagnostic;
use crate::facts::{MacroDraft, Playback, SetupDraft, WordDraft};
use crate::rules::session_rules;
use crate::screens;

/// Something the app thread does for a window. Closed: a window asks for nothing else.
#[derive(Clone, PartialEq, Debug)]
pub(crate) enum Effect {
    /// Change one setting, then pass the settings on (session, text rules, Run Log keeping).
    Settings(SettingsChange),
    /// Add, change or remove a voice macro, then pass the text rules on. Refused with the store's reason, which
    /// the Rules screen shows.
    Macro(MacroOp),
    /// Change the dictionary. Refused with the dictionary's reason, which the Dictionary screen shows. Can take
    /// 0.6 s on Windows; that is why it runs here, never on the UI thread.
    Dictionary(Edit),
    /// Delete one Run Log entry and its audio; its playback, if playing, stops, and its retry, if under way, is
    /// dropped, which cancels it (ruling A39).
    RunLogDelete(LogEntryId),
    /// Delete every Run Log entry, and make the session forget the text Paste Again would insert (the
    /// persistence contract: a cleared log leaves nothing dictated behind). Ends the clear's confirmation.
    RunLogClear,
    /// Transcribe an entry's audio again with today's dictionary (no app) and today's rules (no context), and
    /// replace its words. One retry per entry at a time; asking again while one runs does nothing.
    RunLogRetry(LogEntryId),
    /// Transcribe a Run Log entry's recording again, with the dictionary as it is now and no app; the text arrives as
    /// an event.
    Transcribe {
        /// The entry.
        id: LogEntryId,
        /// Its recording.
        audio: Audio,
    },
    /// Replace an entry's words with what its retry heard, composed with the text rules as they are now, in plain style
    /// with no cursor context (ruling A39).
    ApplyRetry {
        /// The entry.
        id: LogEntryId,
        /// What the retry heard.
        heard: String,
    },
    /// A retry is over (answered, or its recording gone): its stream is dropped, and its row no longer says so.
    EndRetry(LogEntryId),
    /// Ask for an entry's recording, to play it, stopping any other.
    Play(LogEntryId),
    /// Play the recording read for this playback.
    PlayRecording {
        /// The playback it was read for.
        playback: Playback,
        /// The recording.
        audio: Audio,
    },
    /// The playback in progress ended by itself (or its recording was gone): nothing is playing.
    PlaybackEnded,
    /// Stop the recording playing.
    StopPlaying,
    /// Load the model again.
    PrepareEngine,
    /// Start (or resume) the model's download.
    DownloadStart,
    /// Have the download look again at whether the model is installed: the engine found it missing or damaged.
    DownloadRefresh,
    /// Stop the download; what arrived is kept.
    DownloadCancel,
    /// Tell the keyboard hook something.
    Keyboard(KeyboardOp),
    /// Turn launch at login on or off; what Windows reports back is what is shown.
    Login(bool),
    /// Read launch at login again: the user may have changed it in Windows' Settings.
    ReadLoginItem,
    /// Open one of Windows' Settings pages.
    OpenPage(Page),
    /// Open a window of the app, or bring it forward.
    OpenWindow(Window),
    /// Close setup.
    CloseSetup,
    /// Replace something a window holds in progress.
    Draft(DraftChange),
    /// Tell the session something.
    Session(SessionOp),
    /// Copy the text the session remembers for Paste Again (ruling A6), asked of the session now; nothing when it
    /// remembers none or does not answer in time.
    CopyLastDictation,
    /// Copy a Run Log entry's words (ruling A6), as its screen shows them (`screens::words`); nothing when the log no
    /// longer lists it or it has none. Named by id, so the text never travels in an effect.
    CopyEntry(LogEntryId),
    /// Stop the keyboard hook, then end the UI's loop; the shell then quits the app (`Sorello::quit`).
    Quit,
}

/// A change to one setting. The bindings are not here: they change through [`KeyboardOp::SetBinding`], which
/// checks them and tells the hook. The prompt tag is not here: nothing in v0 edits it.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) enum SettingsChange {
    /// What a double tap of Hold to Talk starts.
    DoubleTap(DoubleTap),
    /// The microphone, or `None` for the system's default.
    Microphone(Option<MicrophoneId>),
    /// Put the clipboard back after a paste.
    RestoreClipboard(bool),
    /// Keep a Run Log.
    KeepRunLog(bool),
    /// Spoken numbers as digits.
    SpokenNumbers(bool),
    /// Spoken quotes and brackets.
    SpokenDelimiters(bool),
    /// A trailing "press enter" presses Enter.
    PressEnterCommand(bool),
    /// Setup has been finished.
    SetupCompleted(bool),
}

/// A change to the voice macros.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) enum MacroOp {
    /// A new macro at the end of the list.
    Add {
        /// What is said.
        command: String,
        /// What is pasted.
        text: String,
    },
    /// A macro's command and text replaced, in place.
    Update {
        /// Which.
        id: MacroId,
        /// What is said.
        command: String,
        /// What is pasted.
        text: String,
    },
    /// A macro removed.
    Delete(MacroId),
}

/// Something for the keyboard hook.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum KeyboardOp {
    /// Start the hook with the stored bindings, checked against the layout last read (or their fallback).
    Start,
    /// Give the hook the stored bindings checked again against the layout last read (or their fallback).
    GiveBindings,
    /// Read the next keys from the hook for `action` (ruling U14). The answer arrives as an event; keys
    /// pressed are saved as by [`KeyboardOp::SetBinding`].
    Record(ShortcutAction),
    /// Stop reading keys; nothing changes.
    CancelRecording,
    /// Give `action` these keys, or none. Refused, with the reason the Shortcuts screen shows, when the keys may
    /// not be used (`binding_problem`); otherwise saved and given to the hook. Hold to Talk always has keys: `None`
    /// for it puts its default back (ruling W13).
    SetBinding(ShortcutAction, Option<ShortcutBinding>),
}

/// One of Windows' Settings pages.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) enum Page {
    /// Privacy & security → Microphone (ruling W1).
    MicrophonePrivacy,
    /// Apps → Startup (ruling U17).
    StartupApps,
}

/// Something a window holds in progress, replaced whole.
#[derive(Clone, PartialEq, Debug)]
pub(crate) enum DraftChange {
    /// The Dictionary's add card. Clears the last dictionary refusal.
    Word(WordDraft),
    /// The macro editor, or `None` to close it. Clears the last macro refusal.
    MacroEditor(Option<MacroDraft>),
    /// Setup's place, or `None` for setup not begun.
    Setup(Option<SetupDraft>),
    /// Whether the Run Log's Clear All waits to be confirmed.
    ConfirmingClear(bool),
    /// The notice About shows in full, or `None` for none.
    Notice(Option<NoticeId>),
}

/// Something for the session, which queues it and never waits (ruling S2).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum SessionOp {
    /// The pill's Stop was clicked at this time.
    PillStop(Instant),
    /// The pill's Cancel was clicked at this time.
    PillCancel(Instant),
    /// The engine's readiness.
    Engine(EngineReadiness),
}

/// A recording's samples, carried by an effect. Its `Debug` says how many there are, never what they are (ruling
/// P1).
#[derive(Clone, PartialEq)]
pub(crate) struct Audio(pub(crate) Vec<f32>);

impl fmt::Debug for Audio {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Audio({} samples)", self.0.len())
    }
}

/// A change a store would not take. What it was is recorded where its screen shows it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Refused;

impl AppState {
    /// Performs `effects` in order, stopping at the first refused, then passes the settings and macros on once
    /// if any effect changed them.
    pub(crate) fn perform_all(&mut self, effects: Vec<Effect>) {
        let mut rules_changed = false;
        for effect in effects {
            rules_changed |= matches!(effect, Effect::Settings(_) | Effect::Macro(_));
            if self.perform(effect).is_err() {
                break;
            }
        }
        if rules_changed {
            self.pass_settings_on();
        }
    }

    /// Performs one effect. Passing the settings on is the caller's (`perform_all`), so a list changes them once.
    fn perform(&mut self, effect: Effect) -> Result<(), Refused> {
        match effect {
            Effect::Settings(change) => self.change_settings(|settings| change.apply(settings)),
            Effect::Macro(op) => {
                let result = match op {
                    MacroOp::Add { command, text } => self.macros.add(&command, &text).map(|_| ()),
                    MacroOp::Update { id, command, text } => {
                        self.macros.update(id, &command, &text)
                    }
                    MacroOp::Delete(id) => self.macros.delete(id),
                };
                self.drafts.macro_refusal = result.err();
                result.map_err(|_: MacroError| Refused)
            }
            Effect::Dictionary(edit) => {
                let result = self.dictionary.apply(edit);
                self.drafts.dictionary_refusal = result.err();
                result.map(|_| ()).map_err(|_| Refused)
            }
            Effect::RunLogDelete(id) => {
                if self.drafts.playing.map(|playback| playback.entry) == Some(id) {
                    self.stop_playing();
                }
                // Dropping the stream cancels it: nothing more is recognised for an entry that is gone.
                self.retries.remove(&id);
                self.drafts.retrying.remove(&id);
                self.run_log.delete(id);
                Ok(())
            }
            Effect::RunLogClear => {
                self.stop_playing();
                self.run_log.clear(|_| {});
                self.session.forget_last();
                self.drafts.confirming_clear = false;
                self.drafts.retrying.clear();
                self.retries.clear();
                Ok(())
            }
            Effect::RunLogRetry(id) => {
                if self.drafts.retrying.insert(id) {
                    let app = self.app.clone();
                    self.run_log.samples(id, move |samples| {
                        let _ = app.send(AppEvent::Samples {
                            purpose: SamplesFor::Retry(id),
                            samples,
                        });
                    });
                }
                Ok(())
            }
            Effect::Play(id) => {
                self.stop_playing();
                let playback = Playback {
                    entry: id,
                    number: self.playbacks,
                };
                self.playbacks = self.playbacks.wrapping_add(1);
                self.drafts.playing = Some(playback);
                let app = self.app.clone();
                self.run_log.samples(id, move |samples| {
                    let _ = app.send(AppEvent::Samples {
                        purpose: SamplesFor::Play(playback),
                        samples,
                    });
                });
                Ok(())
            }
            Effect::Transcribe { id, audio } => {
                let app = self.app.clone();
                let mut stream = self
                    .engine
                    .open(self.dictionary.snapshot(None), move |result| {
                        let _ = app.send(AppEvent::Retried { id, result });
                    });
                stream.append(&audio.0);
                stream.finish();
                self.retries.insert(id, stream);
                Ok(())
            }
            Effect::ApplyRetry { id, heard } => {
                let text = self.retried_text(&heard);
                self.run_log.apply_retry(id, heard, text);
                Ok(())
            }
            Effect::EndRetry(id) => {
                self.retries.remove(&id);
                self.drafts.retrying.remove(&id);
                Ok(())
            }
            Effect::PlayRecording { playback, audio } => {
                let app = self.app.clone();
                self.player.play(
                    audio.0,
                    Box::new(move |report| {
                        let _ = app.send(AppEvent::Playback(playback, report));
                    }),
                );
                Ok(())
            }
            Effect::PlaybackEnded => {
                self.drafts.playing = None;
                Ok(())
            }
            Effect::StopPlaying => {
                self.stop_playing();
                Ok(())
            }
            Effect::PrepareEngine => {
                self.engine.prepare();
                Ok(())
            }
            Effect::DownloadStart => {
                self.download.start();
                Ok(())
            }
            Effect::DownloadCancel => {
                self.download.cancel();
                Ok(())
            }
            Effect::DownloadRefresh => {
                self.download.refresh();
                Ok(())
            }
            Effect::Keyboard(op) => self.keyboard_op(op),
            Effect::Login(on) => {
                self.login_state = self.login.set(on).state;
                Ok(())
            }
            Effect::ReadLoginItem => {
                self.login_state = self.login.state();
                Ok(())
            }
            Effect::OpenPage(page) => {
                // A page that will not open leaves nothing to show: Windows has said nothing the user can act on.
                let _ = match page {
                    Page::MicrophonePrivacy => self.pages.open_microphone_privacy(),
                    Page::StartupApps => self.pages.open_startup_apps(),
                };
                Ok(())
            }
            Effect::OpenWindow(window) => {
                self.surface.open(window);
                Ok(())
            }
            Effect::CloseSetup => {
                self.surface.close_setup();
                Ok(())
            }
            Effect::Draft(change) => {
                match change {
                    DraftChange::Word(word) => {
                        self.drafts.word = word;
                        self.drafts.dictionary_refusal = None;
                    }
                    DraftChange::MacroEditor(editor) => {
                        self.drafts.macro_editor = editor;
                        self.drafts.macro_refusal = None;
                    }
                    DraftChange::Setup(setup) => self.drafts.setup = setup,
                    DraftChange::ConfirmingClear(confirming) => {
                        self.drafts.confirming_clear = confirming;
                    }
                    DraftChange::Notice(notice) => self.drafts.notice = notice,
                }
                Ok(())
            }
            Effect::Session(op) => {
                match op {
                    SessionOp::PillStop(at) => self.session.trigger(Trigger::PillStopClicked, at),
                    SessionOp::PillCancel(at) => {
                        self.session.trigger(Trigger::PillCancelClicked, at);
                    }
                    SessionOp::Engine(readiness) => self.session.engine(readiness),
                }
                Ok(())
            }
            Effect::CopyLastDictation => {
                if let Some(text) = self.session.remembered_text() {
                    self.copy(text);
                }
                Ok(())
            }
            Effect::CopyEntry(id) => {
                let words = self
                    .run_log_entries
                    .iter()
                    .find(|entry| entry.id == id)
                    .map(screens::words);
                if let Some(Words::Text(words) | Words::CommandOnly { heard: words }) = words {
                    self.copy(words);
                }
                Ok(())
            }
            Effect::Quit => {
                // The hook first (ruling A32): the UI can take seconds to take its windows down before
                // `Sorello::quit` runs, and meanwhile a shortcut must not reach a session with no pill on screen.
                // `Sorello::quit` stops it again, which does nothing.
                self.keyboard.stop();
                self.surface.quit();
                Ok(())
            }
        }
    }

    /// Puts `text` on the clipboard for the user. A refusal is recorded and shown nowhere: the windows have nothing
    /// to say about it.
    fn copy(&self, text: String) {
        let diagnostics = self.diagnostics.clone();
        self.clipboard.copy(
            text,
            Box::new(move |result| {
                if result.is_err() {
                    diagnostics.record(AppDiagnostic::NotCopied);
                }
            }),
        );
    }

    fn keyboard_op(&mut self, op: KeyboardOp) -> Result<(), Refused> {
        match op {
            KeyboardOp::Start => {
                self.start_keyboard();
                Ok(())
            }
            KeyboardOp::GiveBindings => {
                self.give_bindings();
                Ok(())
            }
            KeyboardOp::Record(action) => {
                let arming = Arming {
                    action,
                    number: self.armings,
                };
                self.armings = self.armings.wrapping_add(1);
                self.recording = Some(arming);
                self.drafts.shortcut_refusal = None;
                let app = self.app.clone();
                // Answered once, on the hook's thread or this one; it only queues.
                self.keyboard.record_binding(Box::new(move |result| {
                    let _ = app.send(AppEvent::Recorded(arming, result));
                }));
                Ok(())
            }
            KeyboardOp::CancelRecording => {
                self.recording = None;
                self.keyboard.cancel_recording();
                Ok(())
            }
            KeyboardOp::SetBinding(action, binding) => {
                let current = self.settings.settings().shortcuts;
                let binding = match (action, binding) {
                    (ShortcutAction::HoldToTalk, None) => {
                        Some(ShortcutBinding::HOLD_TO_TALK_DEFAULT)
                    }
                    (_, binding) => binding,
                };
                if let Some(problem) =
                    binding.and_then(|b| binding_problem(b, action, &current, self.layout.lock_key))
                {
                    self.drafts.shortcut_refusal = Some((action, problem));
                    return Err(Refused);
                }
                self.drafts.shortcut_refusal = None;
                self.change_settings(|settings| {
                    let shortcuts = &mut settings.shortcuts;
                    match action {
                        ShortcutAction::HoldToTalk => shortcuts.hold_to_talk = binding,
                        ShortcutAction::TapToToggle => shortcuts.tap_to_toggle = binding,
                        ShortcutAction::PasteAgain => shortcuts.paste_again = binding,
                    }
                })?;
                self.give_bindings();
                Ok(())
            }
        }
    }

    /// Changes the settings through their store. Passing them on is `pass_settings_on`'s, once per list.
    pub(crate) fn change_settings(
        &mut self,
        change: impl FnOnce(&mut Settings),
    ) -> Result<(), Refused> {
        self.settings
            .update(change)
            .map(|_| ())
            .map_err(|_| Refused)
    }

    /// Gives everything that reads the settings and macros what they say now: the session's settings and text
    /// rules, and whether the Run Log keeps entries.
    pub(crate) fn pass_settings_on(&mut self) {
        let settings = self.settings.settings();
        self.session.settings(settings.session_settings());
        self.session
            .text_rules(session_rules(settings, &self.macros));
        self.run_log.set_keeping(settings.keep_run_log);
    }

    /// The words of a Run Log retry: today's rules on what was heard, plain style, no cursor context.
    pub(crate) fn retried_text(&self, heard: &str) -> String {
        session_rules(self.settings.settings(), &self.macros)
            .process(heard, DictationStyle::Plain, &InsertionContext::default())
            .text
    }

    fn stop_playing(&mut self) {
        if self.drafts.playing.take().is_some() {
            self.player.stop();
        }
    }
}

impl SettingsChange {
    fn apply(self, settings: &mut Settings) {
        match self {
            SettingsChange::DoubleTap(double_tap) => settings.double_tap = double_tap,
            SettingsChange::Microphone(microphone) => settings.microphone = microphone,
            SettingsChange::RestoreClipboard(on) => settings.restore_clipboard = on,
            SettingsChange::KeepRunLog(on) => settings.keep_run_log = on,
            SettingsChange::SpokenNumbers(on) => settings.spoken_numbers = on,
            SettingsChange::SpokenDelimiters(on) => settings.spoken_delimiters = on,
            SettingsChange::PressEnterCommand(on) => settings.press_enter_command = on,
            SettingsChange::SetupCompleted(done) => settings.setup_completed = done,
        }
    }
}
