//! The control window: the simulator's stand-in for the rest of a Windows desktop. Its keys are what the keyboard
//! hook would see, its clip picker is what the microphone hears, its text box is the window in front that the
//! inserter pastes into, and its switches are the system's settings. It drives only the `Simulation`; the app's own
//! windows are the shell's.

use std::sync::{Arc, Mutex, PoisonError};
use std::time::Instant;

use rune::{Cx, El, PhysicalInput, TextEdit, Tx, col, el, row, text};
use sorello_app::simulated::{MicrophoneAccess, Pasted, Simulation, Target};
use sorello_core::bindings::{ModifierChord, ModifierKey, ModifierKeys, ShortcutBinding};
use sorello_core::{InsertionContext, InsertionOutcome, ReleaseOrigin, Trigger};
use sorello_ui::components::{Button, TextField, switch};
use sorello_ui::pill::{Appearance, PillValue};
use sorello_ui::theme::{self, text as style};
use sorello_win_insertion::front_app::FrontApp;
use sorello_win_shortcuts::RecordingResult;

use crate::clips::Clips;
use crate::keys::{self, Role};

/// The control window's title.
pub const TITLE: &str = "Sorello Simulator";
/// Its size, in points.
pub const SIZE: (f32, f32) = (520.0, 860.0);

/// What the simulator does not show, in its footer as in its documentation.
const NOT_SHOWN: &str = "Not shown here: Windows itself, the global keyboard hook (keys reach the app only from \
this window), WASAPI capture, the real clipboard and paste, Windows' fonts and DPI behaviour, and anything about \
Windows' speed.";

/// The app the text box stands for, as the app in front (an invented name; ruling W7 names apps by executable).
pub fn text_box_app() -> FrontApp {
    FrontApp {
        executable: "textbox.exe".to_owned(),
        name: "Text Box".to_owned(),
    }
}

/// The system's settings the simulator can change.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
struct Switches {
    microphone_blocked: bool,
    elevated: bool,
    reduce_motion: bool,
    high_contrast: bool,
    light_taskbar: bool,
}

/// The control window's state.
pub struct Panel {
    simulation: Simulation,
    clips: Clips,
    chosen: Option<String>,
    /// The text box: the window in front.
    text: TextEdit,
    /// Hold to Talk is down, since then.
    holding: Option<Instant>,
    /// Modifier keys held in this window, for recording a binding of modifiers alone.
    modifiers: ModifierKeys,
    /// A key other than a modifier went down since the last modifier did, during a recording.
    keyed: bool,
    switches: Switches,
    /// What the pill shows, as the app thread last gave it.
    pill: Arc<Mutex<PillValue>>,
    /// Facts reported back to this window (`Panel::report`).
    seen: Seen,
}

/// What the window shows of what happened elsewhere, replaced by the watcher.
#[derive(Clone, Default, PartialEq, Debug)]
pub struct Seen {
    /// The pill's state, by kind.
    pub pill: &'static str,
    /// The shortcut recorder is armed and waiting for a key from this window.
    pub recording: bool,
    /// Every text copied for the user, newest last.
    pub copied: Vec<String>,
    /// How the last transaction ended, in words.
    pub last_paste: String,
    /// The microphone has played everything it was given.
    pub played: bool,
}

impl Panel {
    /// The window, driving `simulation`, offering `clips`, reading the pill from `pill`.
    pub fn new(simulation: Simulation, clips: Clips, pill: Arc<Mutex<PillValue>>) -> Panel {
        let chosen = clips
            .names()
            .iter()
            .find(|name| *name == "short")
            .or(clips.names().first())
            .cloned();
        let panel = Panel {
            simulation,
            clips,
            chosen,
            text: TextEdit::new(""),
            holding: None,
            modifiers: ModifierKeys::EMPTY,
            keyed: false,
            switches: Switches::default(),
            pill,
            seen: Seen {
                pill: "hidden",
                ..Seen::default()
            },
        };
        panel.retarget();
        panel
    }

