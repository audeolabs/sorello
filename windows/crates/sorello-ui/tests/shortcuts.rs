//! Shortcuts' contract (ui.md, 4.5): the three recorders show what the value says
//! and report one action per press, each refusal shows under its own recorder, and the double tap's choice and the
//! prompt tag show as the value has them.

mod support;

use sorello_ui::keys::{KeyCombo, KeyName, Modifier, ModifierName, Side};
use sorello_ui::main_window::{MainAction, MainValue, MainWindow, Section};
use sorello_ui::screens::shortcuts::{DoubleTap, Recorder, Refusal, ShortcutKind, ShortcutsAction};
use support::{click, reported, sample, settle, spoken, window};

type Window = (
    rune::Runtime<MainWindow>,
    std::sync::mpsc::Receiver<MainAction>,
);

fn shortcuts(change: impl FnOnce(&mut MainValue)) -> Window {
    let mut value = sample();
    change(&mut value);
    window(value, Section::Shortcuts)
}

fn idle(keys: Option<KeyCombo>) -> Recorder {
    Recorder::Idle {
        keys,
        refusal: None,
    }
}

fn refused(keys: Option<KeyCombo>, refusal: Refusal) -> Recorder {
    Recorder::Idle {
        keys,
        refusal: Some(refusal),
    }
}

/// Ctrl+Alt+Space.
fn ctrl_alt_space() -> KeyCombo {
    let either = |name| Modifier { name, side: None };
    KeyCombo::new(
        vec![either(ModifierName::Ctrl), either(ModifierName::Alt)],
        Some(KeyName {
            label: "Space".into(),
            spoken: "Space".into(),
        }),
    )
    .expect("not empty")
}

/// Right Ctrl alone.
fn right_ctrl() -> KeyCombo {
    KeyCombo::new(
        vec![Modifier {
            name: ModifierName::Ctrl,
            side: Some(Side::Right),
        }],
        None,
    )
    .expect("not empty")
}

fn action(a: ShortcutsAction) -> MainAction {
    MainAction::Shortcuts(a)
}

const ROWS: [(&str, ShortcutKind); 3] = [
    ("shortcuts/hold", ShortcutKind::HoldToTalk),
    ("shortcuts/toggle", ShortcutKind::TapToToggle),
    ("shortcuts/paste-again", ShortcutKind::PasteAgain),
];

fn well(row: &str) -> String {
    format!("{row}/well")
}

fn clear(row: &str) -> String {
    format!("{row}/clear")
}

/// The open menu's items: each title, and whether it is checked.
fn items(rt: &rune::Runtime<MainWindow>) -> Vec<(String, bool)> {
    let menu = rt.popup_menu().expect("the menu opened");
    menu.entries()
        .iter()
        .filter_map(|entry| match entry {
            rune::PopupEntry::Item(item) => Some((item.title().to_string(), item.is_checked())),
            _ => None,
        })
        .collect()
}

fn count(haystack: &str, needle: &str) -> usize {
    haystack.matches(needle).count()
}

#[test]
fn the_page_shows_its_groups_and_each_recorder_by_name() {
    let (rt, _) = shortcuts(|v| v.shortcuts.toggle = idle(Some(ctrl_alt_space())));
    let read = spoken(&rt);
    for words in [
        "Shortcuts",
        "Dictation",
        "Hold to Talk",
        "Tap to Toggle",
        "Paste Again",
        "Double tap",
        "Double-tap Hold to Talk",
        "Tag",
    ] {
        assert!(read.contains(words), "{words}");
    }
    assert!(
        read.contains("Left Windows Left Control"),
        "Hold to Talk's keys, spoken"
    );
    assert!(
        read.contains("Control Alt Space"),
        "Tap to Toggle's keys, spoken"
    );
    assert_eq!(count(&read, "Not set"), 1, "only Paste Again is unset");
}

