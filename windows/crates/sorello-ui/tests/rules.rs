//! Rules' contract (ui.md, 4.6; ruling U2): the three text-rule switches, the
//! macros added, edited and deleted in place with one editor open at a time, and the words for each problem.

mod support;

use rune::{Key, KeyEvent, Runtime};
use sorello_ui::main_window::{MainAction, MainValue, MainWindow, Section};
use sorello_ui::screens::rules::{MacroEditor, MacroId, MacroProblem, MacroRow, RulesAction};
use std::sync::mpsc::Receiver;
use support::{click, reported, sample, settle, spoken, window};

fn macro_row(id: u64, phrase: &str, text: &str) -> MacroRow {
    MacroRow {
        id: MacroId(id),
        phrase: phrase.into(),
        text: text.into(),
    }
}

/// The sample with three invented macros, the second pasting nothing.
fn with_macros() -> MainValue {
    let mut value = sample();
    value.rules.macros = vec![
        macro_row(1, "sample sign-off", "Thanks,\nSam"),
        macro_row(2, "empty one", ""),
        macro_row(3, "home address", "1 Example Street, Sampletown"),
    ];
    value
}

fn editor(editing: Option<u64>, phrase: &str, text: &str) -> MacroEditor {
    MacroEditor {
        editing: editing.map(MacroId),
        phrase: phrase.into(),
        text: text.into(),
        problem: None,
    }
}

fn rules(change: impl FnOnce(&mut MainValue)) -> (Runtime<MainWindow>, Receiver<MainAction>) {
    let mut value = with_macros();
    change(&mut value);
    window(value, Section::Rules)
}

fn rules_actions(actions: &Receiver<MainAction>) -> Vec<RulesAction> {
    reported(actions)
        .into_iter()
        .map(|action| match action {
            MainAction::Rules(action) => action,
            other => panic!("not a Rules action: {other:?}"),
        })
        .collect()
}

/// Replaces the window's value, as the app does when it answers.
fn answer(rt: &mut Runtime<MainWindow>, value: MainValue) {
    rt.update(move |w, _| {
        w.set(value);
    });
    settle(rt);
}

fn press(rt: &mut Runtime<MainWindow>, key: Key) {
    rt.key(KeyEvent::from(key));
    settle(rt);
}

fn type_text(rt: &mut Runtime<MainWindow>, text: &str) {
    press(rt, Key::Text(text.into()));
}

#[test]
fn the_page_is_titled_rules_and_names_its_two_groups() {
    let (rt, _) = rules(|_| {});
    let read = spoken(&rt);
    for words in ["Rules", "Text", "Macros"] {
        assert!(read.contains(words), "{words}");
    }
}

#[test]
fn each_switch_is_named_and_reports_its_new_value() {
    let (mut rt, actions) = rules(|_| {});
    let read = spoken(&rt);
    for title in [
        "Numbers as digits",
        "Spoken quotes and brackets",
        "Say \u{201C}press enter\u{201D} to send",
    ] {
        assert!(read.contains(title), "{title}");
    }
    click(&mut rt, "rules/numbers/switch");
    click(&mut rt, "rules/delimiters/switch");
    click(&mut rt, "rules/press-enter/switch");
    assert_eq!(
        rules_actions(&actions),
        vec![
            RulesAction::SetNumbers(false),
            RulesAction::SetDelimiters(false),
            RulesAction::SetPressEnter(false),
        ]
    );
}

#[test]
fn a_switch_shows_the_value_until_the_app_replaces_it() {
    let (mut rt, actions) = rules(|v| v.rules.numbers = false);
    click(&mut rt, "rules/numbers/switch");
    click(&mut rt, "rules/numbers/switch");
    assert_eq!(
        rules_actions(&actions),
        vec![RulesAction::SetNumbers(true); 2]
    );
    let mut value = with_macros();
    value.rules.numbers = true;
    answer(&mut rt, value);
    click(&mut rt, "rules/numbers/switch");
    assert_eq!(
        rules_actions(&actions),
        vec![RulesAction::SetNumbers(false)]
    );
}

#[test]
fn each_macro_reads_its_phrase_and_what_it_pastes() {
    let (rt, _) = rules(|_| {});
    let read = spoken(&rt);
    for words in [
        "sample sign-off",
        "home address",
        "1 Example Street, Sampletown",
        "Pastes nothing",
        "Edit home address",
        "Delete home address",
    ] {
        assert!(read.contains(words), "{words}");
    }
    for key in ["rules/macro/1", "rules/macro/2", "rules/macro/3"] {
        assert!(rt.find(key).is_some(), "{key}");
    }
    assert!(rt.find("rules/empty").is_none());
}

