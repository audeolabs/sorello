//! The seven steps, end to end over fakes on a manual clock (the Mac's `PasteboardInserterTests`, carried over,
//! with the Windows additions: elevation, the same window, sequence numbers, a busy clipboard, partial posts).

use std::time::Duration;

use sorello_core::ClipboardReason::{
    self, ModifiersStillDown, ScreenLocked, TargetChanged, TargetElevated,
};
use sorello_core::{Composed, Destination, InsertionContext, InsertionFailure, InsertionOutcome};
use sorello_win_insertion::InsertionDiagnostic;
use sorello_win_insertion::clipboard::{CF_UNICODETEXT, NoSnapshot, SavedData};
use sorello_win_insertion::field::FrontProcesses;
use sorello_win_insertion::gate::{Elevation, Foreground, HeldModifiers, WindowId};
use sorello_win_insertion::keys::{Stroke, paste_strokes, return_strokes};

use sorello_win_insertion::Clock;

use crate::support::{Content, Event, FRONT, Hook, World, WorldState};

const INSERTED: InsertionOutcome = InsertionOutcome::Inserted;

fn paste() -> Vec<Stroke> {
    paste_strokes(0x1D, 0x2F).to_vec()
}

fn enter() -> Vec<Stroke> {
    return_strokes(0x1C).to_vec()
}

fn read_context() -> Destination {
    Destination::Cursor(InsertionContext {
        before: Some("ab".into()),
        after: Some("".into()),
    })
}

fn hook(change: impl FnMut(&mut WorldState) + Send + 'static) -> Option<Hook> {
    Some(Box::new(change))
}

fn ctrl() -> HeldModifiers {
    HeldModifiers {
        ctrl: true,
        ..HeldModifiers::default()
    }
}

#[test]
fn pastes_then_presses_enter_then_restores_in_order_and_on_time() {
    let world = World::new();
    assert_eq!(world.insert("Dictated words", true, true), INSERTED);
    assert_eq!(
        world.events(),
        vec![
            (0, Event::FieldRead),
            (0, Event::Composed(read_context())),
            (0, Event::Posted(paste())),
            (0, Event::Finished(INSERTED)),
            (80, Event::Posted(enter())),
            (1000, Event::Restored),
            (1000, Event::Released),
        ]
    );
    assert_eq!(world.state().raw.text().as_deref(), Some("Earlier clip"));
    assert_eq!(
        world.state().raw.registered,
        sorello_win_insertion::clipboard::EXCLUSION_FORMATS.map(String::from),
        "the restored clip is not listed twice in history (W8)"
    );
    assert!(world.recorded(InsertionDiagnostic::ReturnPosted));
    assert!(world.recorded(InsertionDiagnostic::ClipboardRestored { refused: 0 }));
    assert_eq!(
        world.state().confirms,
        vec![true, false],
        "selection before the paste, focus alone before Enter"
    );
    assert_eq!(world.state().tokens_out, 0, "the field is released");
}

#[test]
fn restores_shortly_after_the_app_reads_the_paste() {
    let world = World::new();
    world.state().reads_after = Some(Duration::from_millis(30));
    assert_eq!(world.insert("Dictated", false, true), INSERTED);
    assert_eq!(world.time_of(|event| *event == Event::Restored), Some(180));
    assert_eq!(world.state().raw.text().as_deref(), Some("Earlier clip"));
}

#[test]
fn restores_after_enter_when_the_app_read_early() {
    let world = World::new();
    world.state().reads_after = Some(Duration::from_millis(10));
    assert_eq!(world.insert("Dictated", true, true), INSERTED);
    assert_eq!(
        world.time_of(|event| *event == Event::Posted(enter())),
        Some(80)
    );
    assert_eq!(world.time_of(|event| *event == Event::Restored), Some(160));
}

