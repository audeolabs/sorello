//! Shortcuts (ui.md, 4.5): a recorder for each of the three actions, what a double tap of Hold to Talk starts, and
//! the prompt tag. The recorders show what the value says: the shortcuts adapter's own recorder reads the keys from
//! its hook (ruling U14), and the app replaces the value with what it reported.

use rune::{El, PopupItem, PopupMenu, TextStyle, Tx, row, text};

use crate::components::{Group, Inset, RecorderClear, Row, card, menu_face, page, recorder_row};
use crate::glyph::Glyph;
use crate::keys::KeyCombo;
use crate::main_window::MainWindow;
use crate::strings::{main_window as titles, shortcuts as words};
use crate::theme;

/// One of the three actions a shortcut starts.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum ShortcutKind {
    /// Hold to Talk. Always has keys.
    HoldToTalk,
    /// Tap to Toggle.
    TapToToggle,
    /// Paste Again.
    PasteAgain,
}

impl ShortcutKind {
    /// Every action, in the screen's order.
    pub const ALL: [ShortcutKind; 3] = [
        ShortcutKind::HoldToTalk,
        ShortcutKind::TapToToggle,
        ShortcutKind::PasteAgain,
    ];

    /// The action's name: "Hold to Talk", "Tap to Toggle", "Paste Again".
    pub fn title(self) -> &'static str {
        match self {
            ShortcutKind::HoldToTalk => words::HOLD_TO_TALK,
            ShortcutKind::TapToToggle => words::TAP_TO_TOGGLE,
            ShortcutKind::PasteAgain => words::PASTE_AGAIN,
        }
    }

    /// The key of its recorder row and everything in it (`"shortcuts/hold"`).
    fn key(self) -> &'static str {
        match self {
            ShortcutKind::HoldToTalk => "shortcuts/hold",
            ShortcutKind::TapToToggle => "shortcuts/toggle",
            ShortcutKind::PasteAgain => "shortcuts/paste-again",
        }
    }
}

/// A shortcut's recorder.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Recorder {
    /// Showing its keys (none: not set), and why the last keys pressed were refused, if they were.
    Idle {
        /// The keys, or `None` when it is not set (never for Hold to Talk).
        keys: Option<KeyCombo>,
        /// Why the keys just pressed were not taken.
        refusal: Option<Refusal>,
    },
    /// Waiting for keys (ruling U14: the shortcuts adapter reads them from its hook).
    Listening,
}

/// Why pressed keys cannot be a shortcut (the shortcuts adapter's `BindingProblem`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Refusal {
    /// Not a key with modifiers nor modifiers alone (an unknown key, a modifier pressed as the key).
    Unusable,
    /// Escape cancels a dictation.
    Escape,
    /// A key that types, without a modifier or with Shift alone.
    TypingKey,
    /// Windows keeps it for itself (Win+L, Ctrl+Alt+Del).
    Reserved,
    /// Another action has exactly these keys.
    UsedBy(ShortcutKind),
}

impl Refusal {
    /// The inline message under the refused recorder, as Windows words it.
    pub fn message(self) -> String {
        match self {
            Refusal::Unusable => words::REFUSAL_UNUSABLE.to_string(),
            Refusal::Escape => words::REFUSAL_ESCAPE.to_string(),
            Refusal::TypingKey => words::REFUSAL_TYPING_KEY.to_string(),
            Refusal::Reserved => words::REFUSAL_RESERVED.to_string(),
            Refusal::UsedBy(other) => words::refusal_used_by(other.title()),
        }
    }
}

/// What a double tap of Hold to Talk starts.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum DoubleTap {
    /// A hands-free dictation.
    HandsFree,
    /// A held dictation in prompt style.
    Prompt,
    /// Nothing.
    Off,
}

impl DoubleTap {
    /// Every choice, in the menu's order.
    const ALL: [DoubleTap; 3] = [DoubleTap::HandsFree, DoubleTap::Prompt, DoubleTap::Off];

