//! Contact sheets of the shared controls (`ui-components`): every control in every state, on the card it sits on
//! in the screens, 640 DIP wide at 2x. The Mac has no such sheet; compare each control with the screens that show
//! it (`main-shortcuts-recording`, `main-dictionary`, `main-macros-editing`, `main-runlog`).

use rune::{Cx, El, TextEdit, col, row, text};
use sorello_ui::components::{
    Button, ButtonSize, CapSize, Inset, RecorderClear, TextField, card, chip, dialog, key_caps,
    preset_picker, recorder_row, removable_chip,
};
use sorello_ui::keys::{KeyCombo, KeyName, Modifier, ModifierName, Side};
use sorello_ui::screens::shortcuts::Recorder;
use sorello_ui::theme;

use crate::scene::{Scene, window};

/// A sheet's width.
const WIDTH: f32 = 640.0;

#[derive(Clone, Copy)]
enum Sheet {
    TextFields,
    KeyCaps,
    Recorders,
    Chips,
    Presets,
    Dialog,
}

/// A sheet and the fields it types in.
struct State {
    sheet: Sheet,
    fields: Vec<TextEdit>,
}

/// Every sheet.
pub fn scenes() -> Vec<Scene> {
    vec![
        sheet(
            "components-text-fields",
            Sheet::TextFields,
            660.0,
            Some("sheet/focused"),
        ),
        sheet("components-key-caps", Sheet::KeyCaps, 180.0, None),
        sheet("components-recorders", Sheet::Recorders, 410.0, None),
        sheet("components-chips", Sheet::Chips, 120.0, None),
        sheet("components-presets", Sheet::Presets, 190.0, None),
        sheet("components-dialog", Sheet::Dialog, 360.0, None),
    ]
}

fn sheet(name: &str, which: Sheet, height: f32, focus: Option<&'static str>) -> Scene {
    window(
        name,
        (WIDTH, height),
        2.0,
        move || State {
            sheet: which,
            fields: texts().into_iter().map(TextEdit::new).collect(),
        },
        view,
        move |rt| {
            if let Some(key) = focus {
                rt.click(key);
                rt.frame(1.0 / 60.0);
            }
        },
    )
}

/// What each text field on the sheet holds, in order.
fn texts() -> Vec<&'static str> {
    vec![
        "",
        "Kaia Okonkwo",
        "Kubernetes",
        "1234",
        "",
        "",
        "Best,\nAna",
        "One\nTwo\nThree\nFour\nFive\nSix\nSeven\nEight",
        "",
    ]
}

fn view(s: &State, _: &mut Cx<State>) -> El {
    let content = match s.sheet {
        Sheet::TextFields => text_fields(s),
        Sheet::KeyCaps => key_cap_sheet(),
        Sheet::Recorders => recorders(),
        Sheet::Chips => chips(),
        Sheet::Presets => presets(),
        Sheet::Dialog => return dialog_sheet(),
    };
    col()
        .w_full()
        .h_full()
        .padding(20.0)
        .gap(14.0)
        .fill(theme::screen())
        .child(content)
}

fn caption(words: &str) -> El {
    text(words.to_string())
        .font(theme::body(11.0, 400.0))
        .color(theme::secondary())
        .w(150.0)
}

/// A captioned line of the sheet.
fn line(words: &str, control: El) -> El {
    row()
        .w_full()
        .gap(12.0)
        .center_y()
        .child(caption(words))
        .child(row().grow(1.0).shrink().min_w(0.0).child(control))
}

fn field(s: &State, index: usize, key: &str) -> TextField<State> {
    TextField::new(
        key.to_string(),
        move |s: &mut State| &mut s.fields[index],
        &s.fields[index],
    )
}

