//! Which fields are read, how much of them, and when the read gives up (the Mac's `InsertionContextProbeTests`).

use std::time::Duration;

use sorello_core::InsertionContext;
use sorello_win_insertion::Clock;
use sorello_win_insertion::field::{
    CONTROL_TYPE_DOCUMENT, CONTROL_TYPE_EDIT, Eligibility, FieldSource, FocusedFacts,
    FrontProcesses, ReadOnly, Selection, Side, bound_side, confirm_field, context, eligibility,
    read_field,
};

use crate::support::ManualClock;

const OWN: u32 = 1;
const FRONT: FrontProcesses = FrontProcesses {
    window_pid: 42,
    content_pid: None,
};

fn facts() -> FocusedFacts {
    FocusedFacts {
        pid: 42,
        control_type: CONTROL_TYPE_EDIT,
        is_password: Some(false),
        has_text_pattern: true,
        value_read_only: Some(false),
    }
}

#[test]
fn an_edit_or_document_of_the_front_process_with_the_text_pattern_is_read() {
    assert_eq!(eligibility(&facts(), &FRONT, OWN), Eligibility::Eligible);
    let document = FocusedFacts {
        control_type: CONTROL_TYPE_DOCUMENT,
        value_read_only: None,
        ..facts()
    };
    assert_eq!(eligibility(&document, &FRONT, OWN), Eligibility::Eligible);
    let hosted = FocusedFacts { pid: 77, ..facts() };
    let frame = FrontProcesses {
        window_pid: 42,
        content_pid: Some(77),
    };
    assert_eq!(eligibility(&hosted, &frame, OWN), Eligibility::Eligible);
}

#[test]
fn eligibility_is_checked_in_order() {
    let all_wrong = FocusedFacts {
        pid: OWN,
        control_type: 50000,
        is_password: None,
        has_text_pattern: false,
        value_read_only: Some(true),
    };
    assert_eq!(
        eligibility(&all_wrong, &FRONT, OWN),
        Eligibility::OwnProcess
    );
    let other = FocusedFacts {
        pid: 9,
        ..all_wrong
    };
    assert_eq!(eligibility(&other, &FRONT, OWN), Eligibility::OtherProcess);
    let front = FocusedFacts {
        pid: 42,
        ..all_wrong
    };
    assert_eq!(eligibility(&front, &FRONT, OWN), Eligibility::Secure);
    let not_password = FocusedFacts {
        is_password: Some(false),
        ..front
    };
    assert_eq!(
        eligibility(&not_password, &FRONT, OWN),
        Eligibility::NotATextField
    );
    let edit_without_pattern = FocusedFacts {
        control_type: CONTROL_TYPE_EDIT,
        ..not_password
    };
    assert_eq!(
        eligibility(&edit_without_pattern, &FRONT, OWN),
        Eligibility::NotATextField
    );
    let read_only = FocusedFacts {
        has_text_pattern: true,
        ..edit_without_pattern
    };
    assert_eq!(eligibility(&read_only, &FRONT, OWN), Eligibility::ReadOnly);
}

#[test]
fn a_password_field_and_one_that_cannot_say_are_secure() {
    for is_password in [Some(true), None] {
        assert_eq!(
            eligibility(
                &FocusedFacts {
                    is_password,
                    ..facts()
                },
                &FRONT,
                OWN
            ),
            Eligibility::Secure
        );
    }
}

#[test]
fn a_read_only_selection_blocks_and_an_unknown_one_does_not() {
    assert!(ReadOnly::Yes.blocks());
    assert!(ReadOnly::Mixed.blocks());
    assert!(!ReadOnly::No.blocks());
    assert!(!ReadOnly::Unknown.blocks());
}

fn units(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}

#[test]
fn a_side_keeps_the_16_units_nearest_the_selection() {
    let long = units("abcdefghijklmnopqrstuvwxyz");
    assert_eq!(
        bound_side(&long, Side::Before).as_deref(),
        Some("klmnopqrstuvwxyz")
    );
    assert_eq!(
        bound_side(&long, Side::After).as_deref(),
        Some("abcdefghijklmnop")
    );
    assert_eq!(
        bound_side(&units("short"), Side::Before).as_deref(),
        Some("short")
    );
    assert_eq!(bound_side(&[], Side::After).as_deref(), Some(""));
}

#[test]
fn a_reply_at_the_cap_is_discarded() {
    assert_eq!(bound_side(&[u16::from(b'a'); 64], Side::Before), None);
    assert_eq!(bound_side(&[u16::from(b'a'); 65], Side::After), None);
    assert!(bound_side(&[u16::from(b'a'); 63], Side::After).is_some());
}

