//! Which bindings may be saved (Mac: ShortcutSupportTests, plus Windows' reserved combinations).

mod support;

use sorello_core::bindings::{
    Bindings, KeyCode, ModifierChord, ModifierKey, ModifierKeys, Modifiers, ShortcutAction,
    ShortcutBinding,
};
use sorello_win_shortcuts::{
    BindingProblem, SystemShortcut, ValidBindings, binding_problem, types_or_edits,
};
use support::*;

use BindingProblem::*;

const LOCK_KEY: Option<KeyCode> = Some(KeyCode::new(L));
const DELETE: u16 = 0xE053;
const KEYPAD_DELETE: u16 = 0x0053;
const F5: u16 = 0x003F;
const F13: u16 = 0x0064;

fn combo(code: u16, modifiers: Modifiers) -> ShortcutBinding {
    ShortcutBinding::Key {
        key: key(code),
        modifiers,
    }
}

fn problem(binding: ShortcutBinding) -> Option<BindingProblem> {
    binding_problem(binding, ShortcutAction::TapToToggle, &NONE, LOCK_KEY)
}

#[test]
fn escape_is_refused_with_or_without_modifiers() {
    assert_eq!(problem(combo(ESC, Modifiers::NONE)), Some(Escape));
    assert_eq!(
        problem(combo(ESC, mods(&[Modifiers::CTRL, Modifiers::SHIFT]))),
        Some(Escape)
    );
}

#[test]
fn bare_typing_keys_are_refused_and_shift_alone_still_types() {
    for code in [
        A, T, V, L, SPACE, 0x0002, 0x000E, 0x000F, 0x001C, 0x0029, 0x0035, 0x0037, 0x004E, 0x0056,
    ] {
        assert_eq!(
            problem(combo(code, Modifiers::NONE)),
            Some(TypingKey),
            "{code:#06x}"
        );
        assert_eq!(
            problem(combo(code, Modifiers::SHIFT)),
            Some(TypingKey),
            "{code:#06x} with Shift"
        );
        assert_eq!(
            problem(combo(code, Modifiers::CTRL)),
            None,
            "{code:#06x} with Ctrl"
        );
        assert_eq!(
            problem(combo(code, mods(&[Modifiers::ALT, Modifiers::SHIFT]))),
            None,
            "{code:#06x} with Alt+Shift"
        );
    }
}

#[test]
fn the_navigation_and_editing_keys_type_or_edit() {
    for code in [
        0xE047, 0xE048, 0xE049, 0xE04B, 0xE04D, 0xE04F, 0xE050, 0xE051, 0xE052, DELETE, 0xE01C,
        0xE035,
    ] {
        assert!(types_or_edits(key(code)), "{code:#06x}");
    }
}

#[test]
fn keys_that_type_nothing_may_be_bound_alone() {
    for code in [F5, F13, F23, 0x003A, 0x0045, 0x0046, 0xE037, 0xE05D] {
        assert!(!types_or_edits(key(code)), "{code:#06x}");
        assert_eq!(problem(combo(code, Modifiers::NONE)), None, "{code:#06x}");
    }
}

#[test]
fn a_key_binding_on_a_modifier_key_is_refused() {
    for modifier in ModifierKey::ALL {
        assert_eq!(
            problem(combo(modifier_key_code(modifier).get(), Modifiers::CTRL)),
            Some(ModifierAsKey)
        );
    }
}

#[test]
fn windows_and_the_lock_key_is_reserved_whatever_else_is_held() {
    let reserved = Some(Reserved(SystemShortcut::LockWorkstation));
    assert_eq!(problem(combo(L, Modifiers::WINDOWS)), reserved);
    assert_eq!(
        problem(combo(L, mods(&[Modifiers::WINDOWS, Modifiers::SHIFT]))),
        reserved
    );
    assert_eq!(
        problem(combo(
            L,
            mods(&[Modifiers::WINDOWS, Modifiers::CTRL, Modifiers::ALT])
        )),
        reserved
    );
    assert_eq!(problem(combo(L, Modifiers::CTRL)), None);
}

