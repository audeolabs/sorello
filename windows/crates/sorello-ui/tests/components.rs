//! The shared controls' contract (ui.md, 1.4 and 4.8): each control's action
//! reaches its handler once per press, a disabled one reports nothing, the recorder shows what its value says, and
//! every control reads to a screen reader by name. The controls are drawn in a small window of the tests' own,
//! whose state records what each handler was told.

mod support;

use rune::{Cx, El, Env, Ime, Key, KeyEvent, Mods, Runtime, TextEdit, col, row, text};
use sorello_ui::components::{
    Button, CapSize, FieldText, RecorderClear, TextField, chip, dialog, key_caps, preset_picker,
    recorder_row, removable_chip,
};
use sorello_ui::keys::{KeyCombo, KeyName, Modifier, ModifierName, Side};
use sorello_ui::screens::shortcuts::Recorder;
use support::{click, settle, spoken};

/// What the window shows, and what its handlers were told, in order.
struct Host {
    shows: Shows,
    word: TextEdit,
    note: TextEdit,
    test: TextEdit,
    enabled: bool,
    problem: bool,
    recorder: Recorder,
    refusal: Option<&'static str>,
    clear: RecorderClear,
    chosen: usize,
    /// Two fields whose text the app also holds, and the app's drafts for them.
    a: FieldText,
    b: FieldText,
    draft_a: String,
    draft_b: String,
    told: Vec<String>,
}

#[derive(Clone, Copy, PartialEq)]
enum Shows {
    Fields,
    Recorder,
    Chips,
    Picker,
    Dialog,
    Synced,
}

impl Host {
    fn new(shows: Shows) -> Self {
        Host {
            shows,
            word: TextEdit::default(),
            note: TextEdit::default(),
            test: TextEdit::default(),
            enabled: true,
            problem: false,
            recorder: Recorder::Idle {
                keys: Some(hold()),
                refusal: None,
            },
            refusal: None,
            clear: RecorderClear::Clear {
                name: "Clear Test shortcut".into(),
            },
            chosen: 1,
            a: FieldText::default(),
            b: FieldText::default(),
            draft_a: String::new(),
            draft_b: String::new(),
            told: Vec::new(),
        }
    }
}