fn text_fields(s: &State) -> El {
    let lines = [
        line(
            "Empty",
            field(s, 0, "sheet/empty")
                .placeholder("Word or phrase")
                .label("Word")
                .build(),
        ),
        line(
            "Holding text",
            field(s, 1, "sheet/filled").label("Word").build(),
        ),
        line(
            "Focused",
            field(s, 2, "sheet/focused").label("Word").build(),
        ),
        line(
            "With a problem",
            field(s, 3, "sheet/problem")
                .label("Word")
                .problem(true)
                .build(),
        ),
        line(
            "Disabled",
            field(s, 4, "sheet/disabled")
                .placeholder("Word or phrase")
                .label("Word")
                .enabled(false)
                .problem(true)
                .build(),
        ),
        line(
            "Lines 3\u{2013}6, empty",
            field(s, 5, "sheet/lines-empty")
                .placeholder("The text to paste")
                .label("Paste")
                .lines(3, 6)
                .build(),
        ),
        line(
            "Lines 3\u{2013}6, two",
            field(s, 6, "sheet/lines-two")
                .label("Paste")
                .lines(3, 6)
                .build(),
        ),
        line(
            "Lines 3\u{2013}6, eight",
            field(s, 7, "sheet/lines-eight")
                .label("Paste")
                .lines(3, 6)
                .build(),
        ),
        line(
            "Large, lines 4\u{2013}6",
            field(s, 8, "sheet/large")
                .placeholder("Your words appear here")
                .label("Test")
                .lines(4, 6)
                .large()
                .build(),
        ),
    ];
    col()
        .w_full()
        .padding(14.0)
        .gap(12.0)
        .radius(theme::metrics::CARD_RADIUS)
        .fill(theme::card())
        .children(lines)
}

fn sided(name: ModifierName, side: Side) -> Modifier {
    Modifier {
        name,
        side: Some(side),
    }
}

fn plain(name: ModifierName) -> Modifier {
    Modifier { name, side: None }
}

fn key(label: &str, spoken: &str) -> Option<KeyName> {
    Some(KeyName {
        label: label.into(),
        spoken: spoken.into(),
    })
}

fn combo(modifiers: Vec<Modifier>, key: Option<KeyName>) -> KeyCombo {
    KeyCombo::new(modifiers, key).expect("not empty")
}

/// Hold to Talk's default: Left Win and Left Ctrl.
fn hold() -> KeyCombo {
    combo(
        vec![
            sided(ModifierName::Ctrl, Side::Left),
            sided(ModifierName::Win, Side::Left),
        ],
        None,
    )
}

fn ctrl_alt_space() -> KeyCombo {
    combo(
        vec![plain(ModifierName::Ctrl), plain(ModifierName::Alt)],
        key("Space", "Space"),
    )
}

/// Five sided caps, as `main-shortcuts-recording` holds.
fn five() -> KeyCombo {
    combo(
        vec![
            sided(ModifierName::Win, Side::Right),
            sided(ModifierName::Ctrl, Side::Left),
            sided(ModifierName::Ctrl, Side::Right),
            sided(ModifierName::Alt, Side::Left),
            sided(ModifierName::Shift, Side::Right),
        ],
        None,
    )
}

/// Both sides of every modifier: the longest shortcut there is.
fn eight() -> KeyCombo {
    let mut modifiers = Vec::new();
    for name in [
        ModifierName::Win,
        ModifierName::Ctrl,
        ModifierName::Alt,
        ModifierName::Shift,
    ] {
        modifiers.push(sided(name, Side::Left));
        modifiers.push(sided(name, Side::Right));
    }
    combo(modifiers, None)
}

fn key_cap_sheet() -> El {
    let examples = [
        ("Left Win+Left Ctrl", Some(hold())),
        ("Ctrl+Alt+Space", Some(ctrl_alt_space())),
        (
            "Right Ctrl",
            Some(combo(vec![sided(ModifierName::Ctrl, Side::Right)], None)),
        ),
        (
            "Ctrl+Shift+F5, Right",
            Some(combo(
                vec![plain(ModifierName::Ctrl), plain(ModifierName::Shift)],
                key("Right", "Right Arrow"),
            )),
        ),
        ("Not set", None),
    ];
    let mut sheet = col().w_full().gap(10.0);
    for (index, (words, keys)) in examples.into_iter().enumerate() {
        sheet = sheet.child(line(
            words,
            row()
                .gap(24.0)
                .center_y()
                .child(key_caps(
                    format!("sheet/regular-{index}"),
                    keys.as_ref(),
                    CapSize::Regular,
                ))
                .child(key_caps(
                    format!("sheet/small-{index}"),
                    keys.as_ref(),
                    CapSize::Small,
                )),
        ));
    }
    sheet
}

fn idle(keys: Option<KeyCombo>) -> Recorder {
    Recorder::Idle {
        keys,
        refusal: None,
    }
}

fn clear(title: &str) -> RecorderClear {
    RecorderClear::Clear {
        name: format!("Clear {title} shortcut"),
    }
}

fn undo(visible: bool) -> RecorderClear {
    RecorderClear::Undo {
        name: "Use Left Win+Left Ctrl for Hold to Talk".into(),
        visible,
    }
}