#[test]
fn the_lock_key_follows_the_layout() {
    let azerty_l = Some(KeyCode::new(0x0026));
    let a_layout_where_l_moved = Some(KeyCode::new(0x0013));
    let windows_l = combo(L, Modifiers::WINDOWS);
    assert_eq!(
        binding_problem(windows_l, ShortcutAction::TapToToggle, &NONE, azerty_l),
        Some(Reserved(SystemShortcut::LockWorkstation))
    );
    assert_eq!(
        binding_problem(
            windows_l,
            ShortcutAction::TapToToggle,
            &NONE,
            a_layout_where_l_moved
        ),
        None
    );
    assert_eq!(
        binding_problem(windows_l, ShortcutAction::TapToToggle, &NONE, None),
        None
    );
}

#[test]
fn ctrl_alt_and_either_delete_is_reserved() {
    let reserved = Some(Reserved(SystemShortcut::SecureAttention));
    for delete in [DELETE, KEYPAD_DELETE] {
        assert_eq!(
            problem(combo(delete, mods(&[Modifiers::CTRL, Modifiers::ALT]))),
            reserved
        );
        assert_eq!(
            problem(combo(
                delete,
                mods(&[Modifiers::CTRL, Modifiers::ALT, Modifiers::SHIFT])
            )),
            reserved
        );
        assert_eq!(
            problem(combo(delete, mods(&[Modifiers::CTRL, Modifiers::SHIFT]))),
            None
        );
    }
}

#[test]
fn a_binding_another_action_has_is_refused_and_the_actions_own_is_not() {
    let right_alt =
        ShortcutBinding::Modifiers(ModifierChord::new(keys_of(&[ModifierKey::RightAlt])).unwrap());
    let bindings = with(
        Bindings::default(),
        ShortcutAction::TapToToggle,
        Some(right_alt),
    );
    let default = ShortcutBinding::HOLD_TO_TALK_DEFAULT;
    assert_eq!(
        binding_problem(default, ShortcutAction::TapToToggle, &bindings, LOCK_KEY),
        Some(UsedBy(ShortcutAction::HoldToTalk))
    );
    assert_eq!(
        binding_problem(default, ShortcutAction::PasteAgain, &bindings, LOCK_KEY),
        Some(UsedBy(ShortcutAction::HoldToTalk))
    );
    assert_eq!(
        binding_problem(default, ShortcutAction::HoldToTalk, &bindings, LOCK_KEY),
        None
    );
    assert_eq!(
        binding_problem(right_alt, ShortcutAction::TapToToggle, &bindings, LOCK_KEY),
        None
    );
    let left_alt =
        ShortcutBinding::Modifiers(ModifierChord::new(keys_of(&[ModifierKey::LeftAlt])).unwrap());
    assert_eq!(
        binding_problem(left_alt, ShortcutAction::PasteAgain, &bindings, LOCK_KEY),
        None
    );
}

#[test]
fn a_modifier_only_binding_cannot_be_empty() {
    assert_eq!(ModifierChord::new(ModifierKeys::EMPTY), None);
}

#[test]
fn a_key_code_no_keyboard_produces_is_refused() {
    for code in [0x0000, 0xE000, 0x021D, 0x022A, 0xE11D, 0x1D1D, 0xFF01] {
        assert_eq!(
            problem(combo(code, Modifiers::CTRL)),
            Some(UnknownKey),
            "{code:#06x}"
        );
    }
    for code in [0x0001 + 0x3F, 0xE05D, 0x00F2, 0x006E] {
        assert_ne!(
            problem(combo(code, Modifiers::CTRL)),
            Some(UnknownKey),
            "{code:#06x}"
        );
    }
}

mod a_whole_set {
    use super::*;

    fn chord(keys: &[ModifierKey]) -> ShortcutBinding {
        ShortcutBinding::Modifiers(ModifierChord::new(keys_of(keys)).unwrap())
    }

    fn set(
        hold: Option<ShortcutBinding>,
        toggle: Option<ShortcutBinding>,
        paste: Option<ShortcutBinding>,
    ) -> Bindings {
        Bindings {
            hold_to_talk: hold,
            tap_to_toggle: toggle,
            paste_again: paste,
        }
    }

