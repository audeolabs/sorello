//! Shortcuts as Windows writes them (ui.md, 4.3).

use sorello_ui::keys::{KeyCombo, KeyName, Modifier, ModifierName, Side};

fn either(name: ModifierName) -> Modifier {
    Modifier { name, side: None }
}

#[test]
fn modifiers_come_in_windows_order_then_the_key() {
    let space = KeyName {
        label: "Space".into(),
        spoken: "Space".into(),
    };
    let combo = KeyCombo::new(
        vec![
            either(ModifierName::Alt),
            either(ModifierName::Ctrl),
            either(ModifierName::Alt),
        ],
        Some(space),
    )
    .expect("not empty");
    assert_eq!(combo.inline_label(), "Ctrl+Alt+Space");
    assert_eq!(combo.spoken_label(), "Control Alt Space");
    let caps: Vec<String> = combo.caps().into_iter().map(|c| c.label).collect();
    assert_eq!(caps, ["Ctrl", "Alt", "Space"]);
}

#[test]
fn sided_modifiers_say_their_side() {
    let right_ctrl = KeyCombo::new(
        vec![Modifier {
            name: ModifierName::Ctrl,
            side: Some(Side::Right),
        }],
        None,
    )
    .expect("not empty");
    assert_eq!(right_ctrl.inline_label(), "Right Ctrl");
    assert_eq!(right_ctrl.spoken_label(), "Right Control");
    assert_eq!(right_ctrl.caps()[0].side, Some("right"));
    let hold = KeyCombo::new(
        vec![
            Modifier {
                name: ModifierName::Win,
                side: Some(Side::Left),
            },
            Modifier {
                name: ModifierName::Ctrl,
                side: Some(Side::Left),
            },
        ],
        None,
    )
    .expect("not empty");
    assert_eq!(hold.inline_label(), "Left Win+Left Ctrl");
    assert_eq!(hold.spoken_label(), "Left Windows Left Control");
}

#[test]
fn nothing_is_not_a_shortcut() {
    assert!(KeyCombo::new(Vec::new(), None).is_none());
}
