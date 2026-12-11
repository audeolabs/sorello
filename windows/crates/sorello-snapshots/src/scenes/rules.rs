//! Rules' scenes (ui.md, 4.6 and 8.3).

use sorello_ui::main_window::{self, MainValue, Section};
use sorello_ui::screens::rules::{MacroEditor, MacroId, MacroProblem, MacroRow, RulesValue};
use sorello_ui::status::{AppStatus, MicrophoneAccess, ModelProblem, ModelStatus};
use sorello_ui::theme::metrics;

use super::{main_window as window_with, sample as main_sample};
use crate::scene::{Scene, window};

fn macro_row(id: u64, phrase: &str, text: &str) -> MacroRow {
    MacroRow {
        id: MacroId(id),
        phrase: phrase.into(),
        text: text.into(),
    }
}

/// Rules' part of the sample: every switch on, three invented macros.
pub fn sample() -> RulesValue {
    RulesValue {
        numbers: true,
        delimiters: true,
        press_enter: true,
        macros: vec![
            macro_row(1, "sample sign-off", "Thanks,\nSam"),
            macro_row(2, "pangram please", "Sphinx of black quartz, judge my vow."),
            macro_row(3, "home address", "1 Example Street, Sampletown"),
        ],
        editor: None,
    }
}

/// The window's height: the default, which shows the list's last card and more than 28 DIP under it.
const HEIGHT: f32 = 640.0;
/// With a new macro's editor above the three rows, the last card ends lower: the height the Mac's editing image has.
const EDITING_HEIGHT: f32 = 700.0;

fn rules(name: &str, size: (f32, f32), change: impl Fn(&mut MainValue) + 'static) -> Scene {
    window(
        name,
        size,
        2.0,
        move || {
            let mut value = main_sample();
            change(&mut value);
            window_with(value, Section::Rules)
        },
        main_window::view,
        |_| {},
    )
}

fn editor(
    editing: Option<u64>,
    phrase: &str,
    text: &str,
    problem: Option<MacroProblem>,
) -> MacroEditor {
    MacroEditor {
        editing: editing.map(MacroId),
        phrase: phrase.into(),
        text: text.into(),
        problem,
    }
}

/// The list, each editor and problem the specification lists, the empty list, a full list, and the least size.
pub fn scenes() -> Vec<Scene> {
    let at =
        |name: &str, change: fn(&mut MainValue)| rules(name, (metrics::WINDOW.0, HEIGHT), change);
    vec![
        at("main-rules", |_| {}),
        at("main-rules-editing", |v| {
            v.rules.editor = Some(editor(Some(2), "pangram please", "", None));
        }),
        rules("main-rules-new", (metrics::WINDOW.0, EDITING_HEIGHT), |v| {
            v.rules.editor = Some(editor(None, "", "", Some(MacroProblem::EmptyPhrase)));
        }),
        rules(
            "main-rules-duplicate",
            (metrics::WINDOW.0, EDITING_HEIGHT),
            |v| {
                v.rules.editor = Some(editor(
                    None,
                    "pangram please",
                    "The quick brown fox jumps over the lazy dog.",
                    Some(MacroProblem::DuplicatePhrase),
                ));
            },
        ),
        at("main-rules-empty", |v| v.rules.macros.clear()),
        at("main-rules-switches-off", |v| {
            v.rules.numbers = false;
            v.rules.delimiters = false;
            v.rules.press_enter = false;
        }),
        at("main-rules-full", |v| {
            v.rules.macros = (1..=500)
                .map(|n| {
                    macro_row(
                        n,
                        &format!("sample phrase {n}"),
                        &format!("Sample text number {n}."),
                    )
                })
                .collect();
            v.rules.editor = Some(editor(None, "", "", Some(MacroProblem::Full(500))));
        }),
        rules("main-minimum-rules", metrics::WINDOW_MIN, |v| {
            v.status = AppStatus {
                model: ModelStatus::Failed(ModelProblem::CouldNotLoad),
                microphone: MicrophoneAccess::Blocked,
                ..AppStatus::READY
            };
        }),
    ]
}
