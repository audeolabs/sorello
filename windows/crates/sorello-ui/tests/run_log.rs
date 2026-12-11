//! The Run Log's contract (ui.md, 4.8; ruling U1): how its times are worded, what
//! it shows for each state and each kind of entry, and the one action each control reports. Every text here is
//! invented.

mod support;

use rune::{Key, KeyEvent, Runtime};
use sorello_ui::main_window::{MainAction, MainValue, MainWindow, Section};
use sorello_ui::run_log_time::{duration, when};
use sorello_ui::screens::run_log::{
    Activity, EntryId, Outcome, RunLogAction, RunLogRow, RunLogValue, Words,
};
use support::{click, reported, sample, settle, spoken, window};

// ---------------------------------------------------------------------------------------------------------------
// The time formatter (ruling U1). Instants are seconds since 1970 in UTC, written with the date they stand for.

/// Wed 11 Nov 2026 15:30:00 UTC.
const NOW: i64 = 1_794_411_000;
const MINUTE: i64 = 60;
const HOUR: i64 = 3_600;
const DAY: i64 = 86_400;
/// Wed 11 Nov 2026 00:00:00 UTC.
const TODAY: i64 = 1_794_355_200;

fn utc(saved_at: i64, now: i64) -> String {
    when(saved_at, now, 0)
}

#[test]
fn under_a_minute_ago_is_just_now() {
    assert_eq!(utc(NOW, NOW), "Just now");
    assert_eq!(utc(NOW - 59, NOW), "Just now");
}

#[test]
fn a_date_in_the_future_is_just_now() {
    assert_eq!(utc(NOW + 1, NOW), "Just now");
    assert_eq!(utc(NOW + 400 * DAY, NOW), "Just now");
}

#[test]
fn under_an_hour_ago_counts_whole_minutes() {
    assert_eq!(utc(NOW - 60, NOW), "1 min ago");
    assert_eq!(utc(NOW - 119, NOW), "1 min ago");
    assert_eq!(utc(NOW - 120, NOW), "2 min ago");
    assert_eq!(utc(NOW - 3_599, NOW), "59 min ago");
}

#[test]
fn an_hour_or_more_ago_today_is_the_time() {
    assert_eq!(utc(NOW - HOUR, NOW), "2:30 PM");
    assert_eq!(utc(TODAY, NOW), "12:00 AM");
    assert_eq!(utc(TODAY + 5 * MINUTE, NOW), "12:05 AM");
    assert_eq!(utc(TODAY + 11 * HOUR + 59 * MINUTE, NOW), "11:59 AM");
    assert_eq!(utc(TODAY + 12 * HOUR, NOW), "12:00 PM");
    assert_eq!(utc(TODAY + 13 * HOUR, NOW), "1:00 PM");
}

#[test]
fn seconds_never_round_the_time_up() {
    assert_eq!(utc(TODAY + 9 * HOUR + 59, NOW), "9:00 AM");
}

#[test]
fn the_day_before_is_yesterday() {
    assert_eq!(utc(TODAY - 1, NOW), "Yesterday, 11:59 PM");
    assert_eq!(utc(TODAY - DAY, NOW), "Yesterday, 12:00 AM");
}

#[test]
fn within_the_week_is_the_weekday() {
    // Mon 9 Nov 23:59:59, two days back.
    assert_eq!(utc(TODAY - DAY - 1, NOW), "Monday, 11:59 PM");
    // Thu 5 Nov 00:00, six days back: the last weekday.
    assert_eq!(utc(TODAY - 6 * DAY, NOW), "Thursday, 12:00 AM");
}

#[test]
fn a_week_or_more_back_is_the_date() {
    // Wed 4 Nov 23:59:59, seven days back.
    assert_eq!(utc(TODAY - 6 * DAY - 1, NOW), "Nov 4, 11:59 PM");
    assert_eq!(utc(NOW - 9 * DAY, NOW), "Nov 2, 3:30 PM");
}

#[test]
fn the_relative_words_win_across_midnight() {
    let now = 1_794_443_400; // Thu 12 Nov 2026 00:30
    assert_eq!(utc(1_794_441_600, now), "30 min ago"); // Thu 00:00
    assert_eq!(utc(1_794_441_000, now), "40 min ago"); // Wed 23:50, yesterday by the calendar
    assert_eq!(utc(1_794_438_000, now), "Yesterday, 11:00 PM"); // Wed 23:00, 90 minutes back
}