fn view(h: &Host, _: &mut Cx<Host>) -> El {
    let content = match h.shows {
        Shows::Fields => col()
            .gap(12.0)
            .child(
                TextField::new("t/word", |h: &mut Host| &mut h.word, &h.word)
                    .placeholder("Word or phrase")
                    .label("Word")
                    .problem(h.problem)
                    .enabled(h.enabled)
                    .on_change(|h: &mut Host, text| h.told.push(format!("change {text}")))
                    .on_submit(|h: &mut Host, _| h.told.push("submit".into()))
                    .build(),
            )
            // Beside a caption, as the macro editor lays it out.
            .child(
                row().w_full().gap(12.0).child(text("Paste").w(76.0)).child(
                    row().grow(1.0).shrink().min_w(0.0).child(
                        TextField::new("t/note", |h: &mut Host| &mut h.note, &h.note)
                            .label("Paste")
                            .lines(3, 6)
                            .enabled(h.enabled)
                            .on_change(|h: &mut Host, text| h.told.push(format!("note {text}")))
                            .on_submit(|h: &mut Host, _| h.told.push("note submit".into()))
                            .build(),
                    ),
                ),
            )
            .child(
                TextField::new("t/test", |h: &mut Host| &mut h.test, &h.test)
                    .label("Test")
                    .lines(4, 6)
                    .large()
                    .build(),
            ),
        Shows::Recorder => col().child(recorder_row(
            "t/rec",
            "Test",
            &h.recorder,
            h.refusal,
            h.clear.clone(),
            |h: &mut Host, _| h.told.push("well".into()),
            |h: &mut Host, _| h.told.push("clear".into()),
        )),
        Shows::Chips => col()
            .gap(8.0)
            .child(chip("t/chip", "Notes"))
            .child(removable_chip(
                "t/app",
                "Terminal",
                "Remove Terminal",
                |h: &mut Host, _| h.told.push("remove".into()),
            )),
        Shows::Picker => col().child(preset_picker(
            "t/strength",
            &[
                ("\u{d7}0.5", "Strength 0.5"),
                ("\u{d7}1", "Strength 1"),
                ("\u{d7}1.41", "Strength 1.41"),
            ],
            h.chosen,
            h.enabled,
            |h: &mut Host, index, _| h.told.push(format!("choose {index}")),
        )),
        Shows::Dialog => col()
            .w_full()
            .h_full()
            .child(
                Button::primary("t/behind", "Behind")
                    .build(|h: &mut Host, _| h.told.push("behind".into())),
            )
            .child(dialog(
                "t/dialog",
                "Clear the Run Log?",
                "Every dictation and its audio are deleted from this PC.",
                vec![
                    Button::quiet("t/dialog/cancel", "Cancel")
                        .build(|h: &mut Host, _| h.told.push("cancel".into())),
                    Button::primary("t/dialog/clear", "Clear All")
                        .build(|h: &mut Host, _| h.told.push("confirm".into())),
                ],
                |h: &mut Host, _| h.told.push("dismiss".into()),
            )),
        Shows::Synced => col()
            .gap(12.0)
            .child(
                TextField::synced(
                    "t/a",
                    h,
                    |h: &mut Host| &mut h.a,
                    &h.a,
                    |h: &Host| h.draft_a.as_str(),
                )
                .label("Phrase")
                .problem(h.problem)
                .on_change(|h: &mut Host, text| h.told.push(format!("a {text}")))
                .build(),
            )
            .child(
                TextField::synced(
                    "t/b",
                    h,
                    |h: &mut Host| &mut h.b,
                    &h.b,
                    |h: &Host| h.draft_b.as_str(),
                )
                .label("Text")
                .lines(3, 6)
                .on_change(|h: &mut Host, text| h.told.push(format!("b {text}")))
                .build(),
            ),
    };
    col().w_full().h_full().padding(20.0).child(content)
}

fn host(shows: Shows, change: impl FnOnce(&mut Host)) -> Runtime<Host> {
    let mut state = Host::new(shows);
    change(&mut state);
    let mut rt = Runtime::new(state, view, (480.0, 320.0), Env::new(true, 2.0));
    rt.frame(0.0);
    settle(&mut rt);
    rt
}

fn told(rt: &mut Runtime<Host>) -> Vec<String> {
    std::mem::take(&mut rt.state.told)
}

fn press(rt: &mut Runtime<Host>, key: Key) {
    rt.key(KeyEvent {
        key,
        mods: Mods::default(),
    });
    settle(rt);
}

fn type_text(rt: &mut Runtime<Host>, text: &str) {
    rt.ime(Ime::Commit(text.into()));
    settle(rt);
}

fn sided(name: ModifierName, side: Side) -> Modifier {
    Modifier {
        name,
        side: Some(side),
    }
}

/// Left Win + Left Ctrl: two caps.
fn hold() -> KeyCombo {
    KeyCombo::new(
        vec![
            sided(ModifierName::Ctrl, Side::Left),
            sided(ModifierName::Win, Side::Left),
        ],
        None,
    )
    .expect("not empty")
}

/// Six sided modifiers: the longest kind of shortcut.
fn six() -> KeyCombo {
    let mut modifiers = Vec::new();
    for name in [ModifierName::Win, ModifierName::Ctrl, ModifierName::Alt] {
        modifiers.push(sided(name, Side::Left));
        modifiers.push(sided(name, Side::Right));
    }
    KeyCombo::new(modifiers, None).expect("not empty")
}

fn ctrl_alt_space() -> KeyCombo {
    KeyCombo::new(
        vec![
            Modifier {
                name: ModifierName::Ctrl,
                side: None,
            },
            Modifier {
                name: ModifierName::Alt,
                side: None,
            },
        ],
        Some(KeyName {
            label: "Space".into(),
            spoken: "Space".into(),
        }),
    )
    .expect("not empty")
}