    fn title(self) -> &'static str {
        match self {
            DoubleTap::HandsFree => words::HANDS_FREE,
            DoubleTap::Prompt => words::PROMPT,
            DoubleTap::Off => words::NOTHING,
        }
    }

    /// One sentence saying what the choice does: the pop-up's accessible description.
    fn explanation(self) -> &'static str {
        match self {
            DoubleTap::HandsFree => words::HANDS_FREE_EXPLANATION,
            DoubleTap::Prompt => words::PROMPT_EXPLANATION,
            DoubleTap::Off => words::NOTHING_EXPLANATION,
        }
    }

    /// Its menu item's id.
    fn id(self) -> &'static str {
        match self {
            DoubleTap::HandsFree => "hands-free",
            DoubleTap::Prompt => "prompt",
            DoubleTap::Off => "off",
        }
    }
}

/// What Shortcuts shows.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct ShortcutsValue {
    /// Hold to Talk's recorder.
    pub hold: Recorder,
    /// Tap to Toggle's recorder.
    pub toggle: Recorder,
    /// Paste Again's recorder.
    pub paste_again: Recorder,
    /// Hold to Talk's default keys, for its Undo button.
    pub default_hold: KeyCombo,
    /// What a double tap starts.
    pub double_tap: DoubleTap,
    /// The prompt tag, shown verbatim.
    pub prompt_tag: String,
}

impl ShortcutsValue {
    /// The recorder of `kind`.
    pub fn recorder(&self, kind: ShortcutKind) -> &Recorder {
        match kind {
            ShortcutKind::HoldToTalk => &self.hold,
            ShortcutKind::TapToToggle => &self.toggle,
            ShortcutKind::PasteAgain => &self.paste_again,
        }
    }

    /// The actions whose recorders are listening, in the screen's order. A recorder that leaves the screen while it
    /// listens is cancelled (ui.md, 1.4), or every shortcut would stay silent after it had gone: the main window
    /// reports `CancelRecording` for each of these when Shortcuts stops being shown, and `sorello-app` when the
    /// window closes.
    pub fn listening(&self) -> Vec<ShortcutKind> {
        ShortcutKind::ALL
            .into_iter()
            .filter(|kind| *self.recorder(*kind) == Recorder::Listening)
            .collect()
    }
}

/// What the user did on Shortcuts.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum ShortcutsAction {
    /// Start listening for `kind`'s new keys.
    Record(ShortcutKind),
    /// Stop listening without changing anything (clicked again, Escape, or the recorder left the screen).
    CancelRecording(ShortcutKind),
    /// Unset Tap to Toggle or Paste Again; put Hold to Talk back to its default.
    Clear(ShortcutKind),
    /// Choose what a double tap starts.
    SetDoubleTap(DoubleTap),
}

/// The prompt tag's face: the system's monospace at 12, which is Cascadia Mono, then Consolas, on Windows
/// (ui.md, 1.2).
const TAG_STYLE: TextStyle = theme::body(12.0, 400.0).family(rune::tok::Family::SystemMono);

/// Shortcuts' page.
pub(crate) fn view(w: &MainWindow) -> El {
    let value = &w.value().shortcuts;
    page(
        "shortcuts",
        titles::SHORTCUTS,
        None,
        [
            Group::new("shortcuts/dictation-group")
                .title(words::DICTATION)
                .build(card(
                    "shortcuts/dictation-card",
                    Inset::Words,
                    ShortcutKind::ALL.map(|kind| recorder(value, kind)),
                )),
            Group::new("shortcuts/double-tap-group")
                .title(words::DOUBLE_TAP)
                .build(card(
                    "shortcuts/double-tap-card",
                    Inset::Glyphs,
                    [double_tap_row(value.double_tap), tag_row(value)],
                )),
        ],
    )
}