fn recorder(
    key: &str,
    title: &str,
    value: Recorder,
    refusal: Option<&str>,
    clear: RecorderClear,
) -> El {
    recorder_row(
        format!("sheet/{key}"),
        title,
        &value,
        refusal,
        clear,
        |_: &mut State, _| {},
        |_: &mut State, _| {},
    )
}

fn recorders() -> El {
    card(
        "sheet/recorders",
        Inset::Words,
        [
            recorder(
                "default",
                "Hold to Talk, default",
                idle(Some(hold())),
                None,
                undo(false),
            ),
            recorder(
                "changed",
                "Hold to Talk, changed",
                idle(Some(ctrl_alt_space())),
                None,
                undo(true),
            ),
            recorder(
                "unset",
                "Tap to Toggle, unset",
                idle(None),
                None,
                clear("Tap to Toggle"),
            ),
            recorder(
                "listening",
                "Tap to Toggle, listening",
                Recorder::Listening,
                None,
                clear("Tap to Toggle"),
            ),
            recorder(
                "five",
                "Paste Again, five caps",
                idle(Some(five())),
                Some("Hold to Talk already uses these keys."),
                clear("Paste Again"),
            ),
            recorder(
                "eight",
                "Paste Again, eight caps",
                idle(Some(eight())),
                None,
                clear("Paste Again"),
            ),
        ],
    )
}

fn chips() -> El {
    col()
        .w_full()
        .padding(14.0)
        .gap(12.0)
        .radius(theme::metrics::CARD_RADIUS)
        .fill(theme::card())
        .child(line(
            "Chips",
            row()
                .gap(4.0)
                .child(chip("sheet/notes", "Notes"))
                .child(chip("sheet/terminal", "Terminal"))
                .child(
                    chip(
                        "sheet/long",
                        "Microsoft Visual Studio Code Insiders Edition",
                    )
                    .max_w(160.0),
                ),
        ))
        .child(line(
            "Removable",
            row()
                .gap(4.0)
                .child(removable_chip(
                    "sheet/remove-notes",
                    "Notes",
                    "Remove Notes",
                    |_: &mut State, _| {},
                ))
                .child(removable_chip(
                    "sheet/remove-terminal",
                    "Terminal",
                    "Remove Terminal",
                    |_: &mut State, _| {},
                )),
        ))
}

/// The dictionary's strengths, as its screen labels them.
const STRENGTHS: [(&str, &str); 8] = [
    ("\u{d7}0.5", "Strength 0.5"),
    ("\u{d7}1", "Strength 1"),
    ("\u{d7}1.41", "Strength 1.41"),
    ("\u{d7}2", "Strength 2"),
    ("\u{d7}2.83", "Strength 2.83"),
    ("\u{d7}4", "Strength 4"),
    ("\u{d7}5.66", "Strength 5.66"),
    ("\u{d7}8", "Strength 8"),
];

fn presets() -> El {
    let picker = |key: &str, chosen, enabled| {
        preset_picker(
            format!("sheet/{key}"),
            &STRENGTHS,
            chosen,
            enabled,
            |_: &mut State, _, _| {},
        )
    };
    col()
        .w_full()
        .padding(14.0)
        .gap(12.0)
        .radius(theme::metrics::CARD_RADIUS)
        .fill(theme::card())
        .child(line("\u{d7}1 chosen", picker("one", 1, true)))
        .child(line("\u{d7}5.66 chosen", picker("many", 6, true)))
        .child(line("Disabled", picker("disabled", 1, false)))
}

/// The dialog over a page, as the Run Log shows it.
fn dialog_sheet() -> El {
    let behind = col()
        .w_full()
        .h_full()
        .padding(28.0)
        .gap(22.0)
        .fill(theme::screen())
        .child(
            text("Run Log")
                .font(theme::text::SCREEN_TITLE)
                .color(theme::ink()),
        )
        .child(
            col()
                .w_full()
                .h(180.0)
                .radius(theme::metrics::CARD_RADIUS)
                .fill(theme::card()),
        );
    col().w_full().h_full().child(behind).child(dialog(
        "sheet/dialog",
        "Clear the Run Log?",
        "Every dictation and its audio are deleted from this PC. This can\u{2019}t be undone.",
        vec![
            Button::quiet("sheet/dialog/cancel", "Cancel")
                .size(ButtonSize::Regular)
                .build(|_: &mut State, _| {}),
            Button::primary("sheet/dialog/clear", "Clear All").build(|_: &mut State, _| {}),
        ],
        |_: &mut State, _| {},
    ))
}
