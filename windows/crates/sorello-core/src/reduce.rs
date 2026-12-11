//! The dictation state machine. One pure function decides every change to [`SessionState`] and returns the work to
//! do. It reads no clock, draws no random number and calls no port, so it can be tested event by event.

use std::time::{Duration, Instant};

use crate::event::{
    CaptureReport, DictationEnding, InsertionReport, InsertionRequest, RunLogEntry, RunLogOutcome,
    SessionEffect, SessionEvent,
};
use crate::ids::{DictationId, NoticeId, ReplayId, TimerId};
use crate::notice::{Notice, NoticeMessage};
use crate::settings::{DoubleTap, SessionSettings};
use crate::state::{
    AfterStart, Capture, DrainTimer, Enrolment, HoldKey, Inserting, Keys, LiveDictation,
    MicrophoneState, Output, Phase, PipelineItem, SessionState, TapArm, TapRole, take_next,
};
use crate::timing;
use crate::vocabulary::{
    CaptureFailure, EngineReadiness, InsertionOutcome, ReleaseOrigin, SpeechFailure, Trigger,
    TriggerMode,
};

/// At most this many dictations exist at once: the one recording, the pipeline and the one being inserted (rule 1).
pub const MAXIMUM_DICTATIONS: usize = 3;

/// Applies one event to the state and returns the effects to perform, in order.
///
/// An event that names a dictation the state does not hold, a timer that is not armed, or a replay that does not
/// own the output is dropped before any rule runs: it changes nothing and returns nothing. Every other event is
/// applied, and then, whatever it was, the oldest dictation is inserted if it is ready and the output is free.
pub fn reduce(
    state: &mut SessionState,
    event: SessionEvent,
    settings: &SessionSettings,
) -> Vec<SessionEffect> {
    if !is_current(state, &event) {
        return Vec::new();
    }
    let mut step = Step {
        state,
        settings,
        effects: Vec::new(),
    };
    if settings.double_tap == DoubleTap::Off {
        // Rule 5: off, the double tap forgets its arm and the hold in progress. A toggle recording, a hands-free one
        // included, is not part of the double tap and is left as it is.
        step.state.tap = None;
        step.withdraw(Withdrawal::Enrolment);
    }
    step.apply(event);
    step.insert_ready_head();
    step.effects
}

/// Whether the shortcut adapter consumes the Escape that produced `effects`: only when it cancelled something
/// (rule 6), which is exactly when it discarded a dictation.
pub fn escape_consumed(effects: &[SessionEffect]) -> bool {
    effects
        .iter()
        .any(|effect| matches!(effect, SessionEffect::Discard(_)))
}

/// The one place stale events are recognised.
fn is_current(state: &SessionState, event: &SessionEvent) -> bool {
    match event {
        SessionEvent::Capture(id, _)
        | SessionEvent::Transcript(id, _)
        | SessionEvent::Insertion(id, _) => state.holds(*id),
        SessionEvent::Timer(timer) => state.is_armed(*timer),
        SessionEvent::Reinsertion(replay, _) => state.output == Output::Replaying(*replay),
        SessionEvent::Trigger { .. } | SessionEvent::Engine(_) | SessionEvent::ForgetLast => true,
    }
}

/// How much of the double tap a hold in progress gives up (rule 5).
#[derive(Clone, Copy, PartialEq, Eq)]
enum Withdrawal {
    /// Another trigger arrived: it can no longer arm the double tap, but a quick release still discards it.
    Arming,
    /// The double tap is off: it leaves the double tap altogether and is released like any other hold.
    Enrolment,
}

/// One application of the rules: the state being changed and the effects collected so far.
struct Step<'a> {
    state: &'a mut SessionState,
    settings: &'a SessionSettings,
    effects: Vec<SessionEffect>,
}