#[test]
fn a_surrogate_pair_cut_at_the_edge_is_dropped_whole() {
    // An emoji then 15 letters: the last 16 units start inside the pair.
    let before = units("😀abcdefghijklmno");
    assert_eq!(
        bound_side(&before, Side::Before).as_deref(),
        Some("abcdefghijklmno")
    );
    let before = units("x😀bcdefghijklmno");
    assert_eq!(
        bound_side(&before, Side::Before).as_deref(),
        Some("😀bcdefghijklmno"),
        "a whole pair stays"
    );
    let after = units("abcdefghijklmno😀");
    assert_eq!(
        bound_side(&after, Side::After).as_deref(),
        Some("abcdefghijklmno")
    );
    let whole = units("abcdefghijklmn😀");
    assert_eq!(
        bound_side(&whole, Side::After).as_deref(),
        Some("abcdefghijklmn😀")
    );
}

#[test]
fn invalid_utf16_reads_as_nothing() {
    assert_eq!(bound_side(&[0xD800, u16::from(b'a')], Side::After), None);
    assert_eq!(bound_side(&[u16::from(b'a'), 0xDC00], Side::Before), None);
}

#[test]
fn context_exists_when_either_side_was_read() {
    assert_eq!(context(None, None), None);
    assert_eq!(
        context(Some("a".into()), None),
        Some(InsertionContext {
            before: Some("a".into()),
            after: None
        })
    );
    assert_eq!(
        context(None, Some(String::new())),
        Some(InsertionContext {
            before: None,
            after: Some(String::new())
        })
    );
}

/// A text field as UI Automation shows it: one UTF-16 unit is one character.
struct FakeField {
    facts: FocusedFacts,
    text: Vec<u16>,
    selection: (usize, usize),
    selection_result: Option<Selection>,
    focused: bool,
    selection_moved: bool,
    fail_side: Option<Side>,
    /// The provider ignores the requested length and gives this many units.
    oversized: bool,
    /// Moves focus away after this many calls.
    focus_moves_after: Option<usize>,
    cost: Duration,
    clock: ManualClock,
    calls: Vec<&'static str>,
}

impl FakeField {
    fn new(text: &str, selection: (usize, usize), clock: &ManualClock) -> Self {
        FakeField {
            facts: facts(),
            text: units(text),
            selection,
            selection_result: None,
            focused: true,
            selection_moved: false,
            fail_side: None,
            oversized: false,
            focus_moves_after: None,
            cost: Duration::ZERO,
            clock: clock.clone(),
            calls: Vec::new(),
        }
    }

    fn call(&mut self, name: &'static str) {
        self.calls.push(name);
        self.clock.advance(self.cost);
        if self.focus_moves_after == Some(self.calls.len()) {
            self.focused = false;
        }
    }
}

impl FieldSource for FakeField {
    type Field = ();

    fn capture(&mut self) -> Option<(FocusedFacts, ())> {
        self.call("capture");
        Some((self.facts, ()))
    }

    fn selection(&mut self, _field: &mut ()) -> Selection {
        self.call("selection");
        self.selection_result
            .unwrap_or(Selection::One(ReadOnly::No))
    }

    fn still_focused(&mut self, _field: &()) -> bool {
        self.call("check");
        self.focused
    }

    fn side(&mut self, _field: &(), side: Side) -> Option<Vec<u16>> {
        self.call("text");
        if self.fail_side == Some(side) {
            return None;
        }
        if self.oversized {
            return Some(vec![u16::from(b'z'); 64]);
        }
        let (start, end) = self.selection;
        Some(match side {
            Side::Before => self.text[start.saturating_sub(16)..start].to_vec(),
            Side::After => self.text[end..(end + 16).min(self.text.len())].to_vec(),
        })
    }

    fn same_selection(&mut self, _field: &()) -> bool {
        self.call("compare");
        !self.selection_moved
    }
}

fn read(field: &mut FakeField) -> Option<InsertionContext> {
    let clock = field.clock.clone();
    let deadline = clock.now() + Duration::from_millis(300);
    read_field(field, &clock, deadline, FRONT, OWN).map(|(found, ())| found)
}

fn sides(before: &str, after: &str) -> Option<InsertionContext> {
    Some(InsertionContext {
        before: Some(before.into()),
        after: Some(after.into()),
    })
}

#[test]
fn reads_around_the_caret_and_around_a_selection() {
    let clock = ManualClock::new();
    assert_eq!(
        read(&mut FakeField::new("Hello world", (5, 5), &clock)),
        sides("Hello", " world")
    );
    assert_eq!(
        read(&mut FakeField::new("Hello big world", (6, 9), &clock)),
        sides("Hello ", " world")
    );
}

#[test]
fn a_caret_at_either_end_reads_an_empty_side() {
    let clock = ManualClock::new();
    assert_eq!(
        read(&mut FakeField::new("Hello", (0, 0), &clock)),
        sides("", "Hello")
    );
    assert_eq!(
        read(&mut FakeField::new("Hello", (5, 5), &clock)),
        sides("Hello", "")
    );
}

