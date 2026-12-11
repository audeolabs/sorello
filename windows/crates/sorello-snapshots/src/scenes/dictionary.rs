//! Dictionary's scenes (ui.md, 8.3): the words, a refused word, no model, no words, a full
//! dictionary, and the least size. The sample is the Mac's, made Windows' (`scenes/mod.rs`).

use sorello_ui::main_window::{self, MainValue, Section};
use sorello_ui::screens::dictionary::{
    AppId, AppLimit, DictionaryProblem, DictionaryValue, StrengthPreset, WordDraft, WordId, WordRow,
};
use sorello_ui::status::{AppStatus, Download, MicrophoneAccess, ModelProblem, ModelStatus};
use sorello_ui::theme::metrics;

use super::{main_window as window_with, model_size, sample as main_sample};
use crate::scene::{Scene, window};

/// Dictionary's part of the sample: five invented words, one limited to two apps.
pub fn sample() -> DictionaryValue {
    let app = |id: &str, name: &str| AppLimit {
        id: AppId(id.into()),
        name: name.into(),
    };
    let word = |text: &str, strength, apps: Vec<AppLimit>| WordRow {
        id: WordId(text.into()),
        text: text.into(),
        strength,
        apps,
    };
    DictionaryValue {
        words: vec![
            word("Okonkwo", StrengthPreset::X2, Vec::new()),
            word("Northwind", StrengthPreset::X1, Vec::new()),
            word(
                "kubectl",
                StrengthPreset::X2_83,
                vec![
                    app("windowsterminal.exe", "Terminal"),
                    app("code.exe", "Visual Studio Code"),
                ],
            ),
            word("Sorello", StrengthPreset::X1_41, Vec::new()),
            word("pangram", StrengthPreset::X0_5, Vec::new()),
        ],
        capacity: 1000,
        known_apps: vec![
            app("notepad.exe", "Notepad"),
            app("windowsterminal.exe", "Terminal"),
        ],
        draft: WordDraft {
            text: String::new(),
            strength: StrengthPreset::X1,
            apps: Vec::new(),
            problem: None,
        },
        editable: true,
    }
}

/// The height that shows the sample's last card and 28 DIP under it at the default width.
const HEIGHT: f32 = 553.0;
/// The same with an inline message under the add card's controls.
const HEIGHT_WITH_MESSAGE: f32 = 579.0;
/// The same with no words.
const HEIGHT_EMPTY: f32 = 486.0;

fn dictionary(name: &str, size: (f32, f32), change: impl Fn(&mut MainValue) + 'static) -> Scene {
    window(
        name,
        size,
        2.0,
        move || {
            let mut value = main_sample();
            change(&mut value);
            window_with(value, Section::Dictionary)
        },
        main_window::view,
        |_| {},
    )
}

/// Every state the specification lists, at 2x, and the sample at the least size with the problems status.
pub fn scenes() -> Vec<Scene> {
    let width = metrics::WINDOW.0;
    vec![
        dictionary("main-dictionary", (width, HEIGHT), |_| {}),
        // A word the dictionary refuses, typed with ×2 chosen: the message shows because something is typed.
        dictionary(
            "main-dictionary-refusing",
            (width, HEIGHT_WITH_MESSAGE),
            |v| {
                let draft = &mut v.dictionary.draft;
                draft.text = "1234".into();
                draft.strength = StrengthPreset::X2;
                draft.problem = Some(DictionaryProblem::NoLetter);
            },
        ),
        // No model: the words stay, nothing can be changed, and the screen says why.
        dictionary(
            "main-dictionary-needs-model",
            (width, HEIGHT_WITH_MESSAGE),
            |v| {
                v.status.model = ModelStatus::Missing {
                    size: model_size(),
                    download: Download::NotStarted,
                };
                v.dictionary.editable = false;
            },
        ),
        dictionary("main-dictionary-empty", (width, HEIGHT_EMPTY), |v| {
            v.dictionary.words.clear()
        }),
        // A thousand words: the count reads 1,000 of 1,000 and the add card says the dictionary is full.
        dictionary("main-dictionary-full", metrics::WINDOW, |v| {
            let words = &mut v.dictionary.words;
            for n in words.len()..v.dictionary.capacity {
                let text = format!("Sample term {}", n + 1);
                words.push(WordRow {
                    id: WordId(text.to_lowercase()),
                    text,
                    strength: StrengthPreset::X1,
                    apps: Vec::new(),
                });
            }
            v.dictionary.draft.text = "Kestrelline".into();
        }),
        dictionary("main-minimum-dictionary", metrics::WINDOW_MIN, |v| {
            v.status = AppStatus {
                model: ModelStatus::Failed(ModelProblem::CouldNotLoad),
                microphone: MicrophoneAccess::Blocked,
                ..AppStatus::READY
            };
        }),
    ]
}
