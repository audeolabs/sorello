//! S6, W13, W14: the binding types are plain values with the defaults the rulings give.

use sorello_core::bindings::{
    Bindings, KeyCode, ModifierChord, ModifierKey, ModifierKeys, Modifiers, ShortcutAction,
    ShortcutBinding,
};

/// W13: Hold to Talk is Left Ctrl and Left Windows held together; the others are unset.
#[test]
fn a_new_installation_binds_hold_to_talk_to_left_ctrl_and_left_windows() {
    let bindings = Bindings::new();
    assert_eq!(Bindings::default(), bindings);
    let expected = ModifierKeys::EMPTY
        .with(ModifierKey::LeftCtrl)
        .with(ModifierKey::LeftWindows);
    assert_eq!(
        bindings.binding(ShortcutAction::HoldToTalk),
        Some(ShortcutBinding::Modifiers(
            ModifierChord::new(expected).expect("not empty")
        ))
    );
    assert_eq!(bindings.binding(ShortcutAction::TapToToggle), None);
    assert_eq!(bindings.binding(ShortcutAction::PasteAgain), None);
}

/// W14: a key is its scan code with the extended bit.
#[test]
fn a_key_code_keeps_its_scan_code_and_extended_bit() {
    assert_eq!(KeyCode::ESCAPE.get(), 0x0001);
    assert!(!KeyCode::new(0x001D).is_extended(), "Left Ctrl");
    assert!(KeyCode::new(0xE01D).is_extended(), "Right Ctrl");
}

/// S6: sides are told apart, and can be forgotten.
#[test]
fn modifier_keys_tell_sides_apart_and_can_forget_them() {
    let keys: ModifierKeys = [ModifierKey::RightAlt, ModifierKey::LeftShift]
        .into_iter()
        .collect();
    assert!(keys.contains(ModifierKey::RightAlt) && !keys.contains(ModifierKey::LeftAlt));
    assert_eq!(
        keys.iter().collect::<Vec<_>>(),
        vec![ModifierKey::LeftShift, ModifierKey::RightAlt]
    );
    assert_eq!(keys.sideless(), Modifiers::ALT.union(Modifiers::SHIFT));
    assert!(
        keys.without(ModifierKey::RightAlt)
            .without(ModifierKey::LeftShift)
            .is_empty()
    );
    assert!(
        Modifiers::CTRL
            .union(Modifiers::WINDOWS)
            .contains(Modifiers::WINDOWS)
    );
    assert!(!Modifiers::NONE.contains(Modifiers::CTRL) && Modifiers::NONE.is_empty());
}

/// A binding of modifiers alone cannot be empty.
#[test]
fn a_chord_is_never_empty() {
    assert_eq!(ModifierChord::new(ModifierKeys::EMPTY), None);
    let one = ModifierKeys::EMPTY.with(ModifierKey::RightCtrl);
    assert_eq!(ModifierChord::new(one).map(ModifierChord::keys), Some(one));
}

/// W14: only a make code (non-zero low byte) with no prefix or the `0xE0` prefix names a key. Korean keyboards'
/// Hangul and Hanja keys send make codes `0xF2` and `0xF1`, so the low byte may be anything but zero.
#[test]
fn only_a_make_code_with_no_prefix_or_the_e0_prefix_names_a_key() {
    for code in [0x0001, 0x001D, 0x00F2, 0xE01D, 0xE05B, 0xE0FF] {
        assert!(KeyCode::new(code).is_valid(), "{code:#06x}");
    }
    for code in [0x0000, 0xE000, 0x0100, 0x021D, 0xE11D, 0xF01D, 0xFFFF] {
        assert!(!KeyCode::new(code).is_valid(), "{code:#06x}");
    }
    assert!(KeyCode::ESCAPE.is_valid());
}

/// W14: the extended bit is exactly the `0xE0` prefix, not any code with those bits set.
#[test]
fn only_the_e0_prefix_is_extended() {
    assert!(KeyCode::new(0xE01D).is_extended());
    for code in [0x001D, 0xF01D, 0xFFFF, 0xE11D, 0x6000] {
        assert!(!KeyCode::new(code).is_extended(), "{code:#06x}");
    }
}
