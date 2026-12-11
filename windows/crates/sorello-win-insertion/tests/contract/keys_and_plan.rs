//! Step 3's classification, and the keys posted.

use sorello_core::ClipboardReason::{ScreenLocked, TargetElevated};
use sorello_core::Composed;
use sorello_win_insertion::keys::{
    Stroke, VK_CONTROL, VK_RETURN, VK_V, paste_strokes, releases_after, return_strokes, scan_or,
};
use sorello_win_insertion::{Plan, plan};

fn composed(text: &str, press_enter: bool) -> Composed {
    Composed {
        text: text.into(),
        press_enter,
    }
}

#[test]
fn nothing_to_insert_on_either_route() {
    assert_eq!(plan(None, &composed("", false)), Plan::NothingToInsert);
    assert_eq!(
        plan(Some(ScreenLocked), &composed("", false)),
        Plan::NothingToInsert
    );
}

#[test]
fn the_clipboard_route_leaves_text_and_refuses_a_lone_enter() {
    assert_eq!(
        plan(Some(TargetElevated), &composed("Hello", false)),
        Plan::LeaveOnClipboard(TargetElevated)
    );
    assert_eq!(
        plan(Some(TargetElevated), &composed("Hello", true)),
        Plan::LeaveOnClipboard(TargetElevated)
    );
    assert_eq!(
        plan(Some(ScreenLocked), &composed("", true)),
        Plan::CommandNotPosted
    );
}

#[test]
fn the_cursor_route_pastes_or_presses_enter_alone() {
    assert_eq!(
        plan(None, &composed("Hello", false)),
        Plan::Paste { press_enter: false }
    );
    assert_eq!(
        plan(None, &composed("Hello", true)),
        Plan::Paste { press_enter: true }
    );
    assert_eq!(plan(None, &composed("", true)), Plan::ReturnAlone);
}

#[test]
fn the_layouts_scan_code_is_used_unless_it_gives_none() {
    assert_eq!(scan_or(0x2F, 0x99), 0x2F);
    assert_eq!(scan_or(0, 0x2F), 0x2F);
    assert_eq!(scan_or(0x1_0000, 0x2F), 0x2F);
}

#[test]
fn paste_is_ctrl_down_v_down_v_up_ctrl_up() {
    let strokes = paste_strokes(0x1D, 0x2F);
    assert_eq!(
        strokes,
        [
            Stroke {
                vk: VK_CONTROL,
                scan: 0x1D,
                up: false
            },
            Stroke {
                vk: VK_V,
                scan: 0x2F,
                up: false
            },
            Stroke {
                vk: VK_V,
                scan: 0x2F,
                up: true
            },
            Stroke {
                vk: VK_CONTROL,
                scan: 0x1D,
                up: true
            },
        ]
    );
    assert_eq!((VK_CONTROL, VK_V, VK_RETURN), (0x11, 0x56, 0x0D));
}

#[test]
fn enter_is_down_then_up() {
    assert_eq!(
        return_strokes(0x1C),
        [
            Stroke {
                vk: VK_RETURN,
                scan: 0x1C,
                up: false
            },
            Stroke {
                vk: VK_RETURN,
                scan: 0x1C,
                up: true
            }
        ]
    );
}

#[test]
fn a_partly_taken_post_releases_what_it_left_down() {
    let paste = paste_strokes(0x1D, 0x2F);
    let up = |stroke: Stroke| Stroke { up: true, ..stroke };
    assert_eq!(releases_after(&paste, 0), vec![]);
    assert_eq!(releases_after(&paste, 1), vec![up(paste[0])]);
    assert_eq!(releases_after(&paste, 2), vec![up(paste[1]), up(paste[0])]);
    assert_eq!(releases_after(&paste, 3), vec![up(paste[0])]);
    assert_eq!(releases_after(&paste, 4), vec![]);
    let enter = return_strokes(0x1C);
    assert_eq!(releases_after(&enter, 1), vec![enter[1]]);
}