// The text field.

#[test]
fn a_field_reports_each_edit_with_its_new_text() {
    let mut rt = host(Shows::Fields, |_| {});
    click(&mut rt, "t/word");
    type_text(&mut rt, "Ka");
    type_text(&mut rt, "ia");
    assert_eq!(told(&mut rt), ["change Ka", "change Kaia"]);
    press(&mut rt, Key::Backspace);
    assert_eq!(told(&mut rt), ["change Kai"]);
}

#[test]
fn return_submits_a_one_line_field_once() {
    let mut rt = host(Shows::Fields, |_| {});
    click(&mut rt, "t/word");
    type_text(&mut rt, "Kaia");
    told(&mut rt);
    press(&mut rt, Key::Enter);
    assert_eq!(told(&mut rt), ["submit"]);
    assert_eq!(rt.state.word.text, "Kaia", "Return adds no line");
}

#[test]
fn return_starts_a_new_line_in_a_multi_line_field_and_ctrl_return_submits() {
    let mut rt = host(Shows::Fields, |_| {});
    click(&mut rt, "t/note");
    type_text(&mut rt, "Best");
    press(&mut rt, Key::Enter);
    type_text(&mut rt, "Ana");
    assert_eq!(
        told(&mut rt),
        ["note Best", "note Best\n", "note Best\nAna"]
    );
    rt.key(KeyEvent {
        key: Key::Enter,
        // The primary modifier: Ctrl on Windows (Rune sets `cmd` with it), ⌘ on the Mac the tests run on.
        mods: Mods {
            cmd: true,
            ..Mods::default()
        },
    });
    settle(&mut rt);
    assert_eq!(told(&mut rt), ["note submit"]);
}

#[test]
fn a_disabled_field_takes_no_typing_and_reports_nothing() {
    let mut rt = host(Shows::Fields, |h| h.enabled = false);
    rt.click("t/word");
    settle(&mut rt);
    type_text(&mut rt, "Kaia");
    press(&mut rt, Key::Enter);
    assert!(told(&mut rt).is_empty());
    assert_eq!(rt.state.word.text, "");
}

#[test]
fn a_field_reads_by_its_name_and_says_when_it_has_a_problem() {
    let rt = host(Shows::Fields, |_| {});
    let read = spoken(&rt);
    assert!(read.contains("Word"), "{read}");
    assert!(!read.contains("invalid"), "{read}");
    let rt = host(Shows::Fields, |h| h.problem = true);
    assert!(spoken(&rt).contains("invalid"), "{}", spoken(&rt));
}

/// What Rune laid out and painted for the element keyed `key`.
fn element(rt: &Runtime<Host>, key: &str) -> rune::ElementInfo {
    rt.elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some(key))
        .unwrap_or_else(|| panic!("{key} is not on the screen"))
}

/// The height of one line of the field keyed `key`.
fn line_height(rt: &Runtime<Host>, key: &str) -> f32 {
    element(rt, key)
        .text_style
        .expect("a text style")
        .line_height
}

#[test]
fn a_multi_line_field_grows_with_its_text_to_its_most_lines() {
    let height = |lines: usize| {
        let text = vec!["line"; lines].join("\n");
        let rt = host(Shows::Fields, move |h| h.note = TextEdit::new(text));
        let surface = element(&rt, "t/note/surface").rect[3];
        let line = line_height(&rt, "t/note");
        (surface - 14.0) / line
    };
    assert!(
        (height(1) - 3.0).abs() < 0.1,
        "3 lines at least: {}",
        height(1)
    );
    assert!((height(5) - 5.0).abs() < 0.1, "grows: {}", height(5));
    assert!(
        (height(8) - 6.0).abs() < 0.1,
        "6 at most, then scrolls: {}",
        height(8)
    );
}