    /// The window in front is the text box, with its text around the caret, elevated if the switch says so.
    fn retarget(&self) {
        let (start, end) = self.text.range();
        self.simulation.set_target(Target {
            app: Some(text_box_app()),
            context: InsertionContext {
                before: Some(self.text.text[..start].to_owned()),
                after: Some(self.text.text[end..].to_owned()),
            },
            elevated: self.switches.elevated,
        });
    }

    /// Queues the chosen clip for the next capture.
    fn speak(&self) {
        let Some(name) = &self.chosen else { return };
        match self.clips.samples(name) {
            Ok(samples) => self.simulation.speak(samples),
            Err(error) => eprintln!("sim: clip {name} could not be read: {error}"),
        }
    }

    fn press(&self, trigger: Trigger) {
        if !self.simulation.press(trigger, Instant::now()) {
            eprintln!("sim: {trigger:?} not delivered: the keyboard hook is not running");
        }
    }

    fn hold_down(&mut self) {
        if self.holding.is_some() {
            return;
        }
        self.holding = Some(Instant::now());
        self.retarget();
        self.speak();
        eprintln!("sim: Hold to Talk down");
        self.press(Trigger::HoldPressed);
    }

    fn hold_up(&mut self) {
        let Some(since) = self.holding.take() else {
            return;
        };
        eprintln!(
            "sim: Hold to Talk up after {:.1} s",
            since.elapsed().as_secs_f64()
        );
        self.press(Trigger::HoldReleased(ReleaseOrigin::KeyUp));
    }

    fn toggle(&mut self) {
        let at_rest =
            *self.pill.lock().unwrap_or_else(PoisonError::into_inner) == PillValue::Hidden;
        if at_rest {
            // A press that starts a dictation: the microphone will hear the clip.
            self.retarget();
            self.speak();
        }
        self.press(Trigger::TogglePressed);
    }

    /// Escape as the hook presses it: on a thread of its own, since it waits up to 50 ms for the session's answer
    /// and the UI thread must not.
    fn escape(&self) {
        let simulation = self.simulation.clone();
        let at = Instant::now();
        let spawned = std::thread::Builder::new()
            .name("sim-escape".into())
            .spawn(move || {
                let answered = simulation.escape(at);
                let waited = at.elapsed().as_millis();
                match answered {
                    Some(discarded) => eprintln!(
                        "sim: Escape answered in {waited} ms, discarded something: {discarded}"
                    ),
                    None => {
                        eprintln!("sim: Escape not delivered: the keyboard hook is not running")
                    }
                }
            });
        if spawned.is_err() {
            eprintln!("sim: Escape not delivered: no thread for it");
        }
    }

    /// A key in the keys area, as the hook would see it.
    fn key(&mut self, input: &PhysicalInput) -> bool {
        let PhysicalInput::Key {
            key,
            mods,
            pressed,
            repeat,
            ..
        } = input
        else {
            if matches!(input, PhysicalInput::FocusLost) {
                // This window no longer hears the key come up; the real hook would.
                self.hold_up();
                self.modifiers = ModifierKeys::EMPTY;
            }
            return false;
        };
        if let Some(modifier) = modifier_key(*key) {
            let before = self.modifiers;
            self.modifiers = if *pressed {
                before.with(modifier)
            } else {
                before.without(modifier)
            };
            if *pressed {
                self.keyed = false;
            } else if self.simulation.recording() && !self.keyed {
                // Modifiers alone, released without a key: a binding of modifiers alone (W13's kind).
                if let Some(chord) = ModifierChord::new(before) {
                    self.simulation.answer_recording(RecordingResult::Recorded(
                        ShortcutBinding::Modifiers(chord),
                    ));
                }
                return true;
            }
        }
        if *repeat {
            return true;
        }
        let role = keys::role(*key);
        if self.simulation.recording() {
            if *pressed {
                match role {
                    Role::Escape => {
                        self.simulation.answer_recording(RecordingResult::Cancelled);
                    }
                    Role::Key(code) => {
                        self.keyed = true;
                        self.simulation.answer_recording(RecordingResult::Recorded(
                            ShortcutBinding::Key {
                                key: code,
                                modifiers: keys::modifiers(*mods),
                            },
                        ));
                    }
                    Role::Hold | Role::Toggle | Role::Other => {}
                }
            }
            return true;
        }
        match (role, *pressed) {
            (Role::Hold, true) => self.hold_down(),
            (Role::Hold, false) => self.hold_up(),
            (Role::Toggle, true) => self.toggle(),
            (Role::Escape, true) => self.escape(),
            (Role::Toggle | Role::Escape, false) => {}
            (Role::Key(_) | Role::Other, _) => return false,
        }
        true
    }