#[test]
fn days_are_counted_across_a_years_end() {
    let now = 1_798_797_600; // Fri 1 Jan 2027 10:00
    assert_eq!(utc(1_798_754_400, now), "Yesterday, 10:00 PM"); // Thu 31 Dec 2026 22:00
    assert_eq!(utc(1_798_448_400, now), "Monday, 9:00 AM"); // Mon 28 Dec 2026
    assert_eq!(utc(1_798_308_900, now), "Saturday, 6:15 PM"); // Sat 26 Dec 2026, six days back
    assert_eq!(utc(1_798_200_000, now), "Dec 25, 12:00 PM"); // Fri 25 Dec 2026, seven days back
    let new_years_eve = 1_798_761_599; // Thu 31 Dec 2026 23:59:59
    assert_eq!(
        utc(1_767_254_700, new_years_eve),
        "Jan 1, 8:05 AM",
        "no year is written"
    );
}

#[test]
fn leap_days_follow_the_gregorian_rule() {
    let now = 1_836_142_200; // Wed 8 Mar 2028 15:30
    assert_eq!(utc(1_835_451_000, now), "Feb 29, 3:30 PM"); // Tue 29 Feb 2028
    let now = 4_107_578_400; // Mon 1 Mar 2100 10:00; 2100 is not a leap year
    assert_eq!(utc(4_107_492_000, now), "Yesterday, 10:00 AM"); // Sun 28 Feb 2100
}

#[test]
fn days_before_1970_are_counted_the_same_way() {
    assert_eq!(utc(-HOUR, 0), "Yesterday, 11:00 PM"); // Wed 31 Dec 1969
    assert_eq!(utc(-3 * DAY, 0), "Monday, 12:00 AM"); // Mon 29 Dec 1969
    assert_eq!(utc(-7 * DAY, 0), "Dec 25, 12:00 AM"); // Thu 25 Dec 1969
}

#[test]
fn the_offset_moves_the_clock_and_the_calendar() {
    let saved = 1_794_373_200; // Wed 11 Nov 2026 05:00 UTC; now is 15:30 UTC
    assert_eq!(when(saved, NOW, 0), "5:00 AM");
    // West: now Wed 07:30, saved Tue 21:00.
    assert_eq!(when(saved, NOW, -8 * 3_600), "Yesterday, 9:00 PM");
    assert_eq!(when(saved, NOW, -12 * 3_600), "Yesterday, 5:00 PM");
    // East: now Thu 00:30, saved Wed 14:00.
    assert_eq!(when(saved, NOW, 9 * 3_600), "Yesterday, 2:00 PM");
    assert_eq!(when(saved, NOW, 14 * 3_600), "Yesterday, 7:00 PM");
    // Offsets that are not whole hours.
    assert_eq!(when(saved, NOW, 19_800), "10:30 AM"); // +5:30
    assert_eq!(when(saved, NOW, 20_700), "10:45 AM"); // +5:45
}

#[test]
fn the_same_day_is_the_local_day_not_utcs() {
    let now = 1_794_366_000; // Wed 11 Nov 2026 03:00 UTC, Tue 19:00 at −8 h
    let saved = 1_794_301_200; // Tue 10 Nov 2026 09:00 UTC, Tue 01:00 at −8 h
    assert_eq!(when(saved, now, 0), "Yesterday, 9:00 AM");
    assert_eq!(when(saved, now, -8 * 3_600), "1:00 AM");
}

#[test]
fn relative_words_do_not_depend_on_the_offset() {
    for offset in [-12 * 3_600, -8 * 3_600, 0, 19_800, 14 * 3_600] {
        assert_eq!(when(NOW - 5 * MINUTE, NOW, offset), "5 min ago");
        assert_eq!(when(NOW - 30, NOW, offset), "Just now");
    }
}

#[test]
fn no_instant_or_offset_makes_it_fail() {
    assert_eq!(when(i64::MAX, i64::MIN, i32::MIN), "Just now");
    for (saved, now, offset) in [
        (i64::MIN, i64::MAX, i32::MAX),
        (i64::MIN, i64::MAX, i32::MIN),
        (i64::MIN, 0, 0),
        (0, i64::MAX, i32::MAX),
    ] {
        assert!(!when(saved, now, offset).is_empty());
    }
}