#[test]
fn edit_and_delete_name_their_macro() {
    let (mut rt, actions) = rules(|_| {});
    click(&mut rt, "rules/macro/3/edit");
    click(&mut rt, "rules/macro/2/delete");
    assert_eq!(
        rules_actions(&actions),
        vec![
            RulesAction::OpenEditor(Some(MacroId(3))),
            RulesAction::Delete(MacroId(2)),
        ]
    );
}

#[test]
fn add_macro_opens_a_new_editor_and_is_disabled_while_one_is_open() {
    let (mut rt, actions) = rules(|_| {});
    click(&mut rt, "rules/add");
    assert_eq!(rules_actions(&actions), vec![RulesAction::OpenEditor(None)]);

    let (mut rt, actions) = rules(|v| v.rules.editor = Some(editor(None, "", "")));
    rt.click("rules/add");
    settle(&mut rt);
    assert!(rules_actions(&actions).is_empty());
}

#[test]
fn while_an_editor_is_open_no_row_can_be_edited_or_deleted() {
    let (mut rt, actions) =
        rules(|v| v.rules.editor = Some(editor(Some(1), "sample sign-off", "")));
    for key in [
        "rules/macro/3/edit",
        "rules/macro/3/delete",
        "rules/macro/2/delete",
    ] {
        assert!(rt.find(key).is_some(), "{key} is drawn, disabled");
        rt.click(key);
        settle(&mut rt);
    }
    assert!(rules_actions(&actions).is_empty());
}

#[test]
fn no_macros_shows_the_empty_state_whose_button_adds_one() {
    let (mut rt, actions) = rules(|v| v.rules.macros.clear());
    let read = spoken(&rt);
    assert!(read.contains("No macros yet"));
    assert!(read.contains(
        "A macro turns a short phrase, said by itself, into text you use often: an address, a sign-off, a snippet."
    ));
    click(&mut rt, "rules/empty/add");
    assert_eq!(rules_actions(&actions), vec![RulesAction::OpenEditor(None)]);
}

#[test]
fn a_new_editor_over_an_empty_list_replaces_the_empty_state() {
    let (rt, _) = rules(|v| {
        v.rules.macros.clear();
        v.rules.editor = Some(editor(None, "", ""));
    });
    assert!(rt.find("rules/empty").is_none());
    assert!(rt.find("rules/editor").is_some());
}

#[test]
fn a_new_macros_editor_comes_first_and_every_row_stays() {
    let (rt, _) = rules(|v| v.rules.editor = Some(editor(None, "", "")));
    let editor_at = rt.find("rules/editor").expect("the editor").1;
    for key in ["rules/macro/1", "rules/macro/2", "rules/macro/3"] {
        let row_at = rt.find(key).expect(key).1;
        assert!(editor_at < row_at, "{key} is under the editor");
    }
    let read = spoken(&rt);
    for words in ["When I say", "Text to paste", "Cancel", "Save"] {
        assert!(read.contains(words), "{words}");
    }
}

#[test]
fn an_edited_macros_editor_takes_the_place_of_its_row() {
    let (rt, _) = rules(|v| v.rules.editor = Some(editor(Some(2), "empty one", "")));
    assert!(rt.find("rules/macro/2").is_none());
    let above = rt.find("rules/macro/1").expect("row 1").1;
    let editor_at = rt.find("rules/editor").expect("the editor").1;
    let below = rt.find("rules/macro/3").expect("row 3").1;
    assert!(above < editor_at && editor_at < below);
}

#[test]
fn the_fields_show_the_draft_the_value_holds() {
    let (mut rt, _) = rules(|v| v.rules.editor = Some(editor(None, "draft phrase", "draft words")));
    let read = spoken(&rt);
    assert!(read.contains("draft phrase"));
    assert!(read.contains("draft words"));

    // The app closes that editor and opens another: the fields show the new draft.
    let mut value = with_macros();
    value.rules.editor = None;
    answer(&mut rt, value.clone());
    value.rules.editor = Some(editor(Some(3), "home address", "a changed address"));
    answer(&mut rt, value);
    let read = spoken(&rt);
    assert!(!read.contains("draft phrase"));
    assert!(read.contains("a changed address"));
}