fn report(action: ShortcutsAction) -> impl Fn(&mut MainWindow, &mut Tx) + 'static {
    move |w: &mut MainWindow, _: &mut Tx| w.report(action.clone())
}

/// One action's recorder row, with its own refusal under it.
fn recorder(value: &ShortcutsValue, kind: ShortcutKind) -> El {
    let shown = match (kind, value.recorder(kind)) {
        // Hold to Talk always has keys. Should the app ever give it none, it shows the default, which is what the
        // shortcuts adapter falls back to, rather than "Not set".
        (
            ShortcutKind::HoldToTalk,
            Recorder::Idle {
                keys: None,
                refusal,
            },
        ) => Recorder::Idle {
            keys: Some(value.default_hold.clone()),
            refusal: *refusal,
        },
        (_, recorder) => recorder.clone(),
    };
    let clear = match kind {
        ShortcutKind::HoldToTalk => RecorderClear::Undo {
            name: words::use_default(&value.default_hold.inline_label(), kind.title()),
            visible: matches!(&shown, Recorder::Idle { keys: Some(keys), .. } if *keys != value.default_hold),
        },
        _ => RecorderClear::Clear {
            name: words::clear_shortcut(kind.title()),
        },
    };
    let on_well = match shown {
        Recorder::Listening => ShortcutsAction::CancelRecording(kind),
        Recorder::Idle { .. } => ShortcutsAction::Record(kind),
    };
    let refusal = match &shown {
        Recorder::Idle {
            refusal: Some(refusal),
            ..
        } => Some(refusal.message()),
        _ => None,
    };
    recorder_row(
        kind.key(),
        kind.title(),
        &shown,
        refusal.as_deref(),
        clear,
        report(on_well),
        report(ShortcutsAction::Clear(kind)),
    )
}

fn double_tap_row(choice: DoubleTap) -> El {
    let face = menu_face(
        "shortcuts/double-tap/menu",
        words::DOUBLE_TAP_HOLD_TO_TALK,
        None,
        choice.title(),
        true,
        move |_: &mut MainWindow, tx: &mut Tx| {
            tx.popup_menu(
                double_tap_menu(choice),
                "shortcuts/double-tap/menu",
                |w: &mut MainWindow, picked: Option<&str>, _: &mut Tx| {
                    if let Some(picked) =
                        DoubleTap::ALL.into_iter().find(|c| Some(c.id()) == picked)
                    {
                        w.report(ShortcutsAction::SetDoubleTap(picked));
                    }
                },
            );
        },
    )
    .description(choice.explanation());
    Row::new("shortcuts/double-tap", words::DOUBLE_TAP_HOLD_TO_TALK)
        .glyph(Glyph::Tap)
        .accessory(face)
        .build()
}

/// The three choices, the current one checked.
fn double_tap_menu(current: DoubleTap) -> PopupMenu {
    PopupMenu::new().items(
        DoubleTap::ALL
            .map(|choice| PopupItem::new(choice.id(), choice.title()).checked(choice == current)),
    )
}

/// The prompt tag, verbatim, on a faint rounded face. The row is at half opacity unless a double tap starts a
/// prompt, the only time the tag is used.
fn tag_row(value: &ShortcutsValue) -> El {
    let tag = row()
        .key("shortcuts/tag/value")
        .h(22.0)
        .px(8.0)
        .radius(5.0)
        .center_y()
        .fill(theme::ink_alpha(0.08))
        .label(words::tag_label(&value.prompt_tag))
        .child(
            text(value.prompt_tag.clone())
                .font(TAG_STYLE)
                .color(theme::ink())
                .a11y_hidden(),
        );
    let opacity = if value.double_tap == DoubleTap::Prompt {
        1.0
    } else {
        0.5
    };
    Row::new("shortcuts/tag", words::TAG)
        .glyph(Glyph::Tag)
        .accessory(tag)
        .build()
        .opacity(opacity)
}