    fn set_switches(&mut self, switches: Switches) {
        self.switches = switches;
        self.simulation
            .set_microphone(if switches.microphone_blocked {
                MicrophoneAccess::Denied
            } else {
                MicrophoneAccess::Allowed
            });
        self.simulation.set_appearance(Appearance {
            reduce_motion: switches.reduce_motion,
            high_contrast: switches.high_contrast,
        });
        self.simulation.set_light_taskbar(switches.light_taskbar);
        self.retarget();
    }

    /// What happened elsewhere: the watcher's report. How the last paste ended is this window's own, and stays.
    pub fn report(&mut self, seen: Seen) {
        let last_paste = std::mem::take(&mut self.seen.last_paste);
        self.seen = Seen { last_paste, ..seen };
    }

    /// One transaction of the inserter: what it pasted lands in the text box at the caret, as a paste would.
    pub fn receive(&mut self, pasted: &Pasted) {
        let words = match pasted.outcome {
            InsertionOutcome::Inserted => {
                self.text.insert(&pasted.composed.text);
                if pasted.composed.press_enter {
                    self.text.insert("\n");
                }
                format!(
                    "pasted {} characters{}",
                    pasted.composed.text.chars().count(),
                    if pasted.composed.press_enter {
                        ", then Enter"
                    } else {
                        ""
                    }
                )
            }
            InsertionOutcome::LeftOnClipboard(reason) => {
                format!(
                    "left on the clipboard ({reason:?}): {}",
                    pasted.composed.text
                )
            }
            other => format!("{other:?}"),
        };
        eprintln!(
            "sim: inserter: {}",
            words.split(':').next().unwrap_or_default()
        );
        self.seen.last_paste = words;
        self.retarget();
    }
}

/// The modifier key a physical key is, told left from right (Command is the Windows key).
fn modifier_key(key: rune::PhysicalKeyCode) -> Option<ModifierKey> {
    use rune::PhysicalKeyCode as K;
    Some(match key {
        K::ControlLeft => ModifierKey::LeftCtrl,
        K::ControlRight => ModifierKey::RightCtrl,
        K::ShiftLeft => ModifierKey::LeftShift,
        K::ShiftRight => ModifierKey::RightShift,
        K::AltLeft => ModifierKey::LeftAlt,
        K::AltRight => ModifierKey::RightAlt,
        K::SuperLeft => ModifierKey::LeftWindows,
        K::SuperRight => ModifierKey::RightWindows,
        _ => return None,
    })
}

/// `AppSpec::init` for the control window: never called, since `App::init` gives the state.
pub fn unreachable_init() -> Panel {
    unreachable!("App::init gives the control window its state")
}