    #[test]
    fn a_valid_set_is_accepted_as_it_is() {
        let bindings = set(
            Some(ShortcutBinding::HOLD_TO_TALK_DEFAULT),
            Some(combo(F13, Modifiers::NONE)),
            Some(combo(V, mods(&[Modifiers::CTRL, Modifiers::SHIFT]))),
        );
        let valid = ValidBindings::new(bindings, LOCK_KEY).expect("valid");
        assert_eq!(valid.get(), bindings);
        assert_eq!(ValidBindings::default().get(), Bindings::default());
        assert_eq!(
            ValidBindings::new(NONE, LOCK_KEY).map(|v| v.get()),
            Ok(NONE)
        );
    }

    #[test]
    fn each_refused_action_names_its_own_problem() {
        let bindings = set(
            Some(combo(ESC, Modifiers::NONE)),
            Some(combo(A, Modifiers::NONE)),
            Some(combo(L, Modifiers::WINDOWS)),
        );
        let invalid = ValidBindings::new(bindings, LOCK_KEY).expect_err("invalid");
        assert_eq!(invalid.problem(ShortcutAction::HoldToTalk), Some(Escape));
        assert_eq!(
            invalid.problem(ShortcutAction::TapToToggle),
            Some(TypingKey)
        );
        assert_eq!(
            invalid.problem(ShortcutAction::PasteAgain),
            Some(Reserved(SystemShortcut::LockWorkstation))
        );
    }

    #[test]
    fn a_set_invalid_only_because_two_actions_share_a_binding_is_refused() {
        let shared = combo(F13, Modifiers::CTRL);
        assert_eq!(problem(shared), None, "each binding alone is allowed");
        let bindings = set(Some(shared), None, Some(shared));
        let invalid = ValidBindings::new(bindings, LOCK_KEY).expect_err("shared");
        assert_eq!(
            invalid.problem(ShortcutAction::HoldToTalk),
            Some(UsedBy(ShortcutAction::PasteAgain))
        );
        assert_eq!(invalid.problem(ShortcutAction::TapToToggle), None);
        assert_eq!(
            invalid.problem(ShortcutAction::PasteAgain),
            Some(UsedBy(ShortcutAction::HoldToTalk))
        );
    }

    #[test]
    fn the_fallback_puts_each_refused_action_on_its_default() {
        let bindings = set(
            Some(combo(ESC, Modifiers::NONE)),
            Some(combo(F13, Modifiers::NONE)),
            Some(combo(SPACE, Modifiers::NONE)),
        );
        let invalid = ValidBindings::new(bindings, LOCK_KEY).expect_err("invalid");
        assert_eq!(
            invalid.fallback().get(),
            set(
                Some(ShortcutBinding::HOLD_TO_TALK_DEFAULT),
                Some(combo(F13, Modifiers::NONE)),
                None
            ),
            "Hold to Talk on its default, Tap to Toggle kept, Paste Again unset"
        );
    }

    #[test]
    fn a_default_that_would_clash_with_a_kept_binding_is_left_unset() {
        let bindings = set(
            Some(combo(ESC, Modifiers::NONE)),
            Some(ShortcutBinding::HOLD_TO_TALK_DEFAULT),
            None,
        );
        let invalid = ValidBindings::new(bindings, LOCK_KEY).expect_err("invalid");
        assert_eq!(invalid.problem(ShortcutAction::TapToToggle), None);
        let fallback = invalid.fallback().get();
        assert_eq!(
            fallback,
            set(None, Some(ShortcutBinding::HOLD_TO_TALK_DEFAULT), None)
        );
        assert!(ValidBindings::new(fallback, LOCK_KEY).is_ok());
    }

    #[test]
    fn shared_bindings_both_fall_back() {
        let shared = chord(&[ModifierKey::RightCtrl]);
        let invalid = ValidBindings::new(set(None, Some(shared), Some(shared)), LOCK_KEY)
            .expect_err("shared");
        assert_eq!(
            invalid.fallback().get(),
            set(None, None, None),
            "neither keeps the binding the other also had; neither has a default"
        );
    }
}
