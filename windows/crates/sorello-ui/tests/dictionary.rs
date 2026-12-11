//! Dictionary's contract (ui.md, 4.7): the count, the add card, the words with
//! their menus and delete, the empty and model-less states, and the one action each control reports.

mod support;

use std::sync::mpsc::Receiver;

use rune::{Key, KeyEvent, Mods, PopupMenu, Runtime};
use sorello_ui::main_window::{MainAction, MainValue, MainWindow, Section};
use sorello_ui::screens::dictionary::{
    AppId, AppLimit, DictionaryAction, DictionaryProblem, StrengthPreset, WordDraft, WordId,
    WordRow,
};
use support::{click, reported, sample, settle, spoken, window};

fn app(id: &str, name: &str) -> AppLimit {
    AppLimit {
        id: AppId(id.into()),
        name: name.into(),
    }
}

fn word(text: &str, strength: StrengthPreset, apps: Vec<AppLimit>) -> WordRow {
    WordRow {
        id: WordId(text.to_lowercase()),
        text: text.into(),
        strength,
        apps,
    }
}

/// The sample with three invented words, one limited to two apps, and two known apps.
fn with_words(value: &mut MainValue) {
    let d = &mut value.dictionary;
    d.words = vec![
        word("Quorvex", StrengthPreset::X2, Vec::new()),
        word(
            "Zentarion API",
            StrengthPreset::X2_83,
            vec![
                app("windowsterminal.exe", "Terminal"),
                app("notepad.exe", "Notepad"),
            ],
        ),
        word("Brindlemoor", StrengthPreset::X1, Vec::new()),
    ];
    d.known_apps = vec![
        app("notepad.exe", "Notepad"),
        app("windowsterminal.exe", "Terminal"),
    ];
}

type Window = (Runtime<MainWindow>, Receiver<MainAction>);

fn dictionary(change: impl FnOnce(&mut MainValue)) -> Window {
    let mut value = sample();
    with_words(&mut value);
    change(&mut value);
    window(value, Section::Dictionary)
}

fn draft(text: &str) -> impl FnOnce(&mut MainValue) {
    let text = text.to_string();
    move |v: &mut MainValue| v.dictionary.draft.text = text
}

fn action(action: DictionaryAction) -> MainAction {
    MainAction::Dictionary(action)
}

fn key(rt: &mut Runtime<MainWindow>, key: Key) {
    rt.key(KeyEvent {
        key,
        mods: Mods::default(),
    });
    settle(rt);
}

fn type_text(rt: &mut Runtime<MainWindow>, text: &str) {
    key(rt, Key::Text(text.into()));
}

/// The menu that pressing `face` opened.
fn open_menu(rt: &mut Runtime<MainWindow>, face: &str) -> PopupMenu {
    click(rt, face);
    rt.popup_menu().expect("the menu opened").clone()
}

fn pick(rt: &mut Runtime<MainWindow>, face: &str, item: &str) {
    let menu = open_menu(rt, face);
    assert!(menu.find(item).is_some(), "{item} is not in {menu:?}");
    rt.resolve_popup(Some(item)).expect("picked");
    settle(rt);
}

fn checked(menu: &PopupMenu) -> Vec<String> {
    let mut ids = Vec::new();
    for entry in menu.entries() {
        if let rune::PopupEntry::Item(item) = entry
            && item.is_checked()
        {
            ids.push(item.title().to_string());
        }
    }
    ids
}

fn titles(menu: &PopupMenu) -> Vec<String> {
    menu.entries()
        .iter()
        .map(|entry| match entry {
            rune::PopupEntry::Item(item) => item.title().to_string(),
            rune::PopupEntry::Separator => "—".to_string(),
            other => format!("{other:?}"),
        })
        .collect()
}

// The presets.

#[test]
fn the_presets_run_from_half_to_eight_with_their_labels() {
    let labels: Vec<String> = StrengthPreset::ALL.iter().map(|p| p.label()).collect();
    assert_eq!(
        labels,
        ["×0.5", "×1", "×1.41", "×2", "×2.83", "×4", "×5.66", "×8"]
    );
    let values: Vec<f64> = StrengthPreset::ALL.iter().map(|p| p.value()).collect();
    assert_eq!(values, [0.5, 1.0, 1.41, 2.0, 2.83, 4.0, 5.66, 8.0]);
    assert_eq!(StrengthPreset::X1_41.spoken(), "Strength 1.41");
    assert_eq!(StrengthPreset::X0_5.spoken(), "Strength 0.5");
}