/// The control window's view.
pub fn view(p: &Panel, _cx: &mut Cx<Panel>) -> El {
    col()
        .key("sim")
        .w_full()
        .h_full()
        .fill(theme::screen())
        .px(16.0)
        .pt(16.0)
        .pb(16.0)
        .gap(12.0)
        .child(heading("Keys: what the keyboard hook would see"))
        .child(keys_area(p))
        .child(buttons(p))
        .child(heading("The microphone plays"))
        .child(clip_picker(p))
        .child(heading("The window in front: a text box"))
        .child(
            TextField::new("sim/text", |p: &mut Panel| &mut p.text, &p.text)
                .label("The window in front")
                .lines(3, 6)
                .on_change(|p: &mut Panel, _| p.retarget())
                .build(),
        )
        .child(line(&format!(
            "Last paste: {}",
            none_or(&p.seen.last_paste)
        )))
        .child(heading("The system"))
        .child(switches(p))
        .child(heading("What the app did"))
        .child(line(&format!("Pill: {}", p.seen.pill)))
        .child(line(if p.seen.played {
            "Microphone: has played the whole clip"
        } else {
            "Microphone: still playing the clip"
        }))
        .child(line(&format!(
            "Copied for the user: {}",
            p.seen.copied.last().map_or("nothing yet", String::as_str)
        )))
        .child(el().grow(1.0))
        .child(
            text(NOT_SHOWN)
                .font(style::DETAIL)
                .color(theme::secondary())
                .wrap(),
        )
}

fn none_or(words: &str) -> &str {
    if words.is_empty() { "none yet" } else { words }
}

fn heading(words: &str) -> El {
    text(words.to_owned())
        .font(style::GROUP_TITLE)
        .color(theme::ink())
}

fn line(words: &str) -> El {
    text(words.to_owned())
        .font(style::ROW_TITLE)
        .color(theme::secondary())
        .wrap()
}

fn keys_area(p: &Panel) -> El {
    let words = if p.seen.recording {
        "Recording a shortcut: press it here (Esc cancels)".to_owned()
    } else if p.holding.is_some() {
        "Holding Hold to Talk".to_owned()
    } else {
        "Click here, then hold Control, tap Option or press Esc".to_owned()
    };
    row()
        .key("sim/keys")
        .w_full()
        .h(44.0)
        .px(12.0)
        .center_y()
        .radius(8.0)
        .fill(theme::ink_alpha(if p.seen.recording { 0.16 } else { 0.08 }))
        .focusable(true)
        .focus_ring(1.0, 0.0, theme::ink_alpha(0.6))
        .role("group")
        .label("Keys")
        .on_physical_input(|p: &mut Panel, input: &PhysicalInput, _: &mut Tx| p.key(input))
        .child(text(words).font(style::ROW_TITLE).color(theme::ink()))
}

fn buttons(p: &Panel) -> El {
    let hold = if p.holding.is_some() {
        Button::primary("sim/hold", "Release Hold to Talk")
    } else {
        Button::quiet("sim/hold", "Press Hold to Talk")
    };
    let first = row()
        .gap(8.0)
        .child(hold.build(|p: &mut Panel, _: &mut Tx| {
            if p.holding.is_some() {
                p.hold_up();
            } else {
                p.hold_down();
            }
        }))
        .child(
            Button::quiet("sim/toggle", "Tap to Toggle")
                .build(|p: &mut Panel, _: &mut Tx| p.toggle()),
        )
        .child(Button::quiet("sim/escape", "Escape").build(|p: &mut Panel, _: &mut Tx| p.escape()));
    let second = row()
        .gap(8.0)
        .child(
            Button::quiet("sim/paste-again", "Paste Again")
                .build(|p: &mut Panel, _: &mut Tx| p.press(Trigger::PasteAgainPressed)),
        )
        .child(
            Button::quiet("sim/lock", "Lock the session").build(|p: &mut Panel, _: &mut Tx| {
                if !p.simulation.interrupt() {
                    eprintln!("sim: nothing watches the system yet");
                }
            }),
        )
        .child(
            Button::destructive("sim/quit", "Quit").build(|_: &mut Panel, tx: &mut Tx| tx.quit()),
        );
    col().gap(6.0).child(first).child(second)
}

/// Clips per row of the picker: Rune's rows do not wrap.
const CLIPS_PER_ROW: usize = 4;