#[test]
fn typing_in_either_field_reports_both_fields() {
    let (mut rt, actions) = rules(|v| v.rules.editor = Some(editor(Some(3), "home address", "")));
    click(&mut rt, "rules/editor/text");
    type_text(&mut rt, "x");
    click(&mut rt, "rules/editor/phrase");
    press(&mut rt, Key::End);
    type_text(&mut rt, "!");
    assert_eq!(
        rules_actions(&actions),
        vec![
            RulesAction::EditDraft {
                phrase: "home address".into(),
                text: "x".into(),
            },
            RulesAction::EditDraft {
                phrase: "home address!".into(),
                text: "x".into(),
            },
        ]
    );
}

#[test]
fn return_in_the_phrase_saves_and_in_the_text_starts_a_line() {
    let (mut rt, actions) = rules(|v| v.rules.editor = Some(editor(None, "sign", "Thanks")));
    click(&mut rt, "rules/editor/phrase");
    press(&mut rt, Key::Enter);
    assert_eq!(rules_actions(&actions), vec![RulesAction::Save]);

    click(&mut rt, "rules/editor/text");
    press(&mut rt, Key::End);
    press(&mut rt, Key::Enter);
    let reported = rules_actions(&actions);
    assert!(!reported.contains(&RulesAction::Save), "{reported:?}");
    assert_eq!(
        reported.last(),
        Some(&RulesAction::EditDraft {
            phrase: "sign".into(),
            text: "Thanks\n".into(),
        })
    );
}

#[test]
fn save_and_cancel_report_and_escape_cancels() {
    let (mut rt, actions) = rules(|v| v.rules.editor = Some(editor(None, "sign", "Thanks")));
    click(&mut rt, "rules/editor/save");
    click(&mut rt, "rules/editor/cancel");
    click(&mut rt, "rules/editor/phrase");
    press(&mut rt, Key::Escape);
    assert_eq!(
        rules_actions(&actions),
        vec![
            RulesAction::Save,
            RulesAction::CloseEditor,
            RulesAction::CloseEditor
        ]
    );
}

#[test]
fn a_draft_with_a_problem_cannot_be_saved() {
    let (mut rt, actions) = rules(|v| {
        let mut open = editor(None, "sample sign-off", "Hi");
        open.problem = Some(MacroProblem::DuplicatePhrase);
        v.rules.editor = Some(open);
    });
    click(&mut rt, "rules/editor/save");
    click(&mut rt, "rules/editor/phrase");
    press(&mut rt, Key::Enter);
    assert!(rules_actions(&actions).is_empty());
}

#[test]
fn each_problem_is_worded_under_the_editor() {
    let cases = [
        (MacroProblem::EmptyPhrase, "Enter what you\u{2019}ll say."),
        (
            MacroProblem::DuplicatePhrase,
            "Another macro already uses this phrase.",
        ),
        (
            MacroProblem::PhraseTooLong(100),
            "Use at most 100 characters for the phrase.",
        ),
        (
            MacroProblem::TextTooLong(10_000),
            "Use at most 10,000 characters for the text.",
        ),
        (
            MacroProblem::Full(500),
            "You have 500 macros, the most there can be.",
        ),
        (
            MacroProblem::NotSaved,
            "The macro couldn\u{2019}t be saved. Try again.",
        ),
    ];
    for (problem, words) in cases {
        let (rt, _) = rules(|v| {
            // Something typed, so even a missing phrase is pointed out.
            let mut open = editor(None, "", "Hi");
            open.problem = Some(problem);
            v.rules.editor = Some(open);
        });
        assert!(spoken(&rt).contains(words), "{problem:?}");
        assert!(rt.find("rules/editor/message").is_some(), "{problem:?}");
    }
}

#[test]
fn a_new_empty_editor_is_not_scolded_but_cannot_be_saved() {
    let (mut rt, actions) = rules(|v| {
        let mut open = editor(None, "", "");
        open.problem = Some(MacroProblem::EmptyPhrase);
        v.rules.editor = Some(open);
    });
    assert!(rt.find("rules/editor/message").is_none());
    assert!(!spoken(&rt).contains("Enter what you\u{2019}ll say."));
    click(&mut rt, "rules/editor/save");
    assert!(rules_actions(&actions).is_empty());
}