#[test]
fn a_read_before_the_paste_does_not_shorten_the_restore_wait() {
    let world = World::new();
    {
        let mut state = world.state();
        state.manager_reads = true;
        state.reads_after = Some(Duration::from_millis(30));
    }
    assert_eq!(world.insert("Dictated", false, true), INSERTED);
    assert_eq!(world.time_of(|event| *event == Event::Restored), Some(1000));
}

#[test]
fn without_restoring_the_text_is_written_plainly_and_stays() {
    let world = World::new();
    assert_eq!(world.insert("Dictated", false, false), INSERTED);
    let state = world.state();
    assert_eq!(state.raw.text().as_deref(), Some("Dictated"));
    assert!(state.raw.registered.is_empty());
    assert!(
        !state
            .events
            .iter()
            .any(|(_, event)| *event == Event::Restored)
    );
}

#[test]
fn pastes_with_the_scan_codes_the_layout_gives() {
    let world = World::new();
    world.state().scan = 0x99;
    world.insert("Dictated", true, false);
    assert_eq!(
        world.posts(),
        vec![
            paste_strokes(0x99, 0x99).to_vec(),
            return_strokes(0x99).to_vec()
        ]
    );
}

#[test]
fn waits_for_modifiers_to_come_up() {
    let world = World::new();
    {
        let mut state = world.state();
        state.held = HeldModifiers {
            win: true,
            ..HeldModifiers::default()
        };
        state.held_until = Some(state.clock.at(300));
    }
    assert_eq!(world.insert("Dictated", false, false), INSERTED);
    assert_eq!(
        world.time_of(|event| matches!(event, Event::Posted(_))),
        Some(300)
    );
}

#[test]
fn gives_up_on_modifiers_after_one_second() {
    let world = World::new();
    world.state().held = ctrl();
    let outcome = world.insert("Dictated", false, true);
    assert_eq!(
        outcome,
        InsertionOutcome::LeftOnClipboard(ModifiersStillDown)
    );
    assert_eq!(
        world.events(),
        vec![
            (
                1000,
                Event::Composed(Destination::Clipboard(ModifiersStillDown))
            ),
            (1000, Event::Finished(outcome))
        ]
    );
}

/// Each reason the text can only go to the clipboard at step 2.
fn blockers() -> Vec<(ClipboardReason, Hook)> {
    vec![
        (
            ScreenLocked,
            Box::new(|state: &mut WorldState| state.session_available = false),
        ),
        (
            TargetElevated,
            Box::new(|state: &mut WorldState| state.elevation = Elevation::Elevated),
        ),
        (
            TargetElevated,
            Box::new(|state: &mut WorldState| state.elevation = Elevation::Unknown),
        ),
        (
            ModifiersStillDown,
            Box::new(|state: &mut WorldState| state.held = ctrl()),
        ),
    ]
}

#[test]
fn the_clipboard_route_composes_once_with_the_reason_reads_no_field_and_posts_nothing() {
    for (reason, mut block) in blockers() {
        let world = World::new();
        block(&mut world.state());
        assert_eq!(
            world.insert("Dictated", true, true),
            InsertionOutcome::LeftOnClipboard(reason)
        );
        let state = world.state();
        assert_eq!(state.reads, 0, "{reason:?}");
        assert!(state.events.contains(&(
            state.clock.ms(state.clock.now()),
            Event::Composed(Destination::Clipboard(reason))
        )));
        assert!(
            !state
                .events
                .iter()
                .any(|(_, event)| matches!(event, Event::Posted(_))),
            "{reason:?}"
        );
        assert_eq!(
            state.raw.text().as_deref(),
            Some("Dictated"),
            "written plainly"
        );
        assert!(state.raw.registered.is_empty());
    }
}

