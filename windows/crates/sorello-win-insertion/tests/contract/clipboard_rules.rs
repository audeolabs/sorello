//! The clipboard's pure rules: which formats are copied, the byte budget, the sequence guard, what is written and
//! when it is put back.

use std::time::{Duration, Instant};

use sorello_win_insertion::clipboard::{
    CF_BITMAP, CF_DIB, CF_DIBV5, CF_DIF, CF_DSPBITMAP, CF_DSPENHMETAFILE, CF_DSPMETAFILEPICT,
    CF_DSPTEXT, CF_ENHMETAFILE, CF_HDROP, CF_LOCALE, CF_METAFILEPICT, CF_OEMTEXT, CF_OWNERDISPLAY,
    CF_PALETTE, CF_PENDATA, CF_RIFF, CF_SYLK, CF_TEXT, CF_TIFF, CF_UNICODETEXT, CF_WAVE,
    EXCLUSION_FORMATS, FormatAction, OwnSequence, SnapshotBudget, SnapshotPlan, WrittenFormat,
    clipboard_text, plan_snapshot, restore_at, written_formats,
};
use sorello_win_insertion::limits::SNAPSHOT_BYTE_LIMIT;

fn actions(formats: &[u32]) -> Vec<FormatAction> {
    match plan_snapshot(formats) {
        SnapshotPlan::Complete(planned) => {
            assert_eq!(
                planned
                    .iter()
                    .map(|(format, _)| *format)
                    .collect::<Vec<_>>(),
                formats,
                "order kept"
            );
            planned.into_iter().map(|(_, action)| action).collect()
        }
        SnapshotPlan::Incomplete => panic!("{formats:?} incomplete"),
    }
}

#[test]
fn global_memory_formats_and_registered_formats_are_copied_as_bytes() {
    let global = [
        CF_TEXT,
        CF_OEMTEXT,
        CF_UNICODETEXT,
        CF_LOCALE,
        CF_DSPTEXT,
        CF_DIB,
        CF_DIBV5,
        CF_HDROP,
        CF_SYLK,
        CF_DIF,
        CF_TIFF,
        CF_RIFF,
        CF_WAVE,
        CF_PENDATA,
        0xC000,
        0xC123,
        0xFFFF,
    ];
    for format in global {
        assert_eq!(
            actions(&[format]),
            vec![FormatAction::CopyGlobal],
            "format {format:#x}"
        );
    }
}

#[test]
fn enhanced_metafiles_are_copied_as_bits() {
    assert_eq!(
        actions(&[CF_ENHMETAFILE]),
        vec![FormatAction::CopyEnhMetafile]
    );
    assert_eq!(
        actions(&[CF_DSPENHMETAFILE]),
        vec![FormatAction::CopyEnhMetafile]
    );
}

#[test]
fn formats_the_system_rebuilds_are_skipped_when_their_source_is_there() {
    assert_eq!(
        actions(&[CF_BITMAP, CF_PALETTE, CF_DIB]),
        vec![
            FormatAction::Skip,
            FormatAction::Skip,
            FormatAction::CopyGlobal
        ]
    );
    assert_eq!(
        actions(&[CF_DIBV5, CF_BITMAP]),
        vec![FormatAction::CopyGlobal, FormatAction::Skip]
    );
    assert_eq!(
        actions(&[CF_ENHMETAFILE, CF_METAFILEPICT]),
        vec![FormatAction::CopyEnhMetafile, FormatAction::Skip]
    );
}

#[test]
fn a_format_that_cannot_be_copied_makes_the_whole_snapshot_incomplete() {
    let uncopyable = [
        vec![CF_BITMAP],
        vec![CF_PALETTE, CF_UNICODETEXT],
        vec![CF_METAFILEPICT],
        vec![CF_UNICODETEXT, CF_OWNERDISPLAY],
        vec![CF_DSPBITMAP],
        vec![CF_DSPMETAFILEPICT],
        vec![0x0200],
        vec![0x02FF],
        vec![0x0300],
        vec![0x03FF],
        vec![18],
        vec![0x8000],
    ];
    for formats in uncopyable {
        assert_eq!(
            plan_snapshot(&formats),
            SnapshotPlan::Incomplete,
            "{formats:x?}"
        );
    }
}