#[test]
fn the_phrase_field_takes_focus_when_the_editor_opens() {
    let (mut rt, actions) = rules(|_| {});
    click(&mut rt, "rules/macro/3/edit");
    assert_eq!(
        rules_actions(&actions),
        vec![RulesAction::OpenEditor(Some(MacroId(3)))]
    );
    let mut value = with_macros();
    value.rules.editor = Some(editor(
        Some(3),
        "home address",
        "1 Example Street, Sampletown",
    ));
    answer(&mut rt, value);
    let focused = rt.presented_focus_key().map(str::to_string);
    assert!(
        focused
            .as_deref()
            .is_some_and(|key| key.starts_with("rules/editor/phrase")),
        "{focused:?}"
    );
}

#[test]
fn a_full_list_is_drawn_whole() {
    let (rt, _) = rules(|v| {
        v.rules.macros = (1..=500)
            .map(|n| macro_row(n, &format!("phrase {n}"), &format!("text {n}")))
            .collect();
        let mut open = editor(None, "", "");
        open.problem = Some(MacroProblem::Full(500));
        v.rules.editor = Some(open);
    });
    assert!(rt.find("rules/macro/1").is_some());
    assert!(rt.find("rules/macro/500").is_some());
    let read = spoken(&rt);
    assert!(read.contains("phrase 500"));
    assert!(read.contains("You have 500 macros, the most there can be."));
}

#[test]
fn a_reopened_editor_shows_the_apps_draft_not_what_was_typed_before() {
    let (mut rt, actions) = rules(|v| v.rules.editor = Some(editor(None, "", "")));
    click(&mut rt, "rules/editor/phrase");
    type_text(&mut rt, "abandoned");
    // The app has not echoed the draft when the user cancels and opens a new editor again.
    click(&mut rt, "rules/editor/cancel");
    let mut value = with_macros();
    answer(&mut rt, value.clone());
    click(&mut rt, "rules/add");
    value.rules.editor = Some(editor(None, "", ""));
    answer(&mut rt, value);
    assert!(!spoken(&rt).contains("abandoned"));
    type_text(&mut rt, "n");
    assert_eq!(
        rules_actions(&actions).last(),
        Some(&RulesAction::EditDraft {
            phrase: "n".into(),
            text: String::new(),
        })
    );
}

/// Focus goes back to what opened the editor when it closes, by Cancel, Escape or Save, whether the editor was
/// opened by a click or from the keyboard: Add Macro for a new macro, the macro's Edit for one edited. (The phrase
/// field had focus; without this it would land on another row's Edit.)
#[test]
fn closing_the_editor_puts_focus_back_on_what_opened_it() {
    let saved = {
        let mut value = with_macros();
        value.rules.macros.insert(0, macro_row(4, "new one", ""));
        value
    };
    let cases = [
        ("rules/add", None, "rules/add"),
        ("rules/macro/1/edit", Some(1), "rules/macro/1/edit"),
        ("rules/macro/3/edit", Some(3), "rules/macro/3/edit"),
    ];
    for (opener, editing, back_to) in cases {
        for by_click in [true, false] {
            for close in ["cancel", "escape", "save"] {
                let (mut rt, actions) = rules(|_| {});
                if by_click {
                    click(&mut rt, opener);
                } else {
                    let key = opener.to_string();
                    rt.update(move |_, tx| tx.focus(&key, true));
                    settle(&mut rt);
                    press(&mut rt, Key::Text(" ".into()));
                }
                assert_eq!(
                    rules_actions(&actions),
                    vec![RulesAction::OpenEditor(editing.map(MacroId))]
                );
                let mut open = with_macros();
                open.rules.editor = Some(editor(editing, "new one", ""));
                answer(&mut rt, open);
                assert_eq!(rt.presented_focus_key(), Some("rules/editor/phrase"));
                match close {
                    "cancel" => click(&mut rt, "rules/editor/cancel"),
                    "escape" => press(&mut rt, Key::Escape),
                    _ => click(&mut rt, "rules/editor/save"),
                }
                let closed = if close == "save" {
                    RulesAction::Save
                } else {
                    RulesAction::CloseEditor
                };
                assert_eq!(rules_actions(&actions), vec![closed]);
                let answered = if close == "save" && editing.is_none() {
                    saved.clone()
                } else {
                    with_macros()
                };
                answer(&mut rt, answered);
                assert_eq!(
                    rt.presented_focus_key(),
                    Some(back_to),
                    "{opener}, {}, closed by {close}",
                    if by_click {
                        "clicked"
                    } else {
                        "from the keyboard"
                    }
                );
            }
        }
    }
}