#[test]
fn a_lone_enter_on_the_clipboard_route_is_not_posted_and_writes_nothing() {
    for (reason, mut block) in blockers() {
        let world = World::new();
        block(&mut world.state());
        let sequence = world.state().raw.sequence;
        let outcome = world.insert("", true, true);
        assert_eq!(
            outcome,
            InsertionOutcome::Failed(InsertionFailure::CommandNotPosted),
            "{reason:?}"
        );
        assert_eq!(world.state().raw.sequence, sequence);
        assert!(world.posts().is_empty());
    }
}

#[test]
fn the_session_is_checked_before_elevation_and_elevation_before_modifiers() {
    let world = World::new();
    {
        let mut state = world.state();
        state.session_available = false;
        state.elevation = Elevation::Elevated;
    }
    assert_eq!(
        world.insert("Dictated", false, true),
        InsertionOutcome::LeftOnClipboard(ScreenLocked)
    );
    let world = World::new();
    {
        let mut state = world.state();
        state.elevation = Elevation::Elevated;
        state.held = ctrl();
    }
    assert_eq!(
        world.insert("Dictated", false, true),
        InsertionOutcome::LeftOnClipboard(TargetElevated)
    );
}

#[test]
fn nothing_to_insert_touches_nothing() {
    let world = World::new();
    let sequence = world.state().raw.sequence;
    assert_eq!(
        world.insert("", false, true),
        InsertionOutcome::NothingToInsert
    );
    assert_eq!(world.state().raw.sequence, sequence);
    assert!(world.posts().is_empty());
}

#[test]
fn an_unreadable_field_still_gets_the_paste() {
    let world = World::new();
    world.state().field = None;
    assert_eq!(world.insert("Dictated", false, true), INSERTED);
    assert!(world.kinds().contains(&Event::Composed(Destination::Cursor(
        InsertionContext::default()
    ))));
    assert!(world.state().confirms.is_empty(), "nothing to confirm");
}

#[test]
fn an_unreadable_field_still_needs_the_same_window() {
    let world = World::new();
    world.state().field = None;
    let moved = hook(|state| {
        state.foreground = Some(Foreground {
            window: WindowId(0x20),
            pid: 43,
        })
    });
    let outcome = world.insert_with(
        Composed {
            text: "Dictated".into(),
            press_enter: false,
        },
        true,
        moved,
    );
    assert_eq!(outcome, InsertionOutcome::LeftOnClipboard(TargetChanged));
    assert!(world.posts().is_empty());
    assert_eq!(
        world.state().raw.text().as_deref(),
        Some("Dictated"),
        "kept for the user, plainly"
    );
    assert!(world.state().raw.registered.is_empty());
}

#[test]
fn no_window_in_front_reads_no_field_and_leaves_the_text_as_target_changed() {
    let world = World::new();
    world.state().foreground = None;
    assert_eq!(
        world.insert("Dictated", false, true),
        InsertionOutcome::LeftOnClipboard(TargetChanged)
    );
    assert_eq!(world.state().reads, 0);
    assert!(world.kinds().contains(&Event::Composed(Destination::Cursor(
        InsertionContext::default()
    ))));
}

/// Each change that can happen while the text is composed, and the reason it is left on the clipboard.
fn changes() -> Vec<(ClipboardReason, Hook)> {
    vec![
        (
            TargetChanged,
            Box::new(|state: &mut WorldState| {
                state.foreground = Some(Foreground {
                    window: WindowId(0x20),
                    pid: FRONT.pid,
                });
            }),
        ),
        (
            TargetChanged,
            Box::new(|state: &mut WorldState| {
                state.foreground = Some(Foreground {
                    window: FRONT.window,
                    pid: 99,
                });
            }),
        ),
        (
            TargetChanged,
            Box::new(|state: &mut WorldState| state.foreground = None),
        ),
        (
            TargetChanged,
            Box::new(|state: &mut WorldState| state.field.as_mut().unwrap().focused = false),
        ),
        (
            TargetChanged,
            Box::new(|state: &mut WorldState| state.field.as_mut().unwrap().same_selection = false),
        ),
        (
            ScreenLocked,
            Box::new(|state: &mut WorldState| state.session_available = false),
        ),
        (
            TargetElevated,
            Box::new(|state: &mut WorldState| state.elevation = Elevation::Unknown),
        ),
        (
            ModifiersStillDown,
            Box::new(|state: &mut WorldState| state.held = ctrl()),
        ),
    ]
}

