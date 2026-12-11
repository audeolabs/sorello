//! The guarded write, keep and restore, over a fake clipboard (the Mac's `ClipboardTransactionTests`, carried over).

use std::time::Duration;

use sorello_win_insertion::Clock;
use sorello_win_insertion::clipboard::{
    CF_DIB, CF_ENHMETAFILE, CF_UNICODETEXT, ClipboardBook, ClipboardUnavailable, EXCLUSION_FORMATS,
    NoSnapshot, Restore, SavedData,
};

use crate::support::{Content, FakeRaw, ManualClock, holds, text_bytes};

fn setup(text: &str) -> (FakeRaw, ClipboardBook, ManualClock) {
    let clock = ManualClock::new();
    let mut raw = FakeRaw::holding_text(text);
    raw.clock = Some(clock.clone());
    (raw, ClipboardBook::new(), clock)
}

/// The reader asks for the delayed text: it holds the clipboard open while Sorello renders.
fn read_by_app(raw: &mut FakeRaw, book: &mut ClipboardBook) -> bool {
    raw.read_delayed(book)
}

#[test]
fn restores_the_previous_contents() {
    let (mut raw, mut book, clock) = setup("Earlier clip");
    let copy = book.snapshot(&mut raw, &clock).unwrap();
    let written = book
        .write(&mut raw, &clock, "Dictated words", Some(copy))
        .unwrap();
    assert!(raw.has_delayed_text());
    assert!(read_by_app(&mut raw, &mut book));
    assert_eq!(raw.text().as_deref(), Some("Dictated words"));
    let restored = book.restore(&mut raw, &clock, written.restoring.unwrap());
    assert_eq!(restored, Restore::Restored { refused: 0 });
    assert_eq!(raw.text().as_deref(), Some("Earlier clip"));
    assert_eq!(
        raw.registered,
        EXCLUSION_FORMATS.map(String::from),
        "what is put back stays out of history and cloud clipboard (W8)"
    );
}

#[test]
fn a_restore_after_the_render_compares_the_rendered_sequence() {
    // Wine's tests show rendering leaves the number alone; Microsoft's page can be read to say it moves it.
    for render_moves in [false, true] {
        let (mut raw, mut book, clock) = setup("Earlier clip");
        raw.render_moves = render_moves;
        let copy = book.snapshot(&mut raw, &clock).unwrap();
        let written = book
            .write(&mut raw, &clock, "Dictated", Some(copy))
            .unwrap();
        let before_render = raw.sequence;
        read_by_app(&mut raw, &mut book);
        assert_eq!(raw.sequence != before_render, render_moves);
        assert!(matches!(
            book.restore(&mut raw, &clock, written.restoring.unwrap()),
            Restore::Restored { .. }
        ));
        assert_eq!(raw.text().as_deref(), Some("Earlier clip"));
    }
}

#[test]
fn restores_when_nothing_read_the_text_although_closing_moved_the_number() {
    let (mut raw, mut book, clock) = setup("Earlier clip");
    let copy = book.snapshot(&mut raw, &clock).unwrap();
    let before = raw.sequence;
    let written = book
        .write(&mut raw, &clock, "Dictated", Some(copy))
        .unwrap();
    assert!(raw.sequence > before);
    assert_eq!(
        book.restore(&mut raw, &clock, written.restoring.unwrap()),
        Restore::Restored { refused: 0 }
    );
    assert_eq!(raw.text().as_deref(), Some("Earlier clip"));
}

#[test]
fn a_copy_made_between_the_close_and_the_number_is_never_overwritten() {
    let (mut raw, mut book, clock) = setup("Earlier clip");
    let copy = book.snapshot(&mut raw, &clock).unwrap();
    raw.copied_at_next_close = Some("Theirs".into());
    let written = book
        .write(&mut raw, &clock, "Dictated", Some(copy))
        .unwrap();
    assert_eq!(
        book.restore(&mut raw, &clock, written.restoring.unwrap()),
        Restore::NotCurrent
    );
    assert_eq!(raw.text().as_deref(), Some("Theirs"));
    assert!(
        !book.keep_for_user(&mut raw, &clock, "Dictated", None),
        "theirs is not Sorello's to keep"
    );
    assert_eq!(raw.text().as_deref(), Some("Theirs"));
}

