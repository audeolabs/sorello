//! Run Log (ui.md, 4.8 and 9): the page, its rows, the Clear All dialog, and the words of its times (ruling U1).
//! English only: the time's words live here so a translation replaces them in one place, though the order they
//! are put in (`3:30 PM`, `Nov 2`) is English's and would need the formatter's help too.

/// The title row's button, hidden when there is nothing to clear.
pub const CLEAR_ALL: &str = "Clear All\u{2026}";

/// The off state's title.
pub const OFF_TITLE: &str = "The Run Log is off";
/// The off state's sentence. Changed for Windows: "on this PC".
pub const OFF_SENTENCE: &str =
    "Dictations are not kept. Turn it on to keep the last 20, with their audio, on this PC.";
/// The off state's button.
pub const TURN_ON: &str = "Turn On";

/// The empty state's title.
pub const EMPTY_TITLE: &str = "No dictations yet";
/// The empty state's sentence.
pub const EMPTY_SENTENCE: &str = "Each dictation appears here with its audio, so you can play it, copy it, or transcribe it again.";

/// An entry with no words: nothing was heard, or transcription failed.
pub const NO_TEXT: &str = "No text";
/// What was heard for a command alone, in curly quotes.
pub fn heard(words: &str) -> String {
    format!("\u{201C}{words}\u{201D}")
}
/// Beside a command alone.
pub const COMMAND_ONLY: &str = "Only a command, nothing pasted";
/// In place of the details while an entry is transcribed again.
pub const TRANSCRIBING_AGAIN: &str = "Transcribing again\u{2026}";

/// The play button's name.
pub const PLAY: &str = "Play";
/// The play button's name while the entry plays.
pub const STOP: &str = "Stop";
/// The play button's description.
pub const PLAY_HELP: &str = "The recording of this dictation";
/// The retry button's name and tooltip.
pub const TRANSCRIBE_AGAIN: &str = "Transcribe again";
/// The retry button's description.
pub const TRANSCRIBE_AGAIN_HELP: &str = "Replaces the text. Nothing is pasted.";
/// The copy button's name and tooltip.
pub const COPY: &str = "Copy";
/// The copy button's name for a moment after it was pressed.
pub const COPIED: &str = "Copied";
/// The delete button's name and tooltip.
pub const DELETE: &str = "Delete";

/// An entry pasted at the cursor.
pub const PASTED: &str = "Pasted";
/// A command alone that went through.
pub const RETURN_PRESSED: &str = "Enter pressed";
/// An entry left on the clipboard.
pub const LEFT_ON_CLIPBOARD: &str = "Left on the clipboard";
/// An entry whose paste failed.
pub const COULD_NOT_PASTE: &str = "Couldn\u{2019}t paste";
/// An entry whose transcription failed.
pub const COULD_NOT_TRANSCRIBE: &str = "Couldn\u{2019}t transcribe";
/// Between the parts of an entry's details. Drawn, never read.
pub const SEPARATOR: &str = "\u{00B7}";
/// A recording's length as a screen reader says it ("0:03 long").
pub fn long(duration: &str) -> String {
    format!("{duration} long")
}

/// Under a minute ago, or in the future.
pub const JUST_NOW: &str = "Just now";
/// Under an hour ago, in whole minutes.
pub fn minutes_ago(minutes: i64) -> String {
    format!("{minutes} min ago")
}
/// The calendar day before today, with its time.
pub fn yesterday(time: &str) -> String {
    format!("Yesterday, {time}")
}
/// A weekday or a date, with its time.
pub fn day_and_time(day: &str, time: &str) -> String {
    format!("{day}, {time}")
}
/// A date: the month's abbreviation and the day ("Nov 2").
pub fn date(month: &str, day: u32) -> String {
    format!("{month} {day}")
}
/// A time of day on the 12-hour clock ("3:30 PM").
pub fn clock(hour: u32, minute: u32, meridiem: &str) -> String {
    format!("{hour}:{minute:02} {meridiem}")
}
/// Before noon.
pub const AM: &str = "AM";
/// From noon.
pub const PM: &str = "PM";
/// The weekdays, Sunday first.
pub const WEEKDAYS: [&str; 7] = [
    "Sunday",
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
];
/// The months' abbreviations, January first.
pub const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

/// The Clear All dialog's title.
pub const CLEAR_TITLE: &str = "Clear the Run Log?";
/// The Clear All dialog's sentence. Changed for Windows: "from this PC".
pub const CLEAR_SENTENCE: &str =
    "Every dictation and its audio are deleted from this PC. This can\u{2019}t be undone.";
/// The Clear All dialog's way out.
pub const CANCEL: &str = "Cancel";
/// The Clear All dialog's confirmation.
pub const CLEAR_ALL_CONFIRM: &str = "Clear All";