#[test]
fn a_change_while_composing_leaves_the_text_on_the_clipboard() {
    for (reason, change) in changes() {
        let world = World::new();
        let outcome = world.insert_with(
            Composed {
                text: "Dictated".into(),
                press_enter: true,
            },
            true,
            Some(change),
        );
        assert_eq!(outcome, InsertionOutcome::LeftOnClipboard(reason));
        assert!(world.posts().is_empty(), "{reason:?}");
        let state = world.state();
        assert_eq!(state.raw.text().as_deref(), Some("Dictated"), "{reason:?}");
        assert!(
            state.raw.registered.is_empty(),
            "{reason:?}: written again plainly"
        );
        assert!(!state.raw.has_delayed_text());
    }
}

#[test]
fn a_change_while_composing_blocks_a_lone_enter() {
    for (reason, change) in changes() {
        let world = World::new();
        let sequence = world.state().raw.sequence;
        let outcome = world.insert_with(
            Composed {
                text: String::new(),
                press_enter: true,
            },
            true,
            Some(change),
        );
        assert_eq!(
            outcome,
            InsertionOutcome::Failed(InsertionFailure::CommandNotPosted),
            "{reason:?}"
        );
        assert!(world.posts().is_empty());
        assert_eq!(
            world.state().raw.sequence,
            sequence,
            "the clipboard is not touched"
        );
    }
}

#[test]
fn a_lone_enter_is_posted_at_once_and_leaves_the_clipboard() {
    let world = World::new();
    let sequence = world.state().raw.sequence;
    assert_eq!(world.insert("", true, true), INSERTED);
    assert_eq!(world.posts(), vec![enter()]);
    assert_eq!(
        world.time_of(|event| *event == Event::Posted(enter())),
        Some(0)
    );
    assert_eq!(world.state().raw.sequence, sequence);
    assert_eq!(world.state().confirms, vec![true]);
}

#[test]
fn a_lone_enter_the_system_does_not_take_is_a_failure() {
    let world = World::new();
    world.state().accept = Some(0);
    assert_eq!(
        world.insert("", true, true),
        InsertionOutcome::Failed(InsertionFailure::CommandNotPosted)
    );
}

#[test]
fn enter_is_skipped_when_the_target_changes_after_the_paste() {
    for (reason, change) in changes() {
        let world = World::new();
        world.state().on_paste = Some(change);
        assert_eq!(world.insert("Dictated", true, true), INSERTED, "{reason:?}");
        let posts = world.posts();
        let expected = if reason == TargetChanged
            && world
                .state()
                .field
                .as_ref()
                .is_some_and(|f| !f.same_selection)
        {
            // Only focus is checked before Enter: the paste moved the selection.
            vec![paste(), enter()]
        } else {
            vec![paste()]
        };
        assert_eq!(posts, expected, "{reason:?}");
        if expected.len() == 1 {
            assert!(
                world.recorded(InsertionDiagnostic::ReturnSkipped),
                "{reason:?}"
            );
        }
    }
}

#[test]
fn a_clipboard_that_refuses_the_text_posts_nothing() {
    let world = World::new();
    world.state().raw.refuse = Some(CF_UNICODETEXT);
    let outcome = world.insert("Dictated", true, true);
    assert_eq!(
        outcome,
        InsertionOutcome::Failed(InsertionFailure::ClipboardUnavailable)
    );
    assert!(world.posts().is_empty());
}

