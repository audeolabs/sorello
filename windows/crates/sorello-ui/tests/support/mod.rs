//! What every screen's tests share: a sample value, a window in a headless Rune runtime, and its actions.
#![allow(dead_code, reason = "each test file uses its own part")]

use std::sync::mpsc::{Receiver, channel};

use rune::{Env, Runtime};
use sorello_ui::keys::{KeyCombo, Modifier, ModifierName, Side};
use sorello_ui::main_window::{self, MainAction, MainValue, MainWindow, Section};
use sorello_ui::screens::about::{AboutValue, NoticeId, NoticeRow};
use sorello_ui::screens::dictionary::{DictionaryValue, StrengthPreset, WordDraft};
use sorello_ui::screens::general::{GeneralValue, Microphone, MicrophoneId, SignIn};
use sorello_ui::screens::rules::RulesValue;
use sorello_ui::screens::run_log::RunLogValue;
use sorello_ui::screens::shortcuts::{DoubleTap, Recorder, ShortcutsValue};
use sorello_ui::status::AppStatus;
use sorello_ui::theme::metrics;

/// The pinned download's size in the samples (`Models/model.lock.json`'s files, summed).
pub const MODEL_SIZE: u64 = 105_693_539;

/// A ready app with two microphones, the default chosen, every switch on, nothing else.
pub fn sample() -> MainValue {
    let hold = KeyCombo::new(
        vec![
            Modifier {
                name: ModifierName::Ctrl,
                side: Some(Side::Left),
            },
            Modifier {
                name: ModifierName::Win,
                side: Some(Side::Left),
            },
        ],
        None,
    )
    .expect("not empty");
    MainValue {
        status: AppStatus::READY,
        general: GeneralValue {
            model_name: "kea-b-0.1".into(),
            microphones: vec![
                Microphone {
                    id: MicrophoneId("array".into()),
                    name: "Microphone Array".into(),
                    is_default: true,
                },
                Microphone {
                    id: MicrophoneId("headset".into()),
                    name: "Sample Headset".into(),
                    is_default: false,
                },
            ],
            selected_microphone: None,
            open_at_sign_in: SignIn::On,
            restore_clipboard: true,
            keep_run_log: true,
        },
        shortcuts: ShortcutsValue {
            hold: Recorder::Idle {
                keys: Some(hold.clone()),
                refusal: None,
            },
            toggle: Recorder::Idle {
                keys: None,
                refusal: None,
            },
            paste_again: Recorder::Idle {
                keys: None,
                refusal: None,
            },
            default_hold: hold,
            double_tap: DoubleTap::HandsFree,
            prompt_tag: "[dictated]".into(),
        },
        dictionary: DictionaryValue {
            words: Vec::new(),
            capacity: 1000,
            known_apps: Vec::new(),
            draft: WordDraft {
                text: String::new(),
                strength: StrengthPreset::X1,
                apps: Vec::new(),
                problem: None,
            },
            editable: true,
        },
        rules: RulesValue {
            numbers: true,
            delimiters: true,
            press_enter: true,
            macros: Vec::new(),
            editor: None,
        },
        run_log: RunLogValue::Off,
        about: AboutValue {
            app_name: "Sorello".into(),
            version: "0.0.1".into(),
            build: None,
            copyright: None,
            model_notice: NoticeRow {
                id: NoticeId("model".into()),
                title: "kea-b-0.1".into(),
                detail: "Notice.".into(),
            },
            notices: Vec::new(),
            shown: None,
        },
    }
}

/// The main window showing `section` of `value`, laid out at its default size, and the actions it reports.
pub fn window(value: MainValue, section: Section) -> (Runtime<MainWindow>, Receiver<MainAction>) {
    let (sender, actions) = channel();
    let mut window = MainWindow::new(value, sender);
    window.show_section(section);
    let mut rt = Runtime::new(
        window,
        main_window::view,
        metrics::WINDOW,
        Env::new(true, 2.0),
    );
    rt.frame(0.0);
    (rt, actions)
}

/// Steps `rt` through a few frames, so handlers run and the view commits.
pub fn settle<S: 'static>(rt: &mut Runtime<S>) {
    for _ in 0..4 {
        rt.frame(1.0 / 60.0);
    }
}

/// Clicks the element keyed `key` and settles.
pub fn click<S: 'static>(rt: &mut Runtime<S>, key: &str) {
    assert!(rt.find(key).is_some(), "{key} is not on the screen");
    rt.click(key);
    settle(rt);
}

/// Everything reported so far.
pub fn reported(actions: &Receiver<MainAction>) -> Vec<MainAction> {
    actions.try_iter().collect()
}

/// What a screen reader reads: the accessibility tree as text.
pub fn spoken<S: 'static>(rt: &Runtime<S>) -> String {
    rt.accessibility_json().to_string()
}