#[test]
fn durations_are_minutes_and_two_digit_seconds() {
    assert_eq!(duration(0), "0:00");
    assert_eq!(duration(3), "0:03");
    assert_eq!(duration(59), "0:59");
    assert_eq!(duration(60), "1:00");
    assert_eq!(duration(609), "10:09");
    assert_eq!(duration(3_600), "60:00");
}

// ---------------------------------------------------------------------------------------------------------------
// The screen.

fn entry(id: u64, ago: i64, words: Words, outcome: Outcome, activity: Activity) -> RunLogRow {
    RunLogRow {
        id: EntryId(id),
        saved_at: NOW - ago,
        words,
        outcome,
        duration_seconds: 3,
        activity,
    }
}

fn text(words: &str) -> Words {
    Words::Text(words.to_string())
}

fn on(entries: Vec<RunLogRow>) -> RunLogValue {
    RunLogValue::On {
        entries,
        now: NOW,
        utc_offset: 0,
        confirming_clear: false,
    }
}

/// One entry of every kind, as the Mac's sample has.
fn every_kind() -> Vec<RunLogRow> {
    vec![
        entry(
            6,
            20,
            text("Sphinx of black quartz, judge my vow."),
            Outcome::Pasted,
            Activity::Playing,
        ),
        entry(
            5,
            5 * MINUTE,
            Words::CommandOnly {
                heard: "press enter".into(),
            },
            Outcome::Pasted,
            Activity::Idle,
        ),
        entry(
            4,
            2 * HOUR,
            text("The five boxing wizards jump quickly."),
            Outcome::LeftOnClipboard,
            Activity::Idle,
        ),
        entry(
            3,
            25 * HOUR,
            Words::None,
            Outcome::CouldNotTranscribe,
            Activity::Idle,
        ),
        entry(
            2,
            3 * DAY,
            text("Pack my box with five dozen liquor jugs."),
            Outcome::Pasted,
            Activity::Retrying,
        ),
        entry(
            1,
            9 * DAY,
            text("How vexingly quick daft zebras jump."),
            Outcome::CouldNotPaste,
            Activity::Idle,
        ),
    ]
}

fn run_log(value: RunLogValue) -> (Runtime<MainWindow>, std::sync::mpsc::Receiver<MainAction>) {
    let mut main = sample();
    main.run_log = value;
    window(main, Section::RunLog)
}

fn with_run_log(value: RunLogValue) -> MainValue {
    let mut main = sample();
    main.run_log = value;
    main
}

fn act(action: RunLogAction) -> MainAction {
    MainAction::RunLog(action)
}

fn key(id: u64, control: &str) -> String {
    format!("run-log/entry/{id}/{control}")
}

#[test]
fn off_says_so_and_offers_to_turn_it_on() {
    let (mut rt, actions) = run_log(RunLogValue::Off);
    let read = spoken(&rt);
    assert!(read.contains("The Run Log is off"));
    assert!(read.contains(
        "Dictations are not kept. Turn it on to keep the last 20, with their audio, on this PC."
    ));
    assert!(rt.find("run-log/clear-all").is_none(), "nothing to clear");
    click(&mut rt, "run-log/turn-on");
    assert_eq!(reported(&actions), vec![act(RunLogAction::TurnOn)]);
}

#[test]
fn empty_says_what_will_appear_and_hides_clear_all() {
    let (rt, _) = run_log(on(Vec::new()));
    let read = spoken(&rt);
    assert!(read.contains("No dictations yet"));
    assert!(read.contains(
        "Each dictation appears here with its audio, so you can play it, copy it, or transcribe it again."
    ));
    assert!(!read.contains("Clear All"), "hidden, not just disabled");
    assert!(rt.find("run-log/clear-all").is_none());
    assert!(rt.find("run-log/turn-on").is_none());
}

#[test]
fn each_entry_reads_its_words_time_outcome_and_length() {
    let (rt, _) = run_log(on(every_kind()));
    let read = spoken(&rt);
    for words in [
        "Sphinx of black quartz, judge my vow.",
        "\u{201C}press enter\u{201D}",
        "Only a command, nothing pasted",
        "The five boxing wizards jump quickly.",
        "No text",
        "Pack my box with five dozen liquor jugs.",
        "How vexingly quick daft zebras jump.",
    ] {
        assert!(read.contains(words), "{words}");
    }
    for details in [
        "Just now",
        "Pasted",
        "5 min ago",
        "Enter pressed",
        "1:30 PM",
        "Left on the clipboard",
        "Yesterday, 2:30 PM",
        "Couldn\u{2019}t transcribe",
        "Nov 2, 3:30 PM",
        "Couldn\u{2019}t paste",
        "0:03 long",
    ] {
        assert!(read.contains(details), "{details}");
    }
}

