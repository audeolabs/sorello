//! The Run Log: the last dictations, each to play, retry, copy or delete.
//!
//! The rows are built from the Run Log store's entries the way `sorello_ui::screens::run_log` says (its module
//! documentation); the times are worded by the UI from `now` and the offset (ruling U1).

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use sorello_core::RunLogOutcome;
use sorello_persistence::{LogEntry, LogEntryId, RunLogStore};
use sorello_ui::screens::run_log::{
    Activity, EntryId, Outcome, RunLogAction, RunLogRow, RunLogValue, Words,
};

use crate::effects::{DraftChange, Effect, SettingsChange};
use crate::facts::Facts;

/// What the Run Log shows: off when the user keeps none; otherwise the newest entries, at most the store's
/// capacity, with what each is doing now.
pub(crate) fn value(facts: &Facts) -> RunLogValue {
    if !facts.settings.keep_run_log {
        return RunLogValue::Off;
    }
    RunLogValue::On {
        entries: facts
            .run_log
            .iter()
            .take(RunLogStore::CAPACITY)
            .map(|entry| row(facts, entry))
            .collect(),
        now: seconds_since_epoch(facts.now),
        utc_offset: facts.utc_offset,
        confirming_clear: facts.drafts.confirming_clear,
    }
}

/// What an action on the Run Log asks for. An action on an entry the log no longer lists, and a Clear All confirmed
/// when it was not asked for, come from a row or a dialog drawn before the list changed: they ask for nothing.
pub(crate) fn effects(facts: &Facts, action: RunLogAction) -> Vec<Effect> {
    let listed = |id: EntryId| {
        let id = LogEntryId::new(id.0);
        facts
            .run_log
            .iter()
            .any(|entry| entry.id == id)
            .then_some(id)
    };
    let effect = match action {
        RunLogAction::Play(id) => listed(id).map(Effect::Play),
        RunLogAction::StopPlayback => Some(Effect::StopPlaying),
        RunLogAction::Retry(id) => listed(id).map(Effect::RunLogRetry),
        RunLogAction::Copy(id) => listed(id).map(Effect::CopyEntry),
        RunLogAction::Delete(id) => listed(id).map(Effect::RunLogDelete),
        RunLogAction::AskClearAll => Some(Effect::Draft(DraftChange::ConfirmingClear(true))),
        RunLogAction::ConfirmClearAll => {
            facts.drafts.confirming_clear.then_some(Effect::RunLogClear)
        }
        RunLogAction::DismissClearAll => Some(Effect::Draft(DraftChange::ConfirmingClear(false))),
        RunLogAction::TurnOn => Some(Effect::Settings(SettingsChange::KeepRunLog(true))),
    };
    effect.into_iter().collect()
}

/// The words an entry shows, which are also what its Copy copies (ruling A6): its text when that is not empty, else
/// what was heard (a command alone), else none.
pub(crate) fn words(entry: &LogEntry) -> Words {
    if !entry.text.is_empty() {
        Words::Text(entry.text.clone())
    } else if !entry.heard.is_empty() {
        Words::CommandOnly {
            heard: entry.heard.clone(),
        }
    } else {
        Words::None
    }
}

/// One entry as the screen shows it.
fn row(facts: &Facts, entry: &LogEntry) -> RunLogRow {
    let outcome = match entry.outcome {
        RunLogOutcome::Inserted => Outcome::Pasted,
        RunLogOutcome::LeftOnClipboard => Outcome::LeftOnClipboard,
        RunLogOutcome::InsertionFailed => Outcome::CouldNotPaste,
        RunLogOutcome::TranscriptionFailed => Outcome::CouldNotTranscribe,
    };
    // Playing wins over retrying, so the row's button stops the recording the user just started.
    let activity = if facts.drafts.playing.map(|playback| playback.entry) == Some(entry.id) {
        Activity::Playing
    } else if facts.drafts.retrying.contains(&entry.id) {
        Activity::Retrying
    } else {
        Activity::Idle
    };
    RunLogRow {
        id: EntryId(entry.id.get()),
        saved_at: seconds_since_epoch(entry.date),
        words: words(entry),
        outcome,
        duration_seconds: whole_seconds(entry.duration),
        activity,
    }
}

/// `time` in whole seconds since the Unix epoch, rounded down (so a moment before 1970 is a negative count), and
/// held within an `i64`.
fn seconds_since_epoch(time: SystemTime) -> i64 {
    match time.duration_since(UNIX_EPOCH) {
        Ok(after) => i64::try_from(after.as_secs()).unwrap_or(i64::MAX),
        Err(before) => {
            let before = before.duration();
            let whole = i64::try_from(before.as_secs()).unwrap_or(i64::MAX);
            let partial = i64::from(before.subsec_nanos() > 0);
            whole.saturating_add(partial).saturating_neg()
        }
    }
}

/// `length` to the nearest second, a half rounded up, held within a `u32`.
fn whole_seconds(length: Duration) -> u32 {
    let rounded = length.as_secs() + u64::from(length.subsec_millis() >= 500);
    u32::try_from(rounded).unwrap_or(u32::MAX)
}