#[test]
fn a_busy_clipboard_past_300_ms_posts_nothing() {
    let world = World::new();
    world.state().raw.held_by_other = true;
    let outcome = world.insert("Dictated", true, true);
    assert_eq!(
        outcome,
        InsertionOutcome::Failed(InsertionFailure::ClipboardUnavailable)
    );
    assert!(world.posts().is_empty());
    assert!(world.recorded(InsertionDiagnostic::SnapshotSkipped(
        NoSnapshot::Unavailable
    )));
}

#[test]
fn a_refused_plain_copy_after_a_change_is_a_failure_and_puts_the_clipboard_back() {
    let world = World::new();
    world.state().raw.refuse_plain = true;
    let moved = hook(|state| state.foreground = None);
    let outcome = world.insert_with(
        Composed {
            text: "Dictated".into(),
            press_enter: false,
        },
        true,
        moved,
    );
    assert_eq!(
        outcome,
        InsertionOutcome::Failed(InsertionFailure::ClipboardUnavailable)
    );
    assert_eq!(
        world.state().raw.formats,
        vec![(
            CF_UNICODETEXT,
            Content::Data(SavedData::Global(crate::support::text_bytes(
                "Earlier clip"
            )))
        )]
    );
}

#[test]
fn keys_the_system_does_not_take_fail_and_put_the_clipboard_back() {
    let world = World::new();
    world.state().accept = Some(0);
    assert_eq!(
        world.insert("Dictated", true, true),
        InsertionOutcome::Failed(InsertionFailure::EventPostFailed)
    );
    assert_eq!(world.state().raw.text().as_deref(), Some("Earlier clip"));
    assert_eq!(world.posts(), vec![vec![]], "one attempt, no Enter");
}

#[test]
fn keys_partly_taken_release_ctrl_and_fail() {
    let world = World::new();
    world.state().accept = Some(1);
    assert_eq!(
        world.insert("Dictated", false, true),
        InsertionOutcome::Failed(InsertionFailure::EventPostFailed)
    );
    let ctrl_up = Stroke {
        up: true,
        ..paste()[0]
    };
    assert_eq!(world.posts(), vec![vec![paste()[0]], vec![ctrl_up]]);
    assert!(world.recorded(InsertionDiagnostic::KeysPartlyPosted { inserted: 1 }));
}

#[test]
fn keys_partly_taken_after_v_wait_for_the_read_before_putting_the_clipboard_back() {
    // Ctrl and V went down, so the app may paste: putting the earlier clip back at once could paste that instead.
    let world = World::new();
    {
        let mut state = world.state();
        state.accept = Some(2);
        state.reads_after = Some(Duration::from_millis(30));
    }
    assert_eq!(
        world.insert("Dictated", false, true),
        InsertionOutcome::Failed(InsertionFailure::EventPostFailed)
    );
    let [ctrl_down, v_down, v_up, ctrl_up] = paste_strokes(0x1D, 0x2F);
    assert_eq!(
        world.posts(),
        vec![vec![ctrl_down, v_down], vec![v_up, ctrl_up]]
    );
    assert!(world.recorded(InsertionDiagnostic::KeysPartlyPosted { inserted: 2 }));
    assert!(
        world.state().read_at.is_some(),
        "the app read the dictated text"
    );
    assert_eq!(world.time_of(|event| *event == Event::Restored), Some(180));
    assert_eq!(world.state().raw.text().as_deref(), Some("Earlier clip"));
}

#[test]
fn never_overwrites_what_the_user_copied_after_the_paste() {
    let world = World::new();
    world.state().on_paste = hook(|state| state.raw.copy_by_other("Copied meanwhile"));
    assert_eq!(world.insert("Dictated", false, true), INSERTED);
    assert_eq!(
        world.state().raw.text().as_deref(),
        Some("Copied meanwhile")
    );
    assert!(world.recorded(InsertionDiagnostic::ClipboardLeft));
}