#[test]
fn a_command_alone_that_failed_says_how_it_failed() {
    let (rt, _) = run_log(on(vec![entry(
        1,
        HOUR,
        Words::CommandOnly {
            heard: "press enter".into(),
        },
        Outcome::CouldNotPaste,
        Activity::Idle,
    )]));
    let read = spoken(&rt);
    assert!(read.contains("Couldn\u{2019}t paste"));
    assert!(!read.contains("Enter pressed"));
}

#[test]
fn times_are_worded_against_the_values_now_and_offset() {
    let mut row = entry(
        1,
        0,
        text("Invented words."),
        Outcome::Pasted,
        Activity::Idle,
    );
    row.saved_at = 1_794_373_200; // Wed 05:00 UTC
    let (rt, _) = run_log(RunLogValue::On {
        entries: vec![row],
        now: NOW,
        utc_offset: -8 * 3_600,
        confirming_clear: false,
    });
    assert!(spoken(&rt).contains("Yesterday, 9:00 PM"));
}

#[test]
fn play_and_stop_report_their_entry() {
    let (mut rt, actions) = run_log(on(every_kind()));
    let read = spoken(&rt);
    assert!(read.contains("Stop"), "the playing entry's button");
    assert!(read.contains("The recording of this dictation"));
    click(&mut rt, &key(5, "play"));
    click(&mut rt, &key(6, "play"));
    assert_eq!(
        reported(&actions),
        vec![
            act(RunLogAction::Play(EntryId(5))),
            act(RunLogAction::StopPlayback)
        ]
    );
}

#[test]
fn each_action_reports_its_entry() {
    let (mut rt, actions) = run_log(on(every_kind()));
    let read = spoken(&rt);
    for name in [
        "Transcribe again",
        "Replaces the text. Nothing is pasted.",
        "Copy",
        "Delete",
    ] {
        assert!(read.contains(name), "{name}");
    }
    click(&mut rt, &key(4, "retry"));
    click(&mut rt, &key(4, "copy"));
    click(&mut rt, &key(4, "delete"));
    click(&mut rt, &key(5, "copy"));
    assert_eq!(
        reported(&actions),
        vec![
            act(RunLogAction::Retry(EntryId(4))),
            act(RunLogAction::Copy(EntryId(4))),
            act(RunLogAction::Delete(EntryId(4))),
            act(RunLogAction::Copy(EntryId(5))),
        ]
    );
}

#[test]
fn an_entry_without_words_cannot_be_copied() {
    let (mut rt, actions) = run_log(on(every_kind()));
    rt.click(&key(3, "copy"));
    settle(&mut rt);
    assert!(reported(&actions).is_empty());
    click(&mut rt, &key(3, "retry"));
    assert_eq!(
        reported(&actions),
        vec![act(RunLogAction::Retry(EntryId(3)))],
        "its audio can still be transcribed again"
    );
}

#[test]
fn an_entry_being_transcribed_again_waits() {
    let (mut rt, actions) = run_log(on(every_kind()));
    assert!(spoken(&rt).contains("Transcribing again"));
    assert!(rt.find(&key(2, "retrying")).is_some());
    assert!(
        rt.find(&key(2, "details")).is_none(),
        "the bar takes the details' place"
    );
    for control in ["retry", "copy", "delete"] {
        rt.click(&key(2, control));
        settle(&mut rt);
    }
    assert!(reported(&actions).is_empty());
    click(&mut rt, &key(2, "play"));
    assert_eq!(
        reported(&actions),
        vec![act(RunLogAction::Play(EntryId(2)))],
        "its recording can still be played"
    );
}