// The count.

#[test]
fn the_count_is_the_words_against_the_capacity_grouped_by_thousands() {
    let (rt, _) = dictionary(|_| {});
    assert!(spoken(&rt).contains("3 of 1,000 words"));
    let (rt, _) = dictionary(|v| v.dictionary.words.clear());
    assert!(spoken(&rt).contains("0 of 1,000 words"));
    let (rt, _) = dictionary(|v| {
        let one = v.dictionary.words[0].clone();
        v.dictionary.words = vec![one; 1234];
        v.dictionary.capacity = 12_345;
    });
    assert!(spoken(&rt).contains("1,234 of 12,345 words"));
}

// The words.

#[test]
fn no_words_says_what_goes_in_the_list() {
    let (rt, _) = dictionary(|v| v.dictionary.words.clear());
    assert!(rt.find("dictionary/empty").is_some());
    let read = spoken(&rt);
    assert!(read.contains("No words yet"));
    assert!(read.contains(
        "Add names and terms that get misheard. A higher strength pulls harder toward the spelling."
    ));
}

#[test]
fn each_word_shows_its_strength_its_apps_and_a_named_delete() {
    let (rt, _) = dictionary(|_| {});
    let read = spoken(&rt);
    for text in [
        "Quorvex",
        "Zentarion API",
        "Brindlemoor",
        "×2",
        "×2.83",
        "×1",
    ] {
        assert!(read.contains(text), "{text}");
    }
    assert!(read.contains("Only in Terminal and Notepad"), "{read}");
    assert!(read.contains("Delete Zentarion API"));
    assert!(rt.find("dictionary/empty").is_none());
}

#[test]
fn delete_reports_the_word() {
    let (mut rt, actions) = dictionary(|_| {});
    click(&mut rt, "dictionary/word/zentarion api/delete");
    assert_eq!(
        reported(&actions),
        vec![action(DictionaryAction::Delete(WordId(
            "zentarion api".into()
        )))]
    );
}

#[test]
fn a_words_strength_menu_checks_its_preset_and_reports_the_choice() {
    let (mut rt, actions) = dictionary(|_| {});
    let menu = open_menu(&mut rt, "dictionary/word/quorvex/strength");
    assert_eq!(
        titles(&menu),
        ["×0.5", "×1", "×1.41", "×2", "×2.83", "×4", "×5.66", "×8"]
    );
    assert_eq!(checked(&menu), ["×2"]);
    rt.resolve_popup(None).expect("dismissed");
    settle(&mut rt);
    pick(&mut rt, "dictionary/word/quorvex/strength", "strength-5");
    assert_eq!(
        reported(&actions),
        vec![action(DictionaryAction::SetStrength(
            WordId("quorvex".into()),
            StrengthPreset::X4
        ))]
    );
}

#[test]
fn a_words_apps_menu_offers_everywhere_and_the_known_apps_and_nothing_else() {
    // No "Other App…": the apps offered are the value's and no others (ruling A22).
    let (mut rt, _) = dictionary(|_| {});
    let everywhere = open_menu(&mut rt, "dictionary/word/quorvex/apps");
    assert_eq!(
        titles(&everywhere),
        ["Everywhere", "Only in", "Notepad", "Terminal"]
    );
    assert_eq!(checked(&everywhere), ["Everywhere"]);
    assert!(
        !everywhere.find("only-in").expect("a heading").is_enabled(),
        "the heading is not a choice"
    );
    rt.resolve_popup(None).expect("dismissed");
    settle(&mut rt);
    let limited = open_menu(&mut rt, "dictionary/word/zentarion api/apps");
    assert_eq!(checked(&limited), ["Notepad", "Terminal"]);
}

#[test]
fn a_words_apps_menu_reports_the_whole_new_set() {
    let quorvex = || WordId("quorvex".into());
    let zentarion = || WordId("zentarion api".into());
    let (mut rt, actions) = dictionary(|_| {});
    pick(&mut rt, "dictionary/word/quorvex/apps", "app-1");
    pick(&mut rt, "dictionary/word/zentarion api/apps", "app-0");
    pick(&mut rt, "dictionary/word/zentarion api/apps", "everywhere");
    assert_eq!(
        reported(&actions),
        vec![
            action(DictionaryAction::SetApps(
                quorvex(),
                vec![AppId("windowsterminal.exe".into())]
            )),
            // Notepad was chosen: choosing it again takes it away and keeps the rest.
            action(DictionaryAction::SetApps(
                zentarion(),
                vec![AppId("windowsterminal.exe".into())]
            )),
            action(DictionaryAction::SetApps(zentarion(), Vec::new())),
        ]
    );
}