#[test]
fn marks_the_text_excluded_only_when_it_will_be_restored() {
    let (mut raw, mut book, clock) = setup("Earlier clip");
    let copy = book.snapshot(&mut raw, &clock).unwrap();
    book.write(&mut raw, &clock, "Kept briefly", Some(copy))
        .unwrap();
    assert_eq!(raw.registered, EXCLUSION_FORMATS.map(String::from));
    assert!(raw.has_delayed_text());

    let (mut raw, mut book, clock) = setup("Earlier clip");
    let written = book.write(&mut raw, &clock, "Kept for good", None).unwrap();
    assert_eq!(written.restoring, None);
    assert!(raw.registered.is_empty());
    assert_eq!(
        raw.text().as_deref(),
        Some("Kept for good"),
        "written at once, so it outlives Sorello"
    );
}

#[test]
fn never_overwrites_what_the_user_copied_meanwhile() {
    for copied in ["Something else", "Dictated"] {
        let (mut raw, mut book, clock) = setup("Earlier clip");
        let copy = book.snapshot(&mut raw, &clock).unwrap();
        let written = book
            .write(&mut raw, &clock, "Dictated", Some(copy))
            .unwrap();
        raw.copy_by_other(copied);
        assert_eq!(
            book.restore(&mut raw, &clock, written.restoring.unwrap()),
            Restore::NotCurrent
        );
        assert_eq!(raw.text().as_deref(), Some(copied));
    }
}

#[test]
fn keeps_every_format_in_order_including_empty_ones() {
    let (mut raw, mut book, clock) = setup("");
    let formats = vec![
        (
            CF_UNICODETEXT,
            Content::Data(SavedData::Global(text_bytes("Rich"))),
        ),
        (0xC0F0, Content::Data(SavedData::Global(vec![]))),
        (CF_DIB, Content::Data(SavedData::Global(vec![1, 2, 3]))),
        (
            CF_ENHMETAFILE,
            Content::Data(SavedData::EnhMetafile(vec![9, 8])),
        ),
    ];
    raw.fill_by_other(formats.clone());
    let copy = book.snapshot(&mut raw, &clock).unwrap();
    assert_eq!(
        copy.formats()
            .iter()
            .map(|saved| saved.format)
            .collect::<Vec<_>>(),
        [13, 0xC0F0, 8, 14]
    );
    let written = book
        .write(&mut raw, &clock, "Dictated", Some(copy))
        .unwrap();
    book.restore(&mut raw, &clock, written.restoring.unwrap());
    assert_eq!(raw.formats, formats);
}

#[test]
fn restores_an_empty_clipboard_as_empty() {
    let (mut raw, mut book, clock) = setup("");
    raw.fill_by_other(vec![]);
    let copy = book.snapshot(&mut raw, &clock).unwrap();
    assert!(copy.formats().is_empty());
    let written = book
        .write(&mut raw, &clock, "Dictated", Some(copy))
        .unwrap();
    assert!(matches!(
        book.restore(&mut raw, &clock, written.restoring.unwrap()),
        Restore::Restored { .. }
    ));
    assert!(raw.formats.is_empty());
}

#[test]
fn leaves_a_clipboard_over_the_size_limit_alone() {
    let (mut raw, mut book, clock) = setup("");
    let half = vec![0u8; 16 * 1024 * 1024];
    raw.fill_by_other(vec![
        (0xC001, Content::Data(SavedData::Global(half.clone()))),
        (0xC002, Content::Data(SavedData::Global(half))),
        (0xC003, Content::Data(SavedData::Global(vec![1]))),
    ]);
    assert_eq!(book.snapshot(&mut raw, &clock), Err(NoSnapshot::OverLimit));
}

#[test]
fn no_copy_when_a_format_cannot_be_copied_or_was_never_rendered() {
    let (mut raw, mut book, clock) = setup("");
    raw.fill_by_other(vec![
        (
            CF_UNICODETEXT,
            Content::Data(SavedData::Global(text_bytes("x"))),
        ),
        (0x0080, Content::Unrendered),
    ]);
    assert_eq!(book.snapshot(&mut raw, &clock), Err(NoSnapshot::Incomplete));
    raw.fill_by_other(vec![(0xC001, Content::Unrendered)]);
    assert_eq!(book.snapshot(&mut raw, &clock), Err(NoSnapshot::Incomplete));
}