#[test]
fn the_large_field_is_setups_test_field() {
    // ui.md 5: 15 regular, padding 14, radius 12, the pill's fill; 4 lines at least.
    let mut rt = host(Shows::Fields, |_| {});
    let style = element(&rt, "t/test").text_style.expect("a text style");
    assert_eq!((style.size, style.weight), (15.0, 400.0));
    let surface = element(&rt, "t/test/surface");
    assert_eq!(surface.radius, 12.0);
    let lines = (surface.rect[3] - 28.0) / style.line_height;
    assert!((lines - 4.0).abs() < 0.1, "{lines}");
    // White 60% at 1 DIP while focused.
    click(&mut rt, "t/test");
    let edge = element(&rt, "t/test/surface")
        .border_color
        .expect("an edge");
    assert!((edge.a - 0.6).abs() < 0.01, "{edge:?}");
    click(&mut rt, "t/word");
    let edge = element(&rt, "t/word/surface")
        .border_color
        .expect("an edge");
    assert!(
        (edge.a - 0.7).abs() < 0.01,
        "the regular field's focus edge: {edge:?}"
    );
}

// A field whose text the app also holds.

/// What field A shows for the app's draft as it stands.
fn shown_a(rt: &Runtime<Host>) -> String {
    rt.state.a.observe(&rt.state.draft_a);
    rt.state.a.text()
}

/// The app answers: its draft for field A becomes `text`.
fn app_says(rt: &mut Runtime<Host>, text: &str) {
    let text = text.to_string();
    rt.update(move |h, _| h.draft_a = text);
    settle(rt);
}

#[test]
fn a_value_that_changes_elsewhere_never_undoes_typing_the_app_has_not_echoed() {
    let mut rt = host(Shows::Synced, |_| {});
    click(&mut rt, "t/a");
    type_text(&mut rt, "K");
    type_text(&mut rt, "a");
    // The app is one edit behind, then something unrelated in the value changes.
    app_says(&mut rt, "K");
    rt.update(|h, _| h.problem = true);
    settle(&mut rt);
    assert_eq!(shown_a(&rt), "Ka");
    type_text(&mut rt, "i");
    assert_eq!(
        told(&mut rt),
        ["a K", "a Ka", "a Kai"],
        "typing went on from what was shown"
    );
    // The late echoes arrive, in order.
    app_says(&mut rt, "Ka");
    app_says(&mut rt, "Kai");
    assert_eq!(shown_a(&rt), "Kai");
}

#[test]
fn moving_to_another_field_before_the_echo_keeps_what_was_typed() {
    let mut rt = host(Shows::Synced, |_| {});
    click(&mut rt, "t/a");
    type_text(&mut rt, "Ka");
    type_text(&mut rt, "ia");
    click(&mut rt, "t/b");
    type_text(&mut rt, "Best");
    assert_eq!(shown_a(&rt), "Kaia");
    app_says(&mut rt, "Ka");
    assert_eq!(shown_a(&rt), "Kaia", "an old echo is not a new draft");
    click(&mut rt, "t/a");
    type_text(&mut rt, "!");
    assert_eq!(told(&mut rt), ["a Ka", "a Kaia", "b Best", "a Kaia!"]);
}

#[test]
fn a_draft_the_app_replaced_replaces_the_field() {
    let mut rt = host(Shows::Synced, |_| {});
    click(&mut rt, "t/a");
    type_text(&mut rt, "Kaia");
    app_says(&mut rt, "Kaia");
    // An add cleared the draft.
    app_says(&mut rt, "");
    assert_eq!(shown_a(&rt), "");
    type_text(&mut rt, "B");
    assert_eq!(told(&mut rt), ["a Kaia", "a B"]);
}

#[test]
fn a_reset_field_shows_the_apps_draft_not_abandoned_typing() {
    let mut rt = host(Shows::Synced, |h| h.draft_a = "sample sign-off".into());
    assert_eq!(shown_a(&rt), "sample sign-off", "the first draft is taken");
    click(&mut rt, "t/a");
    type_text(&mut rt, "!");
    assert_eq!(told(&mut rt), ["a sample sign-off!"]);
    // The editor is closed unanswered and opened again on the same macro: the same draft as before.
    assert_eq!(
        shown_a(&rt),
        "sample sign-off!",
        "without a reset the draft is not new"
    );
    rt.update(|h, _| h.a.reset());
    settle(&mut rt);
    assert_eq!(shown_a(&rt), "sample sign-off");
    click(&mut rt, "t/a");
    type_text(&mut rt, "?");
    assert_eq!(told(&mut rt), ["a sample sign-off?"]);
}