#[test]
fn the_apps_menu_without_known_apps_has_no_heading() {
    let (mut rt, _) = dictionary(|v| v.dictionary.known_apps.clear());
    let menu = open_menu(&mut rt, "dictionary/word/quorvex/apps");
    assert_eq!(titles(&menu), ["Everywhere"]);
}

#[test]
fn a_words_apps_button_says_where_the_word_applies() {
    let (rt, _) = dictionary(|_| {});
    let read = spoken(&rt);
    assert!(read.contains("Apps"));
    assert!(read.contains("Everywhere"));
}

// The add card.

#[test]
fn typing_reports_what_the_field_holds() {
    let (mut rt, actions) = dictionary(|_| {});
    click(&mut rt, "dictionary/word-field");
    type_text(&mut rt, "Q");
    type_text(&mut rt, "u");
    assert_eq!(
        reported(&actions),
        vec![
            action(DictionaryAction::EditDraft("Q".into())),
            action(DictionaryAction::EditDraft("Qu".into())),
        ]
    );
}

#[test]
fn add_and_return_report_add_for_a_word_that_can_be_added() {
    let (mut rt, actions) = dictionary(draft("Kestrelline"));
    click(&mut rt, "dictionary/add");
    assert_eq!(reported(&actions), vec![action(DictionaryAction::Add)]);

    let (mut rt, actions) = dictionary(draft(""));
    click(&mut rt, "dictionary/word-field");
    type_text(&mut rt, "Kestrelline");
    let mut value = sample();
    with_words(&mut value);
    value.dictionary.draft.text = "Kestrelline".into();
    rt.update(|w, _| {
        w.set(value);
    });
    settle(&mut rt);
    key(&mut rt, Key::Enter);
    assert_eq!(
        reported(&actions),
        vec![
            action(DictionaryAction::EditDraft("Kestrelline".into())),
            action(DictionaryAction::Add),
        ]
    );
}

#[test]
fn add_reports_nothing_while_the_word_cannot_be_added() {
    type Change = fn(&mut MainValue);
    let refusals: [(&str, Change); 5] = [
        ("an empty field", |_| {}),
        ("a problem with the word", |v| {
            v.dictionary.draft.text = "1234".into();
            v.dictionary.draft.problem = Some(DictionaryProblem::NoLetter);
        }),
        ("a problem with the dictionary", |v| {
            v.dictionary.draft.text = "Kestrelline".into();
            v.dictionary.draft.problem = Some(DictionaryProblem::NotSaved);
        }),
        ("a full dictionary", |v| {
            v.dictionary.draft.text = "Kestrelline".into();
            v.dictionary.capacity = 3;
        }),
        ("no model", |v| {
            v.dictionary.draft.text = "Kestrelline".into();
            v.dictionary.editable = false;
        }),
    ];
    for (case, change) in refusals {
        let (mut rt, actions) = dictionary(change);
        rt.click("dictionary/add");
        settle(&mut rt);
        assert!(reported(&actions).is_empty(), "{case}");
    }
}

#[test]
fn a_problem_with_the_word_shows_only_once_something_is_typed() {
    let (rt, _) = dictionary(|v| v.dictionary.draft.problem = Some(DictionaryProblem::Empty));
    assert!(rt.find("dictionary/problem").is_none());
    assert!(!spoken(&rt).contains("Enter a word or phrase."));
    let (rt, _) = dictionary(|v| {
        v.dictionary.draft.text = "1234".into();
        v.dictionary.draft.problem = Some(DictionaryProblem::NoLetter);
    });
    assert!(rt.find("dictionary/problem").is_some());
    assert!(spoken(&rt).contains("Include at least one letter."));
}

#[test]
fn a_problem_with_the_dictionary_always_shows() {
    for (problem, words) in [
        (
            DictionaryProblem::Full(1000),
            "The dictionary is full (1,000 words).",
        ),
        (
            DictionaryProblem::AppsFull(32),
            "Words can be limited to at most 32 apps.",
        ),
        (
            DictionaryProblem::NotSaved,
            "The dictionary couldn\u{2019}t be saved. Nothing was changed.",
        ),
    ] {
        let (rt, _) = dictionary(|v| v.dictionary.draft.problem = Some(problem));
        assert!(spoken(&rt).contains(words), "{problem:?}");
    }
}