#[test]
fn a_snapshot_past_its_deadline_gives_up() {
    let (mut raw, mut book, clock) = setup("");
    raw.fill_by_other(vec![
        (0xC001, Content::Data(SavedData::Global(vec![1]))),
        (0xC002, Content::Data(SavedData::Global(vec![2]))),
        (0xC003, Content::Data(SavedData::Global(vec![3]))),
    ]);
    raw.read_cost = Duration::from_millis(600);
    assert_eq!(book.snapshot(&mut raw, &clock), Err(NoSnapshot::TimedOut));
    assert!(!raw.is_open, "closed again");
}

#[test]
fn a_busy_clipboard_is_retried_for_300_ms() {
    let (mut raw, mut book, clock) = setup("Earlier clip");
    let start = clock.now();
    raw.busy_opens = 25;
    assert!(book.snapshot(&mut raw, &clock).is_ok());
    assert_eq!(clock.now() - start, Duration::from_millis(250));

    let (mut raw, mut book, clock) = setup("Earlier clip");
    let start = clock.now();
    raw.held_by_other = true;
    assert_eq!(
        book.snapshot(&mut raw, &clock),
        Err(NoSnapshot::Unavailable)
    );
    assert_eq!(clock.now() - start, Duration::from_millis(300));
    assert_eq!(
        book.write(&mut raw, &clock, "Dictated", None),
        Err(ClipboardUnavailable)
    );
    raw.held_by_other = false;
    assert_eq!(
        raw.text().as_deref(),
        Some("Earlier clip"),
        "nothing written"
    );
}

#[test]
fn a_refused_write_is_reported_and_put_back() {
    let (mut raw, mut book, clock) = setup("Earlier clip");
    let copy = book.snapshot(&mut raw, &clock).unwrap();
    raw.refuse = Some(CF_UNICODETEXT);
    assert_eq!(
        book.write(&mut raw, &clock, "Dictated", Some(copy)),
        Err(ClipboardUnavailable)
    );
    raw.refuse = None;
    assert_eq!(
        raw.text(),
        None,
        "the same format is refused when put back too"
    );

    let (mut raw, mut book, clock) = setup("Earlier clip");
    raw.fill_by_other(vec![(0xC001, Content::Data(SavedData::Global(vec![5])))]);
    let copy = book.snapshot(&mut raw, &clock).unwrap();
    raw.refuse = Some(CF_UNICODETEXT);
    assert_eq!(
        book.write(&mut raw, &clock, "Dictated", Some(copy)),
        Err(ClipboardUnavailable)
    );
    assert!(
        holds(&raw, 0xC001, &SavedData::Global(vec![5])),
        "what was cleared is put back"
    );
}

#[test]
fn keeping_the_text_for_the_user_writes_it_plainly() {
    let (mut raw, mut book, clock) = setup("Earlier clip");
    let copy = book.snapshot(&mut raw, &clock).unwrap();
    let written = book
        .write(&mut raw, &clock, "Dictated", Some(copy))
        .unwrap();
    assert!(book.keep_for_user(&mut raw, &clock, "Dictated", written.restoring));
    assert_eq!(raw.text().as_deref(), Some("Dictated"));
    assert!(raw.registered.is_empty(), "history may keep it now");
    assert!(!book.owes_text());

    let (mut raw, mut book, clock) = setup("Earlier clip");
    let written = book.write(&mut raw, &clock, "Plain already", None).unwrap();
    let sequence = raw.sequence;
    assert!(book.keep_for_user(&mut raw, &clock, "Plain already", written.restoring));
    assert_eq!(raw.sequence, sequence, "a plain write is left as it is");
}

#[test]
fn keeping_fails_when_someone_else_wrote_since_and_leaves_their_copy() {
    let (mut raw, mut book, clock) = setup("Earlier clip");
    let copy = book.snapshot(&mut raw, &clock).unwrap();
    let written = book
        .write(&mut raw, &clock, "Dictated", Some(copy))
        .unwrap();
    raw.copy_by_other("Theirs");
    assert!(!book.keep_for_user(&mut raw, &clock, "Dictated", written.restoring));
    assert_eq!(raw.text().as_deref(), Some("Theirs"));
}

#[test]
fn a_refused_plain_copy_puts_the_previous_clipboard_back() {
    let (mut raw, mut book, clock) = setup("Earlier clip");
    raw.fill_by_other(vec![(0xC001, Content::Data(SavedData::Global(vec![7])))]);
    let copy = book.snapshot(&mut raw, &clock).unwrap();
    let written = book
        .write(&mut raw, &clock, "Dictated", Some(copy))
        .unwrap();
    raw.refuse = Some(CF_UNICODETEXT);
    assert!(!book.keep_for_user(&mut raw, &clock, "Dictated", written.restoring));
    assert!(holds(&raw, 0xC001, &SavedData::Global(vec![7])));
}