impl Step<'_> {
    fn emit(&mut self, effect: SessionEffect) {
        self.effects.push(effect);
    }

    /// Rule 8, after every event: whenever the output is free and the oldest item is ready, insert it.
    fn insert_ready_head(&mut self) {
        let head_ready = matches!(
            self.state.pipeline.first(),
            Some(PipelineItem {
                phase: Phase::Ready(_),
                ..
            })
        );
        if self.state.output != Output::Free || !head_ready {
            return;
        }
        let head = self.state.pipeline.remove(0);
        let Phase::Ready(transcript) = head.phase else {
            return;
        };
        self.emit(SessionEffect::Insert(InsertionRequest {
            id: head.id,
            transcript: transcript.clone(),
            style: head.style,
            restore_clipboard: self.settings.restore_clipboard,
        }));
        self.state.output = Output::Inserting(Inserting {
            id: head.id,
            style: head.style,
            transcript,
        });
    }

    fn apply(&mut self, event: SessionEvent) {
        match event {
            SessionEvent::Trigger { trigger, at } => self.trigger(trigger, at),
            SessionEvent::Capture(id, report) => self.capture(id, report),
            SessionEvent::Transcript(id, result) => self.transcript(id, result),
            SessionEvent::Insertion(id, report) => self.insertion(id, report),
            SessionEvent::Reinsertion(_, outcome) => {
                // Rule 11: a replay is not recorded. Its report frees the output, and says so when the text did not
                // reach the cursor.
                self.state.output = Output::Free;
                match outcome {
                    InsertionOutcome::LeftOnClipboard(reason) => {
                        self.show(NoticeMessage::LeftOnClipboard(reason))
                    }
                    InsertionOutcome::Failed(failure) => {
                        self.show(NoticeMessage::InsertionFailed(failure))
                    }
                    InsertionOutcome::Inserted | InsertionOutcome::NothingToInsert => {}
                }
            }
            SessionEvent::Timer(timer) => self.fire(timer),
            // Rule 10: an engine that fails while a dictation records does not interrupt it.
            SessionEvent::Engine(readiness) => self.state.engine = readiness,
            SessionEvent::ForgetLast => self.state.last_text = None,
        }
    }

    // MARK: Capture, transcript and insertion reports

    /// Rules 3, 4 and 10.
    fn capture(&mut self, id: DictationId, report: CaptureReport) {
        match self.state.capture {
            Capture::Starting { live, then } if live.id == id => {
                match report {
                    CaptureReport::Started => {
                        self.state.microphone = MicrophoneState::Opened;
                        self.emit(SessionEffect::CancelTimer(TimerId::CaptureStart(id)));
                        match then {
                            AfterStart::Stop => self.drain(live, Limit::NotArmed),
                            AfterStart::Record => {
                                self.state.capture = Capture::Recording(live);
                                self.emit(SessionEffect::SetTimer(
                                    TimerId::CaptureLimit(id),
                                    timing::CAPTURE_LIMIT,
                                ));
                            }
                        }
                    }
                    CaptureReport::Failed(failure) => {
                        if failure == CaptureFailure::AccessDenied {
                            self.state.microphone = MicrophoneState::Denied;
                        }
                        self.discard_live(None);
                        self.show(if failure == CaptureFailure::AccessDenied {
                            NoticeMessage::MicrophoneDenied
                        } else {
                            NoticeMessage::MicrophoneUnavailable
                        });
                    }
                    // A capture reports that it started before anything else. Should one of these come first, the
                    // start timer still ends the dictation.
                    CaptureReport::Stalled
                    | CaptureReport::Interrupted
                    | CaptureReport::Ended { .. } => {}
                }
                return;
            }
            Capture::Recording(live) if live.id == id => {
                match report {
                    CaptureReport::Started => {}
                    CaptureReport::Stalled
                    | CaptureReport::Interrupted
                    | CaptureReport::Failed(_) => {
                        self.stop(live, None);
                    }
                    CaptureReport::Ended { audio } => {
                        // The capture ended without being asked to. It has nothing more to deliver, so the dictation
                        // goes straight on to its transcript.
                        self.emit(SessionEffect::StopCapture(id));
                        self.emit(SessionEffect::CancelTimer(TimerId::CaptureLimit(id)));
                        self.state.capture = Capture::Idle;
                        self.state.pipeline.push(PipelineItem {
                            id,
                            style: live.style(),
                            phase: Phase::Draining(DrainTimer::Fired),
                        });
                        self.capture_ended(self.state.pipeline.len() - 1, audio);
                    }
                }
                return;
            }
            Capture::Idle | Capture::Starting { .. } | Capture::Recording(_) => {}
        }
        // Rule 4: only the capture's end finishes a draining dictation. A capture event for a dictation that is not
        // starting, recording or draining does nothing.
        let CaptureReport::Ended { audio } = report else {
            return;
        };
        let Some(index) = self.state.pipeline.iter().position(|item| item.id == id) else {
            return;
        };
        let Phase::Draining(timer) = self.state.pipeline[index].phase else {
            return;
        };
        if timer == DrainTimer::Armed {
            self.emit(SessionEffect::CancelTimer(TimerId::CaptureDrain(id)));
        }
        self.capture_ended(index, audio);
    }

    /// Rule 4: the dictation at `index` has all its audio. Too little is a tap, discarded without a word.
    fn capture_ended(&mut self, index: usize, audio: Duration) {
        let id = self.state.pipeline[index].id;
        if audio < timing::MINIMUM_AUDIO {
            self.state.pipeline.remove(index);
            self.emit(SessionEffect::Discard(id));
            self.complete(id, DictationEnding::Discarded);
        } else {
            self.state.pipeline[index].phase = Phase::Transcribing { audio };
            self.emit(SessionEffect::FinishStream(id));
        }
    }

    /// Rules 8 and 10.
    fn transcript(&mut self, id: DictationId, result: Result<String, SpeechFailure>) {
        let Some(index) = self.state.pipeline.iter().position(|item| item.id == id) else {
            return;
        };
        let Phase::Transcribing { audio } = self.state.pipeline[index].phase else {
            return;
        };
        match result {
            Ok(text) if is_blank(&text) => {
                self.state.pipeline.remove(index);
                if audio >= timing::NOTHING_HEARD_AFTER {
                    self.show(NoticeMessage::NothingHeard);
                }
                self.complete(id, DictationEnding::NothingHeard);
            }
            Ok(text) => self.state.pipeline[index].phase = Phase::Ready(text),
            Err(failure) => {
                self.state.pipeline.remove(index);
                self.emit(SessionEffect::Record(RunLogEntry {
                    dictation: id,
                    heard: String::new(),
                    text: String::new(),
                    outcome: RunLogOutcome::TranscriptionFailed,
                }));
                self.show(NoticeMessage::TranscriptionFailed);
                self.complete(id, DictationEnding::TranscriptionFailed(failure));
            }
        }
    }

    /// Rule 9. Whatever the outcome, the dictation leaves, and nothing is posted for it again.
    fn insertion(&mut self, id: DictationId, report: InsertionReport) {
        let Output::Inserting(item) = &self.state.output else {
            return;
        };
        if item.id != id {
            return;
        }
        let heard = item.transcript.clone();
        self.state.output = Output::Free;
        let text = report
            .composed
            .map(|composed| composed.text)
            .unwrap_or_default();
        let entry = |outcome| RunLogEntry {
            dictation: id,
            heard: heard.clone(),
            text: text.clone(),
            outcome,
        };
        match report.outcome {
            InsertionOutcome::Inserted => {
                self.emit(SessionEffect::Record(entry(RunLogOutcome::Inserted)));
                self.remember(&text);
            }
            InsertionOutcome::LeftOnClipboard(reason) => {
                self.emit(SessionEffect::Record(entry(RunLogOutcome::LeftOnClipboard)));
                self.remember(&text);
                self.show(NoticeMessage::LeftOnClipboard(reason));
            }
            InsertionOutcome::NothingToInsert => {}
            InsertionOutcome::Failed(failure) => {
                self.emit(SessionEffect::Record(entry(RunLogOutcome::InsertionFailed)));
                self.show(NoticeMessage::InsertionFailed(failure));
            }
        }
        self.complete(id, DictationEnding::Insertion(report.outcome));
    }

    /// A dictation that only pressed Enter leaves the remembered text as it was.
    fn remember(&mut self, text: &str) {
        if !text.is_empty() {
            self.state.last_text = Some(text.to_owned());
        }
    }

    /// Only armed timers get here (see `is_current`).
    fn fire(&mut self, timer: TimerId) {
        match timer {
            TimerId::CaptureStart(_) => {
                // Rule 10.
                self.discard_live(Some(timer));
                self.show(NoticeMessage::MicrophoneUnavailable);
            }
            TimerId::CaptureLimit(_) => {
                // Rule 4.
                if let Capture::Recording(live) = self.state.capture {
                    self.stop(live, Some(timer));
                }
            }
            TimerId::CaptureDrain(id) => {
                // Rule 4: abort only. The capture still delivers what it had, then reports its end.
                if let Some(item) = self.state.pipeline.iter_mut().find(|item| item.id == id) {
                    item.phase = Phase::Draining(DrainTimer::Fired);
                    self.emit(SessionEffect::AbortCapture(id));
                }
            }
            TimerId::Notice(_) => self.state.notice = None,
        }
    }

    // MARK: Triggers

    fn trigger(&mut self, trigger: Trigger, at: Instant) {
        // Rule 5: every trigger uses up or clears the arm; a hold press may use it, a quick release may set it.
        let arm = self.state.tap.take();
        if !matches!(trigger, Trigger::HoldReleased(_)) {
            self.withdraw(Withdrawal::Arming);
        }
        match trigger {
            Trigger::HoldPressed => self.hold_pressed(at, arm),
            Trigger::TogglePressed => self.toggle_pressed(at),
            Trigger::HoldReleased(origin) => self.hold_released(origin, at),
            Trigger::HoldAbandoned => self.hold_abandoned(),
            Trigger::CancelPressed | Trigger::PillCancelClicked => self.cancel(),
            Trigger::PillStopClicked => {
                // Rule 4: the pill is Stop in toggle mode only.
                if let Some(live) = self.state.capture.live()
                    && live.mode() == TriggerMode::Toggle
                {
                    self.request_stop();
                }
            }
            Trigger::PasteAgainPressed => self.paste_again(),
            Trigger::SystemInterrupted => self.system_interrupted(),
        }
    }

    /// Rule 5: a hold in progress gives up some or all of its part in the double tap.
    fn withdraw(&mut self, withdrawal: Withdrawal) {
        let Some(live) = self.state.capture.live_mut() else {
            return;
        };
        live.keys = match (live.keys, withdrawal) {
            (Keys::Hold(TapRole::Arming), Withdrawal::Arming) => Keys::Hold(TapRole::Enrolled),
            (Keys::Hold(_), Withdrawal::Enrolment) => Keys::Hold(TapRole::Outside),
            (Keys::PromptHold(_), Withdrawal::Enrolment) => Keys::PromptHold(Enrolment::Outside),
            (keys, _) => keys,
        };
    }

    fn hold_pressed(&mut self, at: Instant, arm: Option<TapArm>) {
        match self.state.capture.live_mut() {
            None => self.start(TriggerMode::Hold, at, arm),
            // Rule 5: during a toggle recording the press starts nothing; it is remembered, so that its release can
            // stop the recording. Rule 7: a hold cannot be pressed twice.
            Some(live) => {
                if let Keys::Toggle(_) = live.keys {
                    live.keys = Keys::Toggle(Some(HoldKey::Stopping));
                }
            }
        }
    }

    fn toggle_pressed(&mut self, at: Instant) {
        match self.state.capture.live() {
            None => self.start(TriggerMode::Toggle, at, None),
            // Rule 7: a toggle press during a hold recording is ignored.
            Some(live) if live.mode() == TriggerMode::Toggle => self.request_stop(),
            Some(_) => {}
        }
    }

    fn hold_released(&mut self, origin: ReleaseOrigin, at: Instant) {
        let Some(live) = self.state.capture.live().copied() else {
            // Rule 7: no hold in progress, so a key still down after the limit starts nothing.
            return;
        };
        let quick = at.saturating_duration_since(live.press_time) < timing::TAP_HOLD;
        match live.keys {
            Keys::Hold(role) if role != TapRole::Outside && quick => {
                // Rule 5: a tap. It is discarded whether it was starting or recording.
                self.discard_live(None);
                if role == TapRole::Arming && origin == ReleaseOrigin::KeyUp {
                    self.state.tap = Some(TapArm { release_time: at });
                }
            }
            Keys::PromptHold(Enrolment::Enrolled) if quick => self.discard_live(None),
            Keys::Hold(_) | Keys::PromptHold(_) => self.request_stop(),
            Keys::Toggle(Some(HoldKey::Stopping)) if origin == ReleaseOrigin::KeyUp => {
                // Rule 5: Hold to Talk tapped during a toggle recording stops it, at the release.
                self.set_hold_key(None);
                self.request_stop();
            }
            // Rule 5: the press that started a hands-free recording coming up, or a press that ended without a
            // genuine release. The recording goes on.
            Keys::Toggle(Some(_)) => self.set_hold_key(None),
            // Rule 7: no press of Hold to Talk belongs to this recording.
            Keys::Toggle(None) => {}
        }
    }

    fn hold_abandoned(&mut self) {
        let Some(live) = self.state.capture.live().copied() else {
            return;
        };
        match live.keys {
            // Rules 5 and 7: the press that started the dictation was the start of a chord. Discard it like a
            // cancel, with no notice.
            Keys::Hold(_) | Keys::PromptHold(_) | Keys::Toggle(Some(HoldKey::Starting)) => {
                self.discard_live(None)
            }
            // Rule 5: a press during a toggle recording that turned out to be a chord stops nothing.
            Keys::Toggle(Some(HoldKey::Stopping)) => self.set_hold_key(None),
            Keys::Toggle(None) => {}
        }
    }

    fn set_hold_key(&mut self, key: Option<HoldKey>) {
        if let Some(live) = self.state.capture.live_mut() {
            live.keys = Keys::Toggle(key);
        }
    }

    /// Rule 6.
    fn cancel(&mut self) {
        if self.state.capture.live().is_some() {
            self.discard_live(None);
        } else {
            self.discard_pipeline();
        }
    }

    /// Rule 11.
    fn paste_again(&mut self) {
        let idle = self.state.capture == Capture::Idle
            && self.state.pipeline.is_empty()
            && self.state.output == Output::Free;
        let Some(text) = self.state.last_text.clone().filter(|_| idle) else {
            return;
        };
        let replay = ReplayId::new(take_next(&mut self.state.next_replay));
        self.state.output = Output::Replaying(replay);
        self.emit(SessionEffect::Reinsert {
            replay,
            text,
            restore_clipboard: self.settings.restore_clipboard,
        });
    }

    /// Rule 7: stop a recording in either mode, discard one still starting.
    fn system_interrupted(&mut self) {
        match self.state.capture {
            Capture::Starting { .. } => self.discard_live(None),
            Capture::Recording(live) => self.stop(live, None),
            Capture::Idle => {}
        }
    }

    // MARK: Starting and stopping

    /// Rules 1 and 5 for a press while the microphone is free.
    fn start(&mut self, mode: TriggerMode, at: Instant, arm: Option<TapArm>) {
        // Nothing at all in progress: the microphone is free (it is, to get here), and nothing waits or inserts.
        let nothing_in_progress =
            self.state.pipeline.is_empty() && self.state.output == Output::Free;
        if !self.admits_start() {
            return;
        }
        let keys = match mode {
            TriggerMode::Toggle => Keys::Toggle(None),
            TriggerMode::Hold => {
                let double_tap = self.settings.double_tap;
                let second_press = double_tap != DoubleTap::Off
                    && nothing_in_progress
                    && arm.is_some_and(|arm| arm.admits(at));
                match double_tap {
                    // Rule 5: a hands-free dictation is a toggle recording whose starting press is still down.
                    DoubleTap::HandsFree if second_press => Keys::Toggle(Some(HoldKey::Starting)),
                    // Rule 5: a prompt is a hold in prompt style. A quick release discards it but never arms a tap.
                    DoubleTap::Prompt if second_press => Keys::PromptHold(Enrolment::Enrolled),
                    // Rule 5: a first press. Only from idle can its quick release arm the double tap.
                    DoubleTap::Off => Keys::Hold(TapRole::Outside),
                    DoubleTap::HandsFree | DoubleTap::Prompt if nothing_in_progress => {
                        Keys::Hold(TapRole::Arming)
                    }
                    DoubleTap::HandsFree | DoubleTap::Prompt => Keys::Hold(TapRole::Enrolled),
                }
            }
        };
        self.begin(keys, at);
    }

    /// Rule 1's refusals. Shows the notice and returns false when a dictation may not start.
    fn admits_start(&mut self) -> bool {
        if self.state.dictation_count() >= MAXIMUM_DICTATIONS {
            self.show(NoticeMessage::Busy);
            return false;
        }
        if let EngineReadiness::Failed(failure) = self.state.engine {
            self.show(NoticeMessage::EngineFailed(failure));
            return false;
        }
        true
    }

    /// Rule 1: allocate the id and ask for the stream and the microphone. Starting dismisses the notice (rule 12).
    fn begin(&mut self, keys: Keys, press_time: Instant) {
        let id = DictationId::new(take_next(&mut self.state.next_dictation));
        self.dismiss_notice();
        self.state.capture = Capture::Starting {
            live: LiveDictation {
                id,
                press_time,
                keys,
            },
            then: AfterStart::Record,
        };
        self.emit(SessionEffect::Begin {
            id,
            microphone: self.settings.microphone.clone(),
        });
        self.emit(SessionEffect::SetTimer(
            TimerId::CaptureStart(id),
            timing::CAPTURE_START,
        ));
    }

    /// A stop asked for by the user: applied now while recording, remembered while starting (rule 3).
    fn request_stop(&mut self) {
        match &mut self.state.capture {
            Capture::Starting { then, .. } => *then = AfterStart::Stop,
            Capture::Recording(live) => {
                let live = *live;
                self.stop(live, None);
            }
            Capture::Idle => {}
        }
    }

    /// Rule 4 for a recording dictation. The limit timer is cancelled unless it is the one firing.
    fn stop(&mut self, live: LiveDictation, fired: Option<TimerId>) {
        let limit = TimerId::CaptureLimit(live.id);
        self.drain(
            live,
            if fired == Some(limit) {
                Limit::NotArmed
            } else {
                Limit::Armed
            },
        );
    }

    /// Rule 4: ask the capture to finish, give it 2 s, and free the microphone slot at once.
    fn drain(&mut self, live: LiveDictation, limit: Limit) {
        self.emit(SessionEffect::StopCapture(live.id));
        if limit == Limit::Armed {
            self.emit(SessionEffect::CancelTimer(TimerId::CaptureLimit(live.id)));
        }
        self.emit(SessionEffect::SetTimer(
            TimerId::CaptureDrain(live.id),
            timing::CAPTURE_DRAIN,
        ));
        self.state.pipeline.push(PipelineItem {
            id: live.id,
            style: live.style(),
            phase: Phase::Draining(DrainTimer::Armed),
        });
        self.state.capture = Capture::Idle;
    }

    /// Throws away the dictation holding the microphone and cancels its phase's timer, unless that timer is the one
    /// firing now.
    fn discard_live(&mut self, fired: Option<TimerId>) {
        let (id, phase_timer) = match self.state.capture {
            Capture::Starting { live, .. } => (live.id, TimerId::CaptureStart(live.id)),
            Capture::Recording(live) => (live.id, TimerId::CaptureLimit(live.id)),
            Capture::Idle => return,
        };
        if fired != Some(phase_timer) {
            self.emit(SessionEffect::CancelTimer(phase_timer));
        }
        self.state.capture = Capture::Idle;
        self.emit(SessionEffect::Discard(id));
        self.complete(id, DictationEnding::Discarded);
    }

    /// Rule 6: every pipeline item is discarded, draining ones included. The dictation being inserted is not in the
    /// pipeline, so a paste is never retracted.
    fn discard_pipeline(&mut self) {
        for item in std::mem::take(&mut self.state.pipeline) {
            if item.phase == Phase::Draining(DrainTimer::Armed) {
                self.emit(SessionEffect::CancelTimer(TimerId::CaptureDrain(item.id)));
            }
            self.emit(SessionEffect::Discard(item.id));
            self.complete(item.id, DictationEnding::Discarded);
        }
    }

    fn complete(&mut self, id: DictationId, ending: DictationEnding) {
        self.emit(SessionEffect::Complete(id, ending));
    }

    // MARK: Notices

    /// Rule 12: one notice at a time, each with its own timer.
    fn show(&mut self, message: NoticeMessage) {
        self.dismiss_notice();
        let id = NoticeId::new(take_next(&mut self.state.next_notice));
        self.state.notice = Some(Notice { id, message });
        self.emit(SessionEffect::SetTimer(
            TimerId::Notice(id),
            message.kind().lifetime(),
        ));
    }

    fn dismiss_notice(&mut self) {
        if let Some(notice) = self.state.notice.take() {
            self.emit(SessionEffect::CancelTimer(TimerId::Notice(notice.id)));
        }
    }
}

/// Rule 8: whether a transcript has nothing in it. Blank is what the Mac's `whitespacesAndNewlines` trims, so the
/// same transcript is blank in both apps: Unicode `White_Space`, which `char::is_whitespace` tests, and also the
/// zero width space (U+200B), which Foundation counts and `White_Space` does not.
fn is_blank(text: &str) -> bool {
    text.chars()
        .all(|character| character.is_whitespace() || character == '\u{200b}')
}

/// Whether a dictation leaving the microphone has a limit timer to cancel.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Limit {
    /// It is recording and the limit is not what stopped it.
    Armed,
    /// It never recorded (stopped as it started), or the limit timer is what fired.
    NotArmed,
}