#[test]
fn hold_to_talk_is_never_shown_unset() {
    // The app's invariant broken: the screen shows the default rather than "Not set".
    let (rt, _) = shortcuts(|v| {
        v.shortcuts.hold = idle(None);
        v.shortcuts.toggle = idle(Some(ctrl_alt_space()));
        v.shortcuts.paste_again = idle(Some(right_ctrl()));
    });
    let read = spoken(&rt);
    assert!(!read.contains("Not set"), "{read}");
    assert!(read.contains("Left Windows Left Control"));
    assert!(
        rt.find(&clear("shortcuts/hold")).is_none(),
        "nothing to undo: it shows the default"
    );
}

#[test]
fn clicking_a_recorder_asks_to_record_its_shortcut() {
    for (row, kind) in ROWS {
        let (mut rt, actions) = shortcuts(|_| {});
        click(&mut rt, &well(row));
        assert_eq!(
            reported(&actions),
            vec![action(ShortcutsAction::Record(kind))],
            "{row}"
        );
    }
}

#[test]
fn clicking_a_listening_recorder_cancels_it() {
    for (row, kind) in ROWS {
        let (mut rt, actions) = shortcuts(|v| match kind {
            ShortcutKind::HoldToTalk => v.shortcuts.hold = Recorder::Listening,
            ShortcutKind::TapToToggle => v.shortcuts.toggle = Recorder::Listening,
            ShortcutKind::PasteAgain => v.shortcuts.paste_again = Recorder::Listening,
        });
        assert!(
            spoken(&rt).contains("Recording. Press the new keys."),
            "{row}"
        );
        click(&mut rt, &well(row));
        assert_eq!(
            reported(&actions),
            vec![action(ShortcutsAction::CancelRecording(kind))],
            "{row}"
        );
    }
}

#[test]
fn a_recorder_shows_the_value_until_the_app_replaces_it() {
    let (mut rt, actions) = shortcuts(|_| {});
    click(&mut rt, &well("shortcuts/toggle"));
    click(&mut rt, &well("shortcuts/toggle"));
    // Nothing changed the value, so both clicks asked to record.
    assert_eq!(
        reported(&actions),
        vec![action(ShortcutsAction::Record(ShortcutKind::TapToToggle)); 2]
    );
    let mut value = sample();
    value.shortcuts.toggle = Recorder::Listening;
    rt.update(|w, _| {
        w.set(value);
    });
    settle(&mut rt);
    click(&mut rt, &well("shortcuts/toggle"));
    assert_eq!(
        reported(&actions),
        vec![action(ShortcutsAction::CancelRecording(
            ShortcutKind::TapToToggle
        ))]
    );
}

#[test]
fn a_set_shortcut_can_be_cleared_and_an_unset_one_has_no_clear_button() {
    let (mut rt, actions) = shortcuts(|v| {
        v.shortcuts.toggle = idle(Some(ctrl_alt_space()));
        v.shortcuts.paste_again = idle(None);
    });
    assert!(spoken(&rt).contains("Clear Tap to Toggle shortcut"));
    assert!(!spoken(&rt).contains("Clear Paste Again shortcut"));
    assert!(rt.find(&clear("shortcuts/paste-again")).is_none());
    click(&mut rt, &clear("shortcuts/toggle"));
    assert_eq!(
        reported(&actions),
        vec![action(ShortcutsAction::Clear(ShortcutKind::TapToToggle))]
    );

    let (mut rt, actions) = shortcuts(|v| v.shortcuts.paste_again = idle(Some(right_ctrl())));
    click(&mut rt, &clear("shortcuts/paste-again"));
    assert_eq!(
        reported(&actions),
        vec![action(ShortcutsAction::Clear(ShortcutKind::PasteAgain))]
    );
}

#[test]
fn hold_to_talk_offers_its_default_back_only_when_it_is_on_other_keys() {
    let (rt, _) = shortcuts(|_| {});
    assert!(
        rt.find(&clear("shortcuts/hold")).is_none(),
        "on the default"
    );
    assert!(!spoken(&rt).contains("for Hold to Talk"));

    let (mut rt, actions) = shortcuts(|v| v.shortcuts.hold = idle(Some(right_ctrl())));
    assert!(spoken(&rt).contains("Use Left Win+Left Ctrl for Hold to Talk"));
    assert!(!spoken(&rt).contains("Clear Hold to Talk shortcut"));
    click(&mut rt, &clear("shortcuts/hold"));
    assert_eq!(
        reported(&actions),
        vec![action(ShortcutsAction::Clear(ShortcutKind::HoldToTalk))]
    );
}