#[test]
fn a_clipboard_that_changed_after_the_copy_is_copied_again_and_the_field_confirmed_again() {
    let world = World::new();
    world.state().on_write = hook(|state| state.raw.copy_by_other("Newer clip"));
    assert_eq!(world.insert("Dictated", false, true), INSERTED);
    assert_eq!(world.state().confirms, vec![true, true]);
    assert_eq!(world.state().raw.text().as_deref(), Some("Newer clip"));
}

#[test]
fn a_field_that_changes_after_a_second_copy_blocks_the_paste() {
    let world = World::new();
    {
        let mut state = world.state();
        state.on_write = hook(|state| {
            state.raw.copy_by_other("Newer clip");
            state.on_confirm = Some(Box::new(|state: &mut WorldState| {
                state.field.as_mut().unwrap().focused = false
            }));
        });
    }
    assert_eq!(
        world.insert("Dictated", false, true),
        InsertionOutcome::LeftOnClipboard(TargetChanged)
    );
    assert!(world.posts().is_empty());
}

#[test]
fn an_incomplete_clipboard_is_replaced_plainly_and_not_restored() {
    let world = World::new();
    world
        .state()
        .raw
        .fill_by_other(vec![(0x0080, Content::Unrendered)]);
    assert_eq!(world.insert("Dictated", false, true), INSERTED);
    assert!(world.recorded(InsertionDiagnostic::SnapshotSkipped(NoSnapshot::Incomplete)));
    assert_eq!(world.state().raw.text().as_deref(), Some("Dictated"));
    assert!(world.state().raw.registered.is_empty());
    assert!(!world.kinds().contains(&Event::Restored));
}

#[test]
fn a_snapshot_past_its_deadline_writes_plainly() {
    let world = World::new();
    {
        let mut state = world.state();
        state.raw.fill_by_other(vec![
            (0xC001, Content::Data(SavedData::Global(vec![1]))),
            (0xC002, Content::Data(SavedData::Global(vec![2]))),
            (0xC003, Content::Data(SavedData::Global(vec![3]))),
        ]);
        state.raw.read_cost = Duration::from_millis(600);
    }
    assert_eq!(world.insert("Dictated", false, true), INSERTED);
    assert!(world.recorded(InsertionDiagnostic::SnapshotSkipped(NoSnapshot::TimedOut)));
    assert_eq!(world.state().raw.text().as_deref(), Some("Dictated"));
}

#[test]
fn the_field_is_read_for_the_window_and_its_hosted_content() {
    let world = World::new();
    world.state().content_pid = Some(77);
    world.insert("Dictated", false, false);
    assert_eq!(
        world.state().last_front,
        Some(FrontProcesses {
            window_pid: FRONT.pid,
            content_pid: Some(77)
        })
    );
}

#[test]
fn the_next_transaction_waits_for_the_previous_restore() {
    let world = World::new();
    let inserter = world.inserter();
    let (first, first_outcome) = world.ticket(
        Composed {
            text: "One".into(),
            press_enter: false,
        },
        true,
        None,
    );
    let (second, second_outcome) = world.ticket(
        Composed {
            text: "Two".into(),
            press_enter: false,
        },
        true,
        None,
    );
    inserter.submit(first);
    inserter.submit(second);
    assert!(inserter.wait_idle(Duration::from_secs(10)));
    assert_eq!(first_outcome.try_recv(), Ok(INSERTED));
    assert_eq!(second_outcome.try_recv(), Ok(INSERTED));
    let events = world.events();
    let restores: Vec<u64> = events
        .iter()
        .filter(|(_, event)| *event == Event::Restored)
        .map(|(at, _)| *at)
        .collect();
    assert_eq!(restores, vec![1000, 2000]);
    let second_read = events
        .iter()
        .filter(|(_, event)| *event == Event::FieldRead)
        .nth(1)
        .unwrap()
        .0;
    assert_eq!(
        second_read, 1000,
        "the second began only after the first's restore"
    );
    assert_eq!(world.state().raw.text().as_deref(), Some("Earlier clip"));
}