// Key caps.

#[test]
fn key_caps_read_as_one_phrase() {
    let mut rt = Runtime::new(
        (),
        |_: &(), _: &mut Cx<()>| {
            col()
                .child(key_caps("caps/hold", Some(&hold()), CapSize::Regular))
                .child(key_caps(
                    "caps/toggle",
                    Some(&ctrl_alt_space()),
                    CapSize::Small,
                ))
                .child(key_caps("caps/none", None, CapSize::Regular))
        },
        (300.0, 200.0),
        Env::new(true, 2.0),
    );
    rt.frame(0.0);
    let read = spoken(&rt);
    assert!(read.contains("Left Windows Left Control"), "{read}");
    assert!(read.contains("Control Alt Space"), "{read}");
    assert!(read.contains("Not set"), "{read}");
    for key in ["caps/hold", "caps/toggle", "caps/none"] {
        assert!(rt.find(key).is_some(), "{key}");
    }
    // One cap per modifier, then the key, keyed in order.
    let x = |key: &str| rt.find(key).expect(key).0;
    assert!(x("caps/toggle/0") < x("caps/toggle/1") && x("caps/toggle/1") < x("caps/toggle/2"));
    assert!(rt.find("caps/toggle/3").is_none());
}

// The shortcut recorder.

#[test]
fn an_idle_recorder_shows_its_keys_and_a_press_of_its_well_asks_to_listen() {
    let mut rt = host(Shows::Recorder, |_| {});
    let read = spoken(&rt);
    assert!(read.contains("Test shortcut"), "{read}");
    assert!(read.contains("Left Windows Left Control"), "{read}");
    assert!(!read.contains("Press keys"), "{read}");
    assert!(rt.find("t/rec/caps").is_some());
    click(&mut rt, "t/rec/well");
    assert_eq!(told(&mut rt), ["well"]);
    click(&mut rt, "t/rec/well");
    assert_eq!(told(&mut rt), ["well"], "once per press");
}

#[test]
fn a_listening_recorder_says_so_and_its_well_cancels() {
    let mut rt = host(Shows::Recorder, |h| h.recorder = Recorder::Listening);
    let read = spoken(&rt);
    assert!(read.contains("Recording. Press the new keys."), "{read}");
    assert!(!read.contains("Left Control"), "{read}");
    assert!(rt.find("t/rec/caps").is_none());
    click(&mut rt, "t/rec/well");
    assert_eq!(told(&mut rt), ["well"]);
}

#[test]
fn a_clear_button_shows_while_idle_with_keys_reports_once_and_is_disabled_while_listening() {
    let mut rt = host(Shows::Recorder, |_| {});
    assert!(spoken(&rt).contains("Clear Test shortcut"));
    click(&mut rt, "t/rec/clear");
    assert_eq!(told(&mut rt), ["clear"]);

    let unset = |h: &mut Host| {
        h.recorder = Recorder::Idle {
            keys: None,
            refusal: None,
        }
    };
    let rt = host(Shows::Recorder, unset);
    assert!(rt.find("t/rec/clear").is_none());
    assert!(!spoken(&rt).contains("Clear Test shortcut"));
    assert!(spoken(&rt).contains("Not set"));

    // ui.md 1.4: both clear buttons are shown, disabled, while the recorder listens.
    let mut rt = host(Shows::Recorder, |h| h.recorder = Recorder::Listening);
    assert!(rt.find("t/rec/clear").is_some(), "shown while listening");
    click(&mut rt, "t/rec/clear");
    assert!(told(&mut rt).is_empty(), "and disabled");
}