#[test]
fn nothing_is_cleared_while_a_recorder_listens() {
    let (mut rt, actions) = shortcuts(|v| v.shortcuts.toggle = Recorder::Listening);
    if rt.find(&clear("shortcuts/toggle")).is_some() {
        rt.click(&clear("shortcuts/toggle"));
        settle(&mut rt);
    }
    assert!(reported(&actions).is_empty());
}

#[test]
fn each_refusal_is_worded_for_windows() {
    let cases = [
        (
            Refusal::Unusable,
            "Press a key with modifiers, or modifier keys alone.",
        ),
        (
            Refusal::Escape,
            "Escape cancels a dictation, so it can\u{2019}t be a shortcut.",
        ),
        (
            Refusal::TypingKey,
            "Add a modifier such as Ctrl or Alt. A key that types can\u{2019}t be a shortcut alone.",
        ),
        (Refusal::Reserved, "Windows keeps these keys for itself."),
        (
            Refusal::UsedBy(ShortcutKind::HoldToTalk),
            "Hold to Talk already uses these keys.",
        ),
        (
            Refusal::UsedBy(ShortcutKind::PasteAgain),
            "Paste Again already uses these keys.",
        ),
    ];
    for (refusal, words) in cases {
        let (rt, _) = shortcuts(|v| v.shortcuts.toggle = refused(None, refusal));
        assert_eq!(count(&spoken(&rt), words), 1, "{refusal:?}");
    }
}

#[test]
fn a_refusal_shows_under_its_own_recorder_and_no_other() {
    let (rt, _) = shortcuts(|v| {
        v.shortcuts.paste_again = refused(None, Refusal::UsedBy(ShortcutKind::HoldToTalk));
    });
    let read = spoken(&rt);
    assert_eq!(count(&read, "already uses these keys"), 1);
    // In reading order, after Paste Again's recorder and before the next group.
    let refusal = read
        .find("Hold to Talk already uses these keys.")
        .expect("shown");
    let paste_again = read.find("Paste Again").expect("the row");
    let double_tap = read.find("Double tap").expect("the next group");
    assert!(paste_again < refusal && refusal < double_tap, "{read}");
    let (_, row_y) = rt.find("shortcuts/paste-again").expect("the row");
    let (_, toggle_y) = rt.find("shortcuts/toggle").expect("the row above");
    let (_, message_y) = rt
        .find("shortcuts/paste-again/refusal")
        .expect("the message");
    assert!(toggle_y < message_y, "not under Tap to Toggle");
    assert!(row_y <= message_y, "within or under Paste Again's row");

    // Two actions refused at once each say their own.
    let (rt, _) = shortcuts(|v| {
        v.shortcuts.toggle = refused(None, Refusal::Escape);
        v.shortcuts.paste_again = refused(None, Refusal::Reserved);
    });
    let read = spoken(&rt);
    assert!(read.contains("Escape cancels a dictation"));
    assert!(read.contains("Windows keeps these keys for itself."));
    assert!(rt.find("shortcuts/hold/refusal").is_none());
}

