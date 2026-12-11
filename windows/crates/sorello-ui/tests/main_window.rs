//! The main window's frame: sections, the keys that choose them, the state line, and whole-value replacement.

mod support;

use rune::{Key, KeyEvent, Mods};
use sorello_ui::main_window::{self, Section};
use sorello_ui::status::{MicrophoneAccess, ModelProblem, ModelStatus};
use support::{click, sample, settle, spoken, window};

#[test]
fn the_sidebar_chooses_the_section() {
    let (mut rt, _) = window(sample(), Section::General);
    for section in Section::ALL {
        click(&mut rt, &format!("sidebar/{}", section.key()));
        assert_eq!(rt.state.section(), section);
        assert!(
            rt.find(&format!("{}/title", section.key())).is_some(),
            "{section:?} drew its page"
        );
    }
}

#[test]
fn ctrl_and_a_digit_choose_the_section() {
    let (mut rt, _) = window(sample(), Section::General);
    for (digit, section) in ('1'..='6').zip(Section::ALL) {
        let event = KeyEvent {
            key: Key::Command(digit),
            mods: Mods {
                cmd: true,
                ctrl: true,
                ..Mods::default()
            },
        };
        rt.update(|w, tx| {
            assert!(main_window::on_key(w, &event, tx), "{digit} taken");
        });
        settle(&mut rt);
        assert_eq!(rt.state.section(), section);
    }
}

#[test]
fn up_and_down_move_through_the_sections_while_the_sidebar_has_focus() {
    let (mut rt, _) = window(sample(), Section::General);
    click(&mut rt, "sidebar/shortcuts");
    let key = |key| KeyEvent {
        key,
        mods: Mods::default(),
    };
    rt.key(key(Key::Down));
    settle(&mut rt);
    assert_eq!(rt.state.section(), Section::Dictionary);
    rt.key(key(Key::Up));
    rt.key(key(Key::Up));
    rt.key(key(Key::Up));
    settle(&mut rt);
    assert_eq!(
        rt.state.section(),
        Section::General,
        "it stops at the first"
    );
}

#[test]
fn the_state_line_follows_the_value() {
    let (mut rt, _) = window(sample(), Section::General);
    assert!(spoken(&rt).contains("Ready"));
    let mut value = sample();
    value.status.microphone = MicrophoneAccess::Blocked;
    value.status.model = ModelStatus::Failed(ModelProblem::CouldNotLoad);
    rt.update(|w, _| assert!(w.set(value.clone())));
    settle(&mut rt);
    assert!(
        spoken(&rt).contains("Speech model unavailable"),
        "the model's problem comes first"
    );
    rt.update(|w, _| assert!(!w.set(value), "the same value is no change"));
}

/// Types `text` into the focused field.
fn type_text(rt: &mut rune::Runtime<sorello_ui::main_window::MainWindow>, text: &str) {
    rt.key(KeyEvent {
        key: Key::Text(text.into()),
        mods: Mods::default(),
    });
    settle(rt);
}

#[test]
fn an_echo_and_a_reset_given_in_one_frame_reset_the_dictionary_field() {
    // The app echoes the typing, then clears the draft (an add), and both values arrive before a frame is drawn: the
    // view sees only the cleared draft, equal to the one it saw before the typing, so only `set` can tell.
    let (mut rt, _) = window(sample(), Section::Dictionary);
    click(&mut rt, "dictionary/word-field");
    type_text(&mut rt, "Kes");
    assert!(spoken(&rt).contains("Kes"));
    let (mut echo, cleared) = (sample(), sample());
    echo.dictionary.draft.text = "Kes".into();
    rt.update(|w, _| {
        w.set(echo);
        w.set(cleared);
    });
    settle(&mut rt);
    assert!(
        !spoken(&rt).contains("Kes"),
        "the field still shows the typing the app cleared"
    );
}

#[test]
fn an_echo_and_a_reset_given_in_one_frame_reset_the_macro_editor() {
    use sorello_ui::screens::rules::MacroEditor;
    let editor = |phrase: &str| MacroEditor {
        editing: None,
        phrase: phrase.into(),
        text: String::new(),
        problem: None,
    };
    let mut value = sample();
    value.rules.editor = Some(editor(""));
    let (mut rt, _) = window(value.clone(), Section::Rules);
    click(&mut rt, "rules/editor/phrase");
    type_text(&mut rt, "pangram");
    assert!(spoken(&rt).contains("pangram"));
    let mut echo = value.clone();
    echo.rules.editor = Some(editor("pangram"));
    rt.update(|w, _| {
        w.set(echo);
        w.set(value);
    });
    settle(&mut rt);
    assert!(
        !spoken(&rt).contains("pangram"),
        "the editor still shows the typing the app put back"
    );
}
