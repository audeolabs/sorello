//! Shortcuts' scenes (ui.md, 8.3).

use sorello_ui::keys::{KeyCombo, KeyName, Modifier, ModifierName, Side};
use sorello_ui::main_window::{self, MainValue, Section};
use sorello_ui::screens::shortcuts::{DoubleTap, Recorder, Refusal, ShortcutKind, ShortcutsValue};
use sorello_ui::status::{AppStatus, MicrophoneAccess, ModelProblem, ModelStatus};
use sorello_ui::theme::metrics;

use super::{main_window as window_with, sample as main_sample};
use crate::scene::{Scene, window};

/// Left Ctrl and Left Win, Hold to Talk's default (ruling W13).
pub fn default_hold() -> KeyCombo {
    let left = |name| Modifier {
        name,
        side: Some(Side::Left),
    };
    KeyCombo::new(
        vec![left(ModifierName::Ctrl), left(ModifierName::Win)],
        None,
    )
    .expect("not empty")
}

/// Shortcuts' part of the sample: Hold to Talk on its default, Tap to Toggle on Ctrl+Alt+Space, Paste Again unset.
pub fn sample() -> ShortcutsValue {
    let either = |name| Modifier { name, side: None };
    let space = KeyName {
        label: "Space".into(),
        spoken: "Space".into(),
    };
    ShortcutsValue {
        hold: Recorder::Idle {
            keys: Some(default_hold()),
            refusal: None,
        },
        toggle: Recorder::Idle {
            keys: KeyCombo::new(
                vec![either(ModifierName::Ctrl), either(ModifierName::Alt)],
                Some(space),
            ),
            refusal: None,
        },
        paste_again: Recorder::Idle {
            keys: None,
            refusal: None,
        },
        default_hold: default_hold(),
        double_tap: DoubleTap::HandsFree,
        prompt_tag: "[dictated]".into(),
    }
}

/// The height that shows Shortcuts' last card and 28 DIP under it at the default width (the card ends at 396.5).
const HEIGHT: f32 = 425.0;
/// The same with a refusal under one recorder, which pushes the last card down 22.4.
const HEIGHT_REFUSED: f32 = 447.0;

fn shortcuts(name: &str, size: (f32, f32), change: impl Fn(&mut MainValue) + 'static) -> Scene {
    window(
        name,
        size,
        2.0,
        move || {
            let mut value = main_sample();
            change(&mut value);
            window_with(value, Section::Shortcuts)
        },
        main_window::view,
        |_| {},
    )
}

/// Left Ctrl, Right Ctrl, Left Alt, Right Alt and Left Shift held together: five sided caps, the most that stay on
/// the row (ui.md, 1.4).
fn five_sided() -> KeyCombo {
    let sided = |name, side| Modifier {
        name,
        side: Some(side),
    };
    KeyCombo::new(
        vec![
            sided(ModifierName::Ctrl, Side::Left),
            sided(ModifierName::Ctrl, Side::Right),
            sided(ModifierName::Alt, Side::Left),
            sided(ModifierName::Alt, Side::Right),
            sided(ModifierName::Shift, Side::Left),
        ],
        None,
    )
    .expect("not empty")
}

/// The specification's list: the sample, a recorder listening beside a refused one, the prompt, nothing on a
/// double tap, a reserved combination; then the sample at the least size with the problems status.
pub fn scenes() -> Vec<Scene> {
    let at = |name: &str, change: fn(&mut MainValue)| {
        shortcuts(name, (metrics::WINDOW.0, HEIGHT), change)
    };
    let refused = |name: &str, change: fn(&mut MainValue)| {
        shortcuts(name, (metrics::WINDOW.0, HEIGHT_REFUSED), change)
    };
    vec![
        at("main-shortcuts", |_| {}),
        refused("main-shortcuts-recording", |v| {
            v.shortcuts.toggle = Recorder::Listening;
            v.shortcuts.paste_again = Recorder::Idle {
                keys: Some(five_sided()),
                refusal: Some(Refusal::UsedBy(ShortcutKind::HoldToTalk)),
            };
        }),
        at("main-shortcuts-prompt", |v| {
            v.shortcuts.double_tap = DoubleTap::Prompt
        }),
        at("main-shortcuts-off", |v| {
            v.shortcuts.double_tap = DoubleTap::Off
        }),
        // Win+L pressed for Tap to Toggle: refused, so it keeps Ctrl+Alt+Space.
        refused("main-shortcuts-reserved", |v| {
            if let Recorder::Idle { refusal, .. } = &mut v.shortcuts.toggle {
                *refusal = Some(Refusal::Reserved);
            }
        }),
        shortcuts("main-minimum-shortcuts", metrics::WINDOW_MIN, |v| {
            v.status = AppStatus {
                model: ModelStatus::Failed(ModelProblem::CouldNotLoad),
                microphone: MicrophoneAccess::Blocked,
                ..AppStatus::READY
            };
        }),
    ]
}