#[test]
fn an_empty_clipboard_plans_an_empty_copy() {
    assert_eq!(plan_snapshot(&[]), SnapshotPlan::Complete(vec![]));
}

#[test]
fn the_budget_allows_exactly_the_limit() {
    let mut budget = SnapshotBudget::new();
    assert_eq!(budget.remaining(), SNAPSHOT_BYTE_LIMIT);
    assert!(budget.add(SNAPSHOT_BYTE_LIMIT - 1));
    assert!(budget.add(1));
    assert_eq!(budget.remaining(), 0);
    assert!(!budget.add(1));
    assert!(!SnapshotBudget::new().add(u64::MAX));
}

#[test]
fn the_sequence_guard_follows_the_latest_record_and_never_accepts_zero() {
    let mut own = OwnSequence::written(10);
    assert!(own.is_current(10));
    assert!(!own.is_current(11));
    own.rendered(12);
    assert!(own.is_current(12));
    assert!(!own.is_current(10));
    assert!(!OwnSequence::written(0).is_current(0));
}

#[test]
fn restoring_writes_delayed_text_with_the_three_exclusion_formats_set_to_zero() {
    let mut expected = vec![WrittenFormat::UnicodeText { delayed: true }];
    expected.extend(EXCLUSION_FORMATS.map(|name| WrittenFormat::Registered { name, data: [0; 4] }));
    assert_eq!(written_formats(true), expected);
    assert_eq!(
        EXCLUSION_FORMATS,
        [
            "ExcludeClipboardContentFromMonitorProcessing",
            "CanIncludeInClipboardHistory",
            "CanUploadToCloudClipboard"
        ]
    );
}

#[test]
fn text_that_stays_is_written_plainly_with_nothing_else() {
    assert_eq!(
        written_formats(false),
        vec![WrittenFormat::UnicodeText { delayed: false }]
    );
}

#[test]
fn clipboard_text_is_utf16_with_crlf_and_a_terminating_null() {
    let units = |text: &str| text.encode_utf16().collect::<Vec<_>>();
    assert_eq!(clipboard_text(""), vec![0]);
    assert_eq!(clipboard_text("a\nb"), [units("a\r\nb"), vec![0]].concat());
    assert_eq!(
        clipboard_text("a\r\nb"),
        [units("a\r\nb"), vec![0]].concat()
    );
    assert_eq!(
        clipboard_text("\n\n"),
        [units("\r\n\r\n"), vec![0]].concat()
    );
    assert_eq!(clipboard_text("é😀"), [units("é😀"), vec![0]].concat());
}

#[test]
fn the_restore_waits_150_ms_after_a_read_but_never_past_one_second() {
    let pasted = Instant::now();
    let ms = |n: u64| Duration::from_millis(n);
    assert_eq!(restore_at(pasted, None), pasted + ms(1000));
    assert_eq!(restore_at(pasted, Some(pasted + ms(30))), pasted + ms(180));
    assert_eq!(restore_at(pasted, Some(pasted + ms(1))), pasted + ms(151));
    assert_eq!(
        restore_at(pasted, Some(pasted + ms(900))),
        pasted + ms(1000)
    );
}

#[test]
fn a_read_before_the_paste_does_not_shorten_the_wait() {
    let pasted = Instant::now() + Duration::from_secs(1);
    assert_eq!(
        restore_at(pasted, Some(pasted - Duration::from_millis(1))),
        pasted + Duration::from_secs(1)
    );
    assert_eq!(
        restore_at(pasted, Some(pasted)),
        pasted + Duration::from_secs(1),
        "a tie is not after"
    );
}