fn clip_picker(p: &Panel) -> El {
    if p.clips.names().is_empty() {
        return line("No clips: set SORELLO_GOLDEN_DIR (or --golden) to the golden data.");
    }
    let mut picker = col().gap(4.0);
    for names in p.clips.names().chunks(CLIPS_PER_ROW) {
        let mut line = row().gap(4.0);
        for name in names {
            let chosen = p.chosen.as_deref() == Some(name.as_str());
            let key = format!("sim/clip/{name}");
            let button = if chosen {
                Button::primary(key, name.clone())
            } else {
                Button::quiet(key, name.clone())
            };
            let name = name.clone();
            line = line.child(
                button.build(move |p: &mut Panel, _: &mut Tx| p.chosen = Some(name.clone())),
            );
        }
        picker = picker.child(line);
    }
    picker
}

/// Turns one switch over.
type Flip = fn(&mut Switches);

fn switches(p: &Panel) -> El {
    let s = p.switches;
    let rows: [(&str, &str, bool, Flip); 5] = [
        (
            "sim/microphone-blocked",
            "Microphone blocked (privacy setting)",
            s.microphone_blocked,
            |s| s.microphone_blocked = !s.microphone_blocked,
        ),
        (
            "sim/elevated",
            "The window in front runs as administrator",
            s.elevated,
            |s| s.elevated = !s.elevated,
        ),
        (
            "sim/reduce-motion",
            "Animation effects off",
            s.reduce_motion,
            |s| s.reduce_motion = !s.reduce_motion,
        ),
        (
            "sim/high-contrast",
            "A contrast theme",
            s.high_contrast,
            |s| s.high_contrast = !s.high_contrast,
        ),
        ("sim/light-taskbar", "Light taskbar", s.light_taskbar, |s| {
            s.light_taskbar = !s.light_taskbar
        }),
    ];
    let mut list = col().gap(8.0);
    for (key, label, on, flip) in rows {
        list = list.child(
            row()
                .gap(10.0)
                .center_y()
                .child(switch(
                    key,
                    label,
                    on,
                    true,
                    move |p: &mut Panel, _: &mut Tx| {
                        let mut next = p.switches;
                        flip(&mut next);
                        p.set_switches(next);
                    },
                ))
                .child(text(label).font(style::ROW_TITLE).color(theme::ink())),
        );
    }
    list
}

#[cfg(test)]
mod tests {
    use super::*;
    use sorello_app::simulated::simulated;

    fn panel() -> (Panel, Simulation) {
        let (_platform, simulation) = simulated(None);
        let pill = Arc::new(Mutex::new(PillValue::Hidden));
        (
            Panel::new(simulation.clone(), Clips::in_golden(None), pill),
            simulation,
        )
    }

    #[test]
    fn the_text_box_is_the_window_in_front_around_its_caret() {
        let (mut p, _simulation) = panel();
        p.text = TextEdit::new("Dear Sam, see you");
        p.text.set_caret(9);
        p.receive(&Pasted {
            destination: sorello_core::Destination::Cursor(InsertionContext::default()),
            composed: sorello_core::Composed {
                text: " thanks".to_owned(),
                press_enter: true,
            },
            outcome: InsertionOutcome::Inserted,
        });
        assert_eq!(p.text.text.as_str(), "Dear Sam, thanks\n see you");
        assert_eq!(p.seen.last_paste, "pasted 7 characters, then Enter");
    }

    #[test]
    fn text_left_on_the_clipboard_does_not_reach_the_box() {
        let (mut p, _simulation) = panel();
        p.receive(&Pasted {
            destination: sorello_core::Destination::Clipboard(
                sorello_core::ClipboardReason::TargetElevated,
            ),
            composed: sorello_core::Composed {
                text: "hello".to_owned(),
                press_enter: false,
            },
            outcome: InsertionOutcome::LeftOnClipboard(
                sorello_core::ClipboardReason::TargetElevated,
            ),
        });
        assert_eq!(p.text.text.as_str(), "");
        assert!(p.seen.last_paste.starts_with("left on the clipboard"));
    }
}