#[test]
fn reads_only_a_few_characters_and_never_more_than_asked() {
    let clock = ManualClock::new();
    let text = "0123456789".repeat(10);
    assert_eq!(
        read(&mut FakeField::new(&text, (50, 50), &clock)),
        sides("4567890123456789", "0123456789012345")
    );
    let mut greedy = FakeField::new(&text, (50, 50), &clock);
    greedy.oversized = true;
    assert_eq!(read(&mut greedy), None, "both sides came back too long");
}

#[test]
fn nothing_without_an_eligible_field_and_no_text_is_requested() {
    let clock = ManualClock::new();
    let refusals = [
        FocusedFacts {
            pid: OWN,
            ..facts()
        },
        FocusedFacts { pid: 9, ..facts() },
        FocusedFacts {
            is_password: Some(true),
            ..facts()
        },
        FocusedFacts {
            is_password: None,
            ..facts()
        },
        FocusedFacts {
            control_type: 50020,
            ..facts()
        },
        FocusedFacts {
            has_text_pattern: false,
            ..facts()
        },
        FocusedFacts {
            value_read_only: Some(true),
            ..facts()
        },
    ];
    for refused in refusals {
        let mut field = FakeField::new("Secret", (3, 3), &clock);
        field.facts = refused;
        assert_eq!(read(&mut field), None, "{refused:?}");
        assert!(!field.calls.contains(&"text"), "{refused:?}");
    }
}

#[test]
fn nothing_without_exactly_one_writable_selection() {
    let clock = ManualClock::new();
    for selection in [
        Selection::NotOne,
        Selection::One(ReadOnly::Yes),
        Selection::One(ReadOnly::Mixed),
    ] {
        let mut field = FakeField::new("Hello", (2, 2), &clock);
        field.selection_result = Some(selection);
        assert_eq!(read(&mut field), None, "{selection:?}");
        assert!(!field.calls.contains(&"text"));
    }
    let mut unknown = FakeField::new("Hello", (2, 2), &clock);
    unknown.selection_result = Some(Selection::One(ReadOnly::Unknown));
    assert_eq!(read(&mut unknown), sides("He", "llo"));
}

#[test]
fn a_side_that_fails_reads_as_none_and_both_failing_give_nothing() {
    let clock = ManualClock::new();
    let mut field = FakeField::new("Hello", (2, 2), &clock);
    field.fail_side = Some(Side::Before);
    assert_eq!(
        read(&mut field),
        Some(InsertionContext {
            before: None,
            after: Some("llo".into())
        })
    );
    let mut field = FakeField::new("Hello", (2, 2), &clock);
    field.fail_side = Some(Side::After);
    assert_eq!(
        read(&mut field),
        Some(InsertionContext {
            before: Some("He".into()),
            after: None
        })
    );
}

#[test]
fn checks_focus_before_each_side_and_after_the_last() {
    let clock = ManualClock::new();
    let mut field = FakeField::new("Hello", (2, 2), &clock);
    assert!(read(&mut field).is_some());
    assert_eq!(
        field.calls,
        [
            "capture",
            "selection",
            "check",
            "text",
            "check",
            "text",
            "check"
        ]
    );
    for moves_after in 2..=6 {
        let mut field = FakeField::new("Hello", (2, 2), &clock);
        field.focus_moves_after = Some(moves_after);
        assert_eq!(
            read(&mut field),
            None,
            "focus moved after call {moves_after}"
        );
    }
}

#[test]
fn gives_up_at_the_deadline_and_makes_no_call_after_a_late_check() {
    let clock = ManualClock::new();
    let mut field = FakeField::new("Hello", (2, 2), &clock);
    field.cost = Duration::from_millis(60);
    assert_eq!(read(&mut field), None);
    // capture 60, selection 120, check 180, text 240, check 300: the deadline has passed, so nothing follows.
    assert_eq!(
        field.calls,
        ["capture", "selection", "check", "text", "check"]
    );

    let mut field = FakeField::new("Hello", (2, 2), &clock);
    field.cost = Duration::from_millis(40);
    assert_eq!(
        read(&mut field),
        sides("He", "llo"),
        "seven calls at 40 ms finish in time"
    );
}

#[test]
fn confirms_the_same_field_and_selection() {
    let clock = ManualClock::new();
    let deadline = clock.now() + Duration::from_millis(300);
    let mut field = FakeField::new("Hello", (2, 2), &clock);
    assert!(confirm_field(&mut field, &clock, deadline, &(), true));
    assert_eq!(field.calls, ["check", "compare"]);
    field.selection_moved = true;
    assert!(!confirm_field(&mut field, &clock, deadline, &(), true));
    assert!(
        confirm_field(&mut field, &clock, deadline, &(), false),
        "focus alone after the paste moved it"
    );
    field.focused = false;
    assert!(!confirm_field(&mut field, &clock, deadline, &(), false));
    let mut late = FakeField::new("Hello", (2, 2), &clock);
    clock.advance(Duration::from_millis(300));
    assert!(!confirm_field(&mut late, &clock, deadline, &(), false));
    assert!(
        late.calls.is_empty(),
        "not knowing in time counts as changed"
    );
}
