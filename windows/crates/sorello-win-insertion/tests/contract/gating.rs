//! Steps 2, 4 and 6: may anything be posted, and is it still the same target.

use sorello_core::ClipboardReason::{
    ModifiersStillDown, ScreenLocked, TargetChanged, TargetElevated,
};
use sorello_win_insertion::gate::{
    Elevation, FieldCheck, Foreground, FrontWindow, Gate, HeldModifiers, PostCheck, WindowId,
    blocking_reason, post_check,
};

const WINDOW: Foreground = Foreground {
    window: WindowId(7),
    pid: 100,
};

fn gate(session_available: bool, elevation: Elevation, held: HeldModifiers) -> Gate {
    Gate {
        session_available,
        front: Some(FrontWindow {
            foreground: WINDOW,
            elevation,
        }),
        held,
    }
}

fn ctrl() -> HeldModifiers {
    HeldModifiers {
        ctrl: true,
        ..HeldModifiers::default()
    }
}

#[test]
fn each_guarded_modifier_counts_alone() {
    let one = [
        HeldModifiers {
            ctrl: true,
            ..Default::default()
        },
        HeldModifiers {
            alt: true,
            ..Default::default()
        },
        HeldModifiers {
            shift: true,
            ..Default::default()
        },
        HeldModifiers {
            win: true,
            ..Default::default()
        },
    ];
    for held in one {
        assert!(held.any(), "{held:?}");
    }
    assert!(!HeldModifiers::default().any());
}

#[test]
fn only_a_level_known_to_be_not_above_ours_allows_keys() {
    assert!(Elevation::NotElevated.allows_injection());
    assert!(!Elevation::Elevated.allows_injection());
    assert!(!Elevation::Unknown.allows_injection());
}

#[test]
fn nothing_blocks_an_available_session_with_an_ordinary_window_and_keys_up() {
    assert_eq!(
        blocking_reason(
            &gate(true, Elevation::NotElevated, HeldModifiers::default()),
            true
        ),
        None
    );
}

#[test]
fn the_session_comes_first_then_elevation_then_modifiers() {
    assert_eq!(
        blocking_reason(&gate(false, Elevation::Elevated, ctrl()), true),
        Some(ScreenLocked)
    );
    assert_eq!(
        blocking_reason(&gate(true, Elevation::Elevated, ctrl()), true),
        Some(TargetElevated)
    );
    assert_eq!(
        blocking_reason(&gate(true, Elevation::Unknown, ctrl()), true),
        Some(TargetElevated)
    );
    assert_eq!(
        blocking_reason(&gate(true, Elevation::NotElevated, ctrl()), true),
        Some(ModifiersStillDown)
    );
}

#[test]
fn modifiers_are_ignored_when_not_checked() {
    assert_eq!(
        blocking_reason(&gate(true, Elevation::NotElevated, ctrl()), false),
        None
    );
}

#[test]
fn no_window_in_front_is_not_a_blocking_reason_but_fails_the_post_check() {
    let none = Gate {
        session_available: true,
        front: None,
        held: HeldModifiers::default(),
    };
    assert_eq!(blocking_reason(&none, true), None);
    assert_eq!(
        post_check(Some(WINDOW), &none, FieldCheck::NotRead, true),
        PostCheck::Blocked(TargetChanged)
    );
    let now = gate(true, Elevation::NotElevated, HeldModifiers::default());
    assert_eq!(
        post_check(None, &now, FieldCheck::NotRead, true),
        PostCheck::Blocked(TargetChanged)
    );
}

#[test]
fn the_same_window_means_the_same_handle_and_the_same_process() {
    let now = gate(true, Elevation::NotElevated, HeldModifiers::default());
    assert_eq!(
        post_check(Some(WINDOW), &now, FieldCheck::NotRead, true),
        PostCheck::Post
    );
    let reused_handle = Foreground {
        window: WINDOW.window,
        pid: 101,
    };
    assert_eq!(
        post_check(Some(reused_handle), &now, FieldCheck::NotRead, true),
        PostCheck::Blocked(TargetChanged)
    );
    let other_window_same_app = Foreground {
        window: WindowId(8),
        pid: WINDOW.pid,
    };
    assert_eq!(
        post_check(Some(other_window_same_app), &now, FieldCheck::NotRead, true),
        PostCheck::Blocked(TargetChanged)
    );
}

#[test]
fn a_changed_field_blocks_and_an_unread_one_does_not() {
    let now = gate(true, Elevation::NotElevated, HeldModifiers::default());
    assert_eq!(
        post_check(Some(WINDOW), &now, FieldCheck::Same, true),
        PostCheck::Post
    );
    assert_eq!(
        post_check(Some(WINDOW), &now, FieldCheck::NotRead, true),
        PostCheck::Post
    );
    assert_eq!(
        post_check(Some(WINDOW), &now, FieldCheck::Changed, true),
        PostCheck::Blocked(TargetChanged)
    );
}

#[test]
fn the_post_check_applies_the_blocking_reasons_first() {
    let locked = gate(false, Elevation::NotElevated, HeldModifiers::default());
    assert_eq!(
        post_check(Some(WINDOW), &locked, FieldCheck::Changed, true),
        PostCheck::Blocked(ScreenLocked)
    );
    let elevated = gate(true, Elevation::Elevated, HeldModifiers::default());
    assert_eq!(
        post_check(Some(WINDOW), &elevated, FieldCheck::Same, true),
        PostCheck::Blocked(TargetElevated)
    );
    let held = gate(true, Elevation::NotElevated, ctrl());
    assert_eq!(
        post_check(Some(WINDOW), &held, FieldCheck::Same, true),
        PostCheck::Blocked(ModifiersStillDown)
    );
    assert_eq!(
        post_check(Some(WINDOW), &held, FieldCheck::Same, false),
        PostCheck::Post
    );
}