#[test]
fn every_problem_with_the_word_is_worded_without_quoting_it() {
    for (problem, words) in [
        (DictionaryProblem::Empty, "Enter a word or phrase."),
        (DictionaryProblem::TooManyWords(8), "Use at most 8 words."),
        (
            DictionaryProblem::TooLong(100),
            "Use at most 100 characters.",
        ),
        (DictionaryProblem::NoLetter, "Include at least one letter."),
        (
            DictionaryProblem::Unencodable,
            "This has characters the speech model can\u{2019}t write.",
        ),
    ] {
        let (rt, _) = dictionary(|v| {
            v.dictionary.draft.text = "Xyzzy".into();
            v.dictionary.draft.problem = Some(problem);
        });
        let read = spoken(&rt);
        assert!(read.contains(words), "{problem:?}");
        assert_eq!(read.matches("Xyzzy").count(), 1, "only the field holds it");
    }
}

#[test]
fn a_full_dictionary_says_so_whatever_the_draft() {
    let (rt, _) = dictionary(|v| v.dictionary.capacity = 3);
    assert!(spoken(&rt).contains("The dictionary is full (3 words)."));
}

#[test]
fn without_the_model_nothing_can_be_changed_and_the_screen_says_why() {
    let (mut rt, actions) = dictionary(|v| v.dictionary.editable = false);
    assert!(
        spoken(&rt).contains(
            "The dictionary can\u{2019}t be changed until the speech model is available."
        )
    );
    for control in [
        "dictionary/add",
        "dictionary/use-in",
        "dictionary/word/quorvex/strength",
        "dictionary/word/quorvex/apps",
        "dictionary/word/quorvex/delete",
    ] {
        rt.click(control);
        settle(&mut rt);
        assert!(rt.popup_menu().is_none(), "{control} opened a menu");
    }
    rt.click("dictionary/word-field");
    settle(&mut rt);
    type_text(&mut rt, "Q");
    assert!(reported(&actions).is_empty());
}

#[test]
fn the_draft_strength_is_chosen_from_the_presets() {
    let (mut rt, actions) = dictionary(|_| {});
    let read = spoken(&rt);
    for preset in StrengthPreset::ALL {
        assert!(read.contains(&preset.spoken()), "{preset:?}");
    }
    click(&mut rt, "dictionary/strength/4");
    assert_eq!(
        reported(&actions),
        vec![action(DictionaryAction::SetDraftStrength(
            StrengthPreset::X2_83
        ))]
    );
}

#[test]
fn use_in_names_the_chosen_apps_as_a_list() {
    let (rt, _) = dictionary(|_| {});
    assert!(spoken(&rt).contains("Everywhere"));
    let (rt, _) = dictionary(|v| {
        v.dictionary.draft.apps = vec![
            AppId("notepad.exe".into()),
            AppId("windowsterminal.exe".into()),
        ];
    });
    assert!(spoken(&rt).contains("Notepad and Terminal"));
    let (rt, _) = dictionary(|v| {
        v.dictionary
            .known_apps
            .push(app("code.exe", "Visual Studio Code"));
        v.dictionary.draft.apps = vec![
            AppId("notepad.exe".into()),
            AppId("windowsterminal.exe".into()),
            AppId("code.exe".into()),
        ];
    });
    assert!(spoken(&rt).contains("Notepad, Terminal, and Visual Studio Code"));
}

#[test]
fn use_in_reports_the_drafts_new_apps() {
    let (mut rt, actions) = dictionary(|v| {
        v.dictionary.draft.apps = vec![AppId("notepad.exe".into())];
    });
    let menu = open_menu(&mut rt, "dictionary/use-in");
    assert_eq!(checked(&menu), ["Notepad"]);
    rt.resolve_popup(Some("app-1")).expect("picked");
    settle(&mut rt);
    pick(&mut rt, "dictionary/use-in", "app-0");
    pick(&mut rt, "dictionary/use-in", "everywhere");
    click(&mut rt, "dictionary/use-in");
    rt.resolve_popup(None).expect("dismissed");
    settle(&mut rt);
    assert_eq!(
        reported(&actions),
        vec![
            action(DictionaryAction::SetDraftApps(vec![
                AppId("notepad.exe".into()),
                AppId("windowsterminal.exe".into()),
            ])),
            action(DictionaryAction::SetDraftApps(Vec::new())),
            action(DictionaryAction::SetDraftApps(Vec::new())),
        ]
    );
}