#[test]
fn a_copy_still_current_is_reused_and_a_stale_one_is_taken_again_in_the_write() {
    let (mut raw, mut book, clock) = setup("Earlier clip");
    let copy = book.snapshot(&mut raw, &clock).unwrap();
    let opens = raw.opens;
    let written = book
        .write(&mut raw, &clock, "Dictated", Some(copy.clone()))
        .unwrap();
    assert!(!written.resnapshotted);
    assert_eq!(written.restoring, Some(copy));
    assert_eq!(raw.opens, opens + 1, "one open for the write");

    let (mut raw, mut book, clock) = setup("Earlier clip");
    let copy = book.snapshot(&mut raw, &clock).unwrap();
    raw.copy_by_other("Newer clip");
    let written = book
        .write(&mut raw, &clock, "Dictated", Some(copy))
        .unwrap();
    assert!(written.resnapshotted);
    book.restore(&mut raw, &clock, written.restoring.unwrap());
    assert_eq!(
        raw.text().as_deref(),
        Some("Newer clip"),
        "the newer copy is what comes back"
    );
}

#[test]
fn a_stale_copy_that_cannot_be_taken_again_writes_plainly() {
    let (mut raw, mut book, clock) = setup("Earlier clip");
    let copy = book.snapshot(&mut raw, &clock).unwrap();
    raw.fill_by_other(vec![(0x0300, Content::Unrendered)]);
    let written = book
        .write(&mut raw, &clock, "Dictated", Some(copy))
        .unwrap();
    assert!(written.resnapshotted);
    assert_eq!(written.restoring, None);
    assert_eq!(raw.text().as_deref(), Some("Dictated"));
    assert!(raw.registered.is_empty());
}

#[test]
fn a_sequence_number_of_zero_never_restores_or_keeps() {
    let (mut raw, mut book, clock) = setup("Earlier clip");
    raw.sequence = 0;
    assert_eq!(
        book.snapshot(&mut raw, &clock),
        Err(NoSnapshot::Unavailable)
    );

    let (mut raw, mut book, clock) = setup("Earlier clip");
    let copy = book.snapshot(&mut raw, &clock).unwrap();
    let written = book
        .write(&mut raw, &clock, "Dictated", Some(copy))
        .unwrap();
    raw.sequence = 0;
    assert!(!book.keep_for_user(&mut raw, &clock, "Dictated", written.restoring.clone()));
    assert_eq!(
        book.restore(&mut raw, &clock, written.restoring.unwrap()),
        Restore::NotCurrent
    );
}

#[test]
fn going_away_renders_what_is_owed_only_while_sorello_owns_the_clipboard() {
    let (mut raw, mut book, clock) = setup("Earlier clip");
    let copy = book.snapshot(&mut raw, &clock).unwrap();
    book.write(&mut raw, &clock, "Dictated", Some(copy))
        .unwrap();
    book.render_all(&mut raw);
    assert_eq!(raw.text().as_deref(), Some("Dictated"));
    assert!(!book.owes_text());

    let (mut raw, mut book, clock) = setup("Earlier clip");
    let copy = book.snapshot(&mut raw, &clock).unwrap();
    book.write(&mut raw, &clock, "Dictated", Some(copy))
        .unwrap();
    raw.ours = false;
    book.render_all(&mut raw);
    assert!(raw.has_delayed_text(), "not Sorello's to render");
}

#[test]
fn an_emptied_clipboard_owes_nothing() {
    let (mut raw, mut book, clock) = setup("Earlier clip");
    let copy = book.snapshot(&mut raw, &clock).unwrap();
    book.write(&mut raw, &clock, "Dictated", Some(copy))
        .unwrap();
    assert!(book.owes_text());
    book.destroyed();
    assert!(!book.owes_text());
    assert!(!read_by_app(&mut raw, &mut book));
}

#[test]
fn a_copy_taken_while_text_is_still_owed_renders_it_first() {
    let (mut raw, mut book, clock) = setup("Earlier clip");
    let copy = book.snapshot(&mut raw, &clock).unwrap();
    book.write(&mut raw, &clock, "Dictated", Some(copy))
        .unwrap();
    let again = book.snapshot(&mut raw, &clock).unwrap();
    assert!(
        again
            .formats()
            .iter()
            .any(|saved| saved.data == SavedData::Global(text_bytes("Dictated")))
    );
}