#[test]
fn the_double_tap_menu_offers_three_choices_and_reports_the_one_picked() {
    let (mut rt, actions) = shortcuts(|_| {});
    let read = spoken(&rt);
    assert!(read.contains("Dictate hands-free"));
    assert!(
        read.contains("Tap Hold to Talk twice to start. Tap it once more to stop and paste."),
        "the choice's sentence describes the pop-up"
    );
    click(&mut rt, "shortcuts/double-tap/menu");
    let titles: Vec<String> = items(&rt).into_iter().map(|(title, _)| title).collect();
    assert_eq!(
        titles,
        ["Dictate hands-free", "Start a prompt", "Do nothing"]
    );
    rt.resolve_popup(Some("prompt")).expect("picked");
    settle(&mut rt);
    click(&mut rt, "shortcuts/double-tap/menu");
    rt.resolve_popup(Some("off")).expect("picked");
    settle(&mut rt);
    click(&mut rt, "shortcuts/double-tap/menu");
    rt.resolve_popup(Some("hands-free")).expect("picked");
    settle(&mut rt);
    click(&mut rt, "shortcuts/double-tap/menu");
    rt.resolve_popup(None).expect("dismissed");
    settle(&mut rt);
    assert_eq!(
        reported(&actions),
        vec![
            action(ShortcutsAction::SetDoubleTap(DoubleTap::Prompt)),
            action(ShortcutsAction::SetDoubleTap(DoubleTap::Off)),
            action(ShortcutsAction::SetDoubleTap(DoubleTap::HandsFree)),
        ]
    );
}

#[test]
fn each_double_tap_choice_is_named_and_explained() {
    let cases = [
        (
            DoubleTap::HandsFree,
            "Dictate hands-free",
            "Tap Hold to Talk twice to start. Tap it once more to stop and paste.",
        ),
        (
            DoubleTap::Prompt,
            "Start a prompt",
            "Tap Hold to Talk, then hold it as you speak. The text starts with a tag, so an AI agent knows it was dictated.",
        ),
        (
            DoubleTap::Off,
            "Do nothing",
            "Tapping Hold to Talk twice does nothing.",
        ),
    ];
    for (choice, title, sentence) in cases {
        let (mut rt, _) = shortcuts(|v| v.shortcuts.double_tap = choice);
        let read = spoken(&rt);
        assert!(read.contains(title), "{choice:?}");
        assert!(read.contains(sentence), "{choice:?}");
        click(&mut rt, "shortcuts/double-tap/menu");
        let checked: Vec<String> = items(&rt)
            .into_iter()
            .filter(|(_, checked)| *checked)
            .map(|(title, _)| title)
            .collect();
        assert_eq!(checked, [title], "only the chosen item is checked");
    }
}

#[test]
fn the_tag_is_shown_verbatim_and_dimmed_unless_a_double_tap_starts_a_prompt() {
    let tag = "<voice note & \u{201C}more\u{201D}>";
    for (choice, opacity) in [
        (DoubleTap::HandsFree, 0.5),
        (DoubleTap::Off, 0.5),
        (DoubleTap::Prompt, 1.0),
    ] {
        let (rt, _) = shortcuts(|v| {
            v.shortcuts.double_tap = choice;
            v.shortcuts.prompt_tag = tag.into();
        });
        assert!(
            spoken(&rt).contains(&format!("Tag: {tag}")),
            "{choice:?}: verbatim"
        );
        let (_, drawn) = rt.presented("shortcuts/tag").expect("the tag row");
        assert!((drawn - opacity).abs() < 1e-3, "{choice:?}: {drawn}");
    }
}

#[test]
fn the_value_says_which_recorders_listen_so_leaving_can_cancel_them() {
    let mut value = sample().shortcuts;
    assert!(value.listening().is_empty());
    value.paste_again = Recorder::Listening;
    value.hold = Recorder::Listening;
    assert_eq!(
        value.listening(),
        [ShortcutKind::HoldToTalk, ShortcutKind::PasteAgain],
        "in the screen's order"
    );
    assert_eq!(value.recorder(ShortcutKind::TapToToggle), &value.toggle);
}

#[test]
fn leaving_the_screen_cancels_a_listening_recorder() {
    let (mut rt, actions) = shortcuts(|v| {
        v.shortcuts.toggle = Recorder::Listening;
        v.shortcuts.paste_again = Recorder::Listening;
    });
    click(&mut rt, "sidebar/dictionary");
    assert_eq!(
        reported(&actions),
        vec![
            action(ShortcutsAction::CancelRecording(ShortcutKind::TapToToggle)),
            action(ShortcutsAction::CancelRecording(ShortcutKind::PasteAgain)),
        ]
    );

    let (mut rt, actions) = shortcuts(|_| {});
    click(&mut rt, "sidebar/general");
    assert!(reported(&actions).is_empty());
}