// The field and the value.

#[test]
fn an_add_that_clears_the_draft_clears_the_field() {
    let (mut rt, actions) = dictionary(|_| {});
    click(&mut rt, "dictionary/word-field");
    type_text(&mut rt, "Kestrelline");
    let mut value = sample();
    with_words(&mut value);
    value.dictionary.draft.text = "Kestrelline".into();
    rt.update(|w, _| {
        w.set(value.clone());
    });
    settle(&mut rt);
    assert!(
        spoken(&rt).contains("Kestrelline"),
        "the app's echo leaves the field as it is"
    );
    click(&mut rt, "dictionary/add");
    value.dictionary.draft = WordDraft {
        text: String::new(),
        ..value.dictionary.draft.clone()
    };
    rt.update(|w, _| {
        w.set(value);
    });
    settle(&mut rt);
    assert!(!spoken(&rt).contains("Kestrelline"), "the field is empty");
    type_text(&mut rt, "O");
    assert_eq!(
        reported(&actions),
        vec![
            action(DictionaryAction::EditDraft("Kestrelline".into())),
            action(DictionaryAction::Add),
            action(DictionaryAction::EditDraft("O".into())),
        ],
        "typing after the add starts a new word"
    );
}

/// The value as the app would send it: the sample's words with `change` applied.
fn replace(rt: &mut Runtime<MainWindow>, change: impl FnOnce(&mut MainValue)) {
    let mut value = sample();
    with_words(&mut value);
    change(&mut value);
    rt.update(|w, _| {
        w.set(value);
    });
    settle(rt);
}

#[test]
fn a_change_elsewhere_in_the_value_leaves_typing_the_app_has_not_echoed() {
    let (mut rt, actions) = dictionary(|_| {});
    click(&mut rt, "dictionary/word-field");
    type_text(&mut rt, "Kes");
    // A word's strength changes before the echo of "Kes" arrives; the draft is still the app's old one.
    replace(&mut rt, |v| {
        v.dictionary.words[0].strength = StrengthPreset::X4
    });
    assert!(spoken(&rt).contains("Kes"), "the field kept the typing");
    type_text(&mut rt, "t");
    assert_eq!(
        reported(&actions),
        vec![
            action(DictionaryAction::EditDraft("Kes".into())),
            action(DictionaryAction::EditDraft("Kest".into())),
        ]
    );
}

#[test]
fn moving_to_another_control_before_the_echo_leaves_the_typing() {
    let (mut rt, actions) = dictionary(|_| {});
    click(&mut rt, "dictionary/word-field");
    type_text(&mut rt, "Kes");
    click(&mut rt, "dictionary/strength/3");
    // The app answers the strength before the text's echo.
    replace(&mut rt, |v| {
        v.dictionary.draft.strength = StrengthPreset::X2
    });
    assert!(spoken(&rt).contains("Kes"), "the field kept the typing");
    click(&mut rt, "dictionary/word-field");
    type_text(&mut rt, "t");
    assert_eq!(
        reported(&actions),
        vec![
            action(DictionaryAction::EditDraft("Kes".into())),
            action(DictionaryAction::SetDraftStrength(StrengthPreset::X2)),
            action(DictionaryAction::EditDraft("Kest".into())),
        ]
    );
}

#[test]
fn coming_back_to_the_screen_shows_the_apps_draft() {
    let (mut rt, _) = dictionary(|_| {});
    click(&mut rt, "dictionary/word-field");
    type_text(&mut rt, "Kes");
    replace(&mut rt, |v| v.dictionary.draft.text = "Kes".into());
    click(&mut rt, "sidebar/general");
    // Meanwhile the app's draft changes (an add from elsewhere cleared it).
    replace(&mut rt, |_| {});
    click(&mut rt, "sidebar/dictionary");
    assert!(
        !spoken(&rt).contains("Kes"),
        "the app's draft, not the old typing"
    );
    replace(&mut rt, |v| v.dictionary.draft.text = "Orrin".into());
    assert!(spoken(&rt).contains("Orrin"));
}

#[test]
fn escape_in_the_field_reports_nothing_and_keeps_the_text() {
    let (mut rt, actions) = dictionary(draft("Kestrelline"));
    click(&mut rt, "dictionary/word-field");
    key(&mut rt, Key::Escape);
    assert!(reported(&actions).is_empty());
    assert!(spoken(&rt).contains("Kestrelline"));
}