#[test]
fn an_undo_button_shows_as_the_caller_says_and_is_disabled_while_listening() {
    let undo = |visible| RecorderClear::Undo {
        name: "Use Left Win+Left Ctrl for Test".into(),
        visible,
    };
    let rt = host(Shows::Recorder, |h| h.clear = undo(false));
    assert!(rt.find("t/rec/clear").is_none());

    let mut rt = host(Shows::Recorder, |h| h.clear = undo(true));
    assert!(spoken(&rt).contains("Use Left Win+Left Ctrl for Test"));
    click(&mut rt, "t/rec/clear");
    assert_eq!(told(&mut rt), ["clear"]);

    let mut rt = host(Shows::Recorder, |h| {
        h.clear = undo(true);
        h.recorder = Recorder::Listening;
    });
    click(&mut rt, "t/rec/clear");
    assert!(told(&mut rt).is_empty());
}

#[test]
fn a_refusal_shows_under_the_row_in_the_callers_words() {
    let rt = host(Shows::Recorder, |_| {});
    assert!(rt.find("t/rec/refusal").is_none());
    let rt = host(Shows::Recorder, |h| {
        h.refusal = Some("Windows keeps these keys for itself.")
    });
    let read = spoken(&rt);
    assert_eq!(
        read.matches("Windows keeps these keys for itself.").count(),
        1,
        "{read}"
    );
    let (_, well_y) = rt.find("t/rec/well").expect("the well");
    let (_, message_y) = rt.find("t/rec/refusal").expect("the message");
    assert!(message_y > well_y, "under the row");
}

#[test]
fn a_long_shortcut_wraps_its_caps_only_when_the_well_is_full() {
    // Six small sided caps fit on one line of the 480 DIP window's full-width well.
    let rt = host(Shows::Recorder, |h| {
        h.recorder = Recorder::Idle {
            keys: Some(six()),
            refusal: None,
        }
    });
    let y = |key: &str| rt.find(key).expect(key).1;
    for index in 1..6 {
        let cap = format!("t/rec/caps/{index}");
        assert!(
            (y(&cap) - y("t/rec/caps/0")).abs() < 1.0,
            "{cap} on the first line"
        );
    }
}

#[test]
fn a_long_shortcut_puts_its_well_under_the_title() {
    let rt = host(Shows::Recorder, |_| {});
    let (_, title_y) = rt.find("t/rec/title").expect("title");
    let (_, well_y) = rt.find("t/rec/well").expect("well");
    assert!(
        (title_y - well_y).abs() < 1.0,
        "beside the title with two caps"
    );

    let rt = host(Shows::Recorder, |h| {
        h.recorder = Recorder::Idle {
            keys: Some(six()),
            refusal: None,
        }
    });
    let (_, title_y) = rt.find("t/rec/title").expect("title");
    let (_, well_y) = rt.find("t/rec/well").expect("well");
    assert!(well_y > title_y + 8.0, "under the title with six caps");
}

// Chips.

#[test]
fn chips_read_as_their_labels_and_the_remove_button_reports_once() {
    let mut rt = host(Shows::Chips, |_| {});
    let read = spoken(&rt);
    assert!(
        read.contains("Notes") && read.contains("Terminal"),
        "{read}"
    );
    assert!(read.contains("Remove Terminal"), "{read}");
    assert!(rt.find("t/chip/remove").is_none());
    click(&mut rt, "t/app/remove");
    assert_eq!(told(&mut rt), ["remove"]);
}

// The preset picker.

#[test]
fn each_segment_reports_its_index_once_per_press() {
    let mut rt = host(Shows::Picker, |_| {});
    let read = spoken(&rt);
    for name in ["Strength 0.5", "Strength 1", "Strength 1.41"] {
        assert!(read.contains(name), "{name}: {read}");
    }
    click(&mut rt, "t/strength/2");
    click(&mut rt, "t/strength/0");
    click(&mut rt, "t/strength/1");
    assert_eq!(told(&mut rt), ["choose 2", "choose 0", "choose 1"]);
}