#[test]
fn copy_says_copied_for_a_moment_on_the_windows_own_clock() {
    let (mut rt, actions) = run_log(on(every_kind()));
    // The main window's own poll, which is what the app registers.
    rt.poll = Some(sorello_ui::main_window::poll);
    assert!(!spoken(&rt).contains("Copied"));
    click(&mut rt, &key(4, "copy"));
    assert_eq!(
        reported(&actions),
        vec![act(RunLogAction::Copy(EntryId(4)))]
    );
    let read = spoken(&rt);
    assert_eq!(read.matches("Copied").count(), 1, "only the entry copied");
    rt.frame(1.2);
    rt.frame(0.0);
    assert!(spoken(&rt).contains("Copied"), "still within 1.4 s");
    rt.frame(0.3);
    rt.frame(0.0);
    assert!(!spoken(&rt).contains("Copied"), "back to Copy after 1.4 s");
}

#[test]
fn clear_all_asks_first() {
    let (mut rt, actions) = run_log(on(every_kind()));
    assert!(rt.find("run-log/clear-dialog").is_none());
    click(&mut rt, "run-log/clear-all");
    assert_eq!(reported(&actions), vec![act(RunLogAction::AskClearAll)]);
    assert!(
        rt.find("run-log/clear-dialog").is_none(),
        "the dialog is the value's, not the click's"
    );
}

fn confirming() -> RunLogValue {
    match on(every_kind()) {
        RunLogValue::On {
            entries,
            now,
            utc_offset,
            ..
        } => RunLogValue::On {
            entries,
            now,
            utc_offset,
            confirming_clear: true,
        },
        RunLogValue::Off => unreachable!(),
    }
}

#[test]
fn the_clear_dialog_says_what_is_lost_and_confirms() {
    let (mut rt, actions) = run_log(confirming());
    let read = spoken(&rt);
    assert!(read.contains("Clear the Run Log?"));
    assert!(read.contains(
        "Every dictation and its audio are deleted from this PC. This can\u{2019}t be undone."
    ));
    click(&mut rt, "run-log/clear-dialog/confirm");
    assert_eq!(reported(&actions), vec![act(RunLogAction::ConfirmClearAll)]);
}

#[test]
fn the_clear_dialog_is_dismissed_by_cancel_or_escape() {
    let (mut rt, actions) = run_log(confirming());
    click(&mut rt, "run-log/clear-dialog/cancel");
    assert_eq!(reported(&actions), vec![act(RunLogAction::DismissClearAll)]);
    rt.key(KeyEvent::from(Key::Escape));
    settle(&mut rt);
    assert_eq!(reported(&actions), vec![act(RunLogAction::DismissClearAll)]);
}

#[test]
fn the_list_is_the_values_until_the_app_replaces_it() {
    let (mut rt, actions) = run_log(on(every_kind()));
    click(&mut rt, &key(4, "delete"));
    assert_eq!(
        reported(&actions),
        vec![act(RunLogAction::Delete(EntryId(4)))]
    );
    assert!(rt.find(&key(4, "delete")).is_some(), "shown until replaced");
    let mut entries = every_kind();
    entries.retain(|e| e.id != EntryId(4));
    rt.update(|w, _| {
        w.set(with_run_log(on(entries)));
    });
    settle(&mut rt);
    assert!(rt.find(&key(4, "delete")).is_none());
    assert!(!spoken(&rt).contains("The five boxing wizards jump quickly."));
}

/// Focus comes back to Clear All… when its dialog closes, whether it was pressed with the pointer or the keyboard.
#[test]
fn focus_comes_back_to_clear_all_when_its_dialog_closes() {
    for by_click in [true, false] {
        let (mut rt, actions) = run_log(on(every_kind()));
        if by_click {
            click(&mut rt, "run-log/clear-all");
        } else {
            rt.update(|_, tx| tx.focus("run-log/clear-all", true));
            settle(&mut rt);
            rt.key(KeyEvent::from(Key::Text(" ".into())));
            settle(&mut rt);
        }
        assert_eq!(reported(&actions), vec![act(RunLogAction::AskClearAll)]);
        rt.update(|w, _| {
            let mut value = w.value().clone();
            value.run_log = confirming();
            w.set(value);
        });
        settle(&mut rt);
        click(&mut rt, "run-log/clear-dialog/cancel");
        assert_eq!(reported(&actions), vec![act(RunLogAction::DismissClearAll)]);
        rt.update(|w, _| {
            let mut value = w.value().clone();
            value.run_log = on(every_kind());
            w.set(value);
        });
        settle(&mut rt);
        assert_eq!(
            rt.presented_focus_key(),
            Some("run-log/clear-all"),
            "pressed by {}",
            if by_click { "a click" } else { "the keyboard" }
        );
    }
}