#[test]
fn the_picker_shows_the_choice_it_was_given_until_given_another() {
    let mut rt = host(Shows::Picker, |_| {});
    let at = |rt: &Runtime<Host>, key: &str| rt.find(key).expect(key).0;
    assert!((at(&rt, "t/strength/chosen") - at(&rt, "t/strength/1")).abs() < 1.0);
    click(&mut rt, "t/strength/2");
    assert!(
        (at(&rt, "t/strength/chosen") - at(&rt, "t/strength/1")).abs() < 1.0,
        "a press alone moves nothing"
    );
    rt.update(|h, _| h.chosen = 2);
    for _ in 0..60 {
        rt.frame(1.0 / 60.0);
    }
    assert!((at(&rt, "t/strength/chosen") - at(&rt, "t/strength/2")).abs() < 1.0);
}

#[test]
fn a_segment_turns_to_ink_under_the_pointer() {
    let mut rt = host(Shows::Picker, |_| {});
    let ink = |rt: &Runtime<Host>| {
        element(rt, "t/strength/2/label")
            .text_color
            .expect("a colour")
            .a
    };
    assert!(ink(&rt) < 0.7, "secondary at rest: {}", ink(&rt));
    let (x, y) = rt.find("t/strength/2").expect("the segment");
    rt.pointer_move(x, y);
    for _ in 0..30 {
        rt.frame(1.0 / 60.0);
    }
    assert!(ink(&rt) > 0.99, "ink under the pointer: {}", ink(&rt));
}

#[test]
fn a_disabled_picker_reports_nothing() {
    let mut rt = host(Shows::Picker, |h| h.enabled = false);
    for segment in ["t/strength/0", "t/strength/2"] {
        rt.click(segment);
        settle(&mut rt);
    }
    assert!(told(&mut rt).is_empty());
}

// The dialog.

#[test]
fn escape_dismisses_the_dialog_once() {
    let mut rt = host(Shows::Dialog, |_| {});
    press(&mut rt, Key::Escape);
    assert_eq!(told(&mut rt), ["dismiss"]);
}

#[test]
fn the_dialogs_buttons_report_and_what_is_behind_it_does_not() {
    let mut rt = host(Shows::Dialog, |_| {});
    click(&mut rt, "t/dialog/cancel");
    click(&mut rt, "t/dialog/clear");
    assert_eq!(told(&mut rt), ["cancel", "confirm"]);
    rt.click("t/behind");
    settle(&mut rt);
    assert!(told(&mut rt).is_empty(), "the scrim covers it");
}

#[test]
fn the_dialog_reads_as_its_title_and_sentence() {
    let rt = host(Shows::Dialog, |_| {});
    let read = spoken(&rt);
    assert!(read.contains("Clear the Run Log?"), "{read}");
    assert!(
        read.contains("Every dictation and its audio are deleted from this PC."),
        "{read}"
    );
    assert!(!read.contains("Behind"), "what is behind is hidden: {read}");
}

#[test]
fn a_dialog_portaled_from_deep_in_a_page_covers_the_whole_window() {
    fn page(_: &(), _: &mut Cx<()>) -> El {
        let deep = col().key("deep").size(120.0, 40.0).portal(
            rune::OverlayTarget::new("sorello-dialog"),
            dialog(
                "p/dialog",
                "Clear the Run Log?",
                "Every dictation and its audio are deleted from this PC.",
                Vec::new(),
                |_: &mut (), _| {},
            ),
        );
        col().w_full().h_full().child(
            col()
                .padding(200.0)
                .scroll(rune::ScrollSpec::default())
                .child(deep),
        )
    }
    let mut rt = Runtime::new((), page, (480.0, 320.0), Env::new(true, 2.0));
    rt.frame(0.0);
    settle(&mut rt);
    let (x, y) = rt.find("p/dialog/card").expect("the card");
    assert!(
        (x - 240.0).abs() < 2.0 && (y - 160.0).abs() < 2.0,
        "centred in the window: {x}, {y}"
    );
}
