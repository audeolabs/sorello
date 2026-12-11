//! The runtime: owns the session's state on one thread, feeds events to `reduce`, performs the effects through the
//! ports, and turns what the ports report into events. It decides nothing itself.

use std::collections::HashMap;
use std::fmt;
use std::mem;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

use crate::diagnostics::{Diagnostics, DroppedHandle, SessionDiagnostic};
use crate::event::{CaptureReport, SessionEffect, SessionEvent};
use crate::handles::{AudioChunk, InsertionTicket, StartingFeed, TranscriptReply};
use crate::ids::{DictationId, TimerId};
use crate::input::{CaptureInput, Inbox, Input};
use crate::ports::{CaptureHandle, Ports, RunLogDraft, SpeechStream, TextRules};
use crate::reduce::{escape_consumed, reduce};
use crate::settings::SessionSettings;
use crate::state::SessionState;
use crate::timing;
use crate::view::SessionView;
use crate::vocabulary::{EngineReadiness, Trigger};

/// One sample at 16 kHz lasts 62.5 µs.
const NANOS_PER_SAMPLE: u64 = 62_500;

/// The session, as one thread runs it.
///
/// The composition builds it with [`Runtime::new`], takes a [`SessionHandle`] for every other thread, and moves it
/// onto the session thread, which calls [`Runtime::run`]. Tests drive the same object directly with
/// [`Runtime::trigger`] and [`Runtime::pump`], giving it the time it is: that is the manual clock.
///
/// Every port call it makes returns without waiting; its only blocking call is the wait on its own channel in
/// `run`. Cleanup never depends on whether an event was stale: a dictation's capture handle, stream and recording
/// live in its entry here, and every way the dictation leaves drops that entry.
pub struct Runtime {
    state: SessionState,
    settings: SessionSettings,
    rules: Arc<dyn TextRules>,
    ports: Ports,
    diagnostics: Diagnostics,
    inbox: Inbox,
    inputs: Receiver<Input>,
    work: HashMap<DictationId, Work>,
    timers: Vec<Armed>,
    timers_armed: u64,
    levels: LevelFollow,
    shown: Option<SessionView>,
    life: Life,
}

/// Where the session is in its life.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Life {
    Running,
    /// Shut down, but still listening until `until` for the report of the paste under way, so that its Run Log
    /// entry is recorded. Nothing else is handled.
    Closing {
        id: DictationId,
        until: Instant,
    },
    Closed,
}

/// What the runtime holds for one dictation while it exists.
struct Work {
    /// The text rules in force when it began.
    rules: Arc<dyn TextRules>,
    /// `None` once aborted or ended.
    capture: Option<Box<dyn CaptureHandle>>,
    /// `None` only while the session waits, after shutdown, for this dictation's paste to report.
    stream: Option<Box<dyn SpeechStream>>,
    /// Every sample appended, for the Run Log.
    recording: Vec<f32>,
    capture_ended: bool,
}

/// An armed timer. `order` breaks ties between equal deadlines: the one armed first fires first.
struct Armed {
    deadline: Instant,
    order: u64,
    timer: TimerId,
}

/// Which dictation the level sink follows, and whether it is still hearing it.
#[derive(Default)]
struct LevelFollow {
    owner: Option<DictationId>,
    live: bool,
}

impl Runtime {
    /// A session at launch over these ports, with the user's settings and text rules as they are now. Calls no
    /// port: the first view is shown by the first `trigger`, `pump` or `run`.
    pub fn new(
        ports: Ports,
        settings: SessionSettings,
        rules: Arc<dyn TextRules>,
        diagnostics: Diagnostics,
    ) -> Self {
        let (sender, inputs) = mpsc::channel();
        Self {
            state: SessionState::new(),
            settings,
            rules,
            ports,
            diagnostics,
            inbox: Inbox::new(sender),
            inputs,
            work: HashMap::new(),
            timers: Vec::new(),
            timers_armed: 0,
            levels: LevelFollow::default(),
            shown: None,
            life: Life::Running,
        }
    }

    /// A handle for other threads to reach this session through. Cloneable; it outlives the session harmlessly.
    pub fn handle(&self) -> SessionHandle {
        SessionHandle {
            inbox: self.inbox.clone(),
        }
    }

    /// A trigger that happened at `at`, handled now, as if it had been queued: the inputs already queued are
    /// handled first, then the trigger, then the timers due by `now`. Returns whether the trigger discarded a
    /// dictation, the answer Escape is swallowed by. After shutdown, does nothing and returns false.
    pub fn trigger(&mut self, trigger: Trigger, at: Instant, now: Instant) -> bool {
        self.drain(now);
        if self.life != Life::Running {
            return false;
        }
        let effects = reduce(
            &mut self.state,
            SessionEvent::Trigger { trigger, at },
            &self.settings,
        );
        let answer = escape_consumed(&effects);
        self.perform_all(effects, now);
        self.fire_due(now);
        self.show_view();
        answer
    }

    /// Handles every input already queued, in order, then fires every timer due at or before `now`, earliest
    /// deadline first. Never blocks. After shutdown it handles only the report of the paste under way, until that
    /// report or [`PASTE_AT_QUIT`](timing::PASTE_AT_QUIT) after the shutdown, whichever comes first, and drops
    /// whatever else is queued.
    pub fn pump(&mut self, now: Instant) {
        self.drain(now);
        if let Life::Closing { until, .. } = self.life
            && now >= until
        {
            self.close();
        }
        self.fire_due(now);
        self.show_view();
    }

    /// The earliest deadline among the armed timers, if any.
    pub fn next_deadline(&self) -> Option<Instant> {
        self.timers.iter().map(|armed| armed.deadline).min()
    }

    /// The session's state, for tests and for nothing else: the drawing goes through the view sink.
    pub const fn state(&self) -> &SessionState {
        &self.state
    }

    /// Whether [`SessionHandle::shutdown`] has been handled.
    pub const fn is_shut_down(&self) -> bool {
        !matches!(self.life, Life::Running)
    }

    /// The session thread's loop: wait for an input or the next deadline, pump, and repeat until shutdown is
    /// handled and the paste under way, if any, has reported or been given up on. Reads the real clock; the only
    /// blocking call is the wait on its own channel.
    pub fn run(mut self) {
        self.pump(Instant::now());
        loop {
            let deadline = match self.life {
                Life::Running => self.next_deadline(),
                Life::Closing { until, .. } => Some(until),
                Life::Closed => break,
            };
            let received = match deadline {
                Some(deadline) => match self
                    .inputs
                    .recv_timeout(deadline.saturating_duration_since(Instant::now()))
                {
                    Ok(input) => Some(input),
                    Err(RecvTimeoutError::Timeout) => None,
                    Err(RecvTimeoutError::Disconnected) => break,
                },
                // The runtime holds a sender of its own, so this waits until an input comes.
                None => match self.inputs.recv() {
                    Ok(input) => Some(input),
                    Err(_) => break,
                },
            };
            let now = Instant::now();
            if let Some(input) = received {
                self.apply(input, now);
            }
            self.pump(now);
        }
    }

    // MARK: Inputs

    fn drain(&mut self, now: Instant) {
        while let Ok(input) = self.inputs.try_recv() {
            self.apply(input, now);
        }
    }

    fn apply(&mut self, input: Input, now: Instant) {
        match self.life {
            Life::Running => {}
            // Only the paste under way is still heard. Dropping an Escape's reply answers it with false at once.
            Life::Closing { id, .. } => {
                match input {
                    Input::Dropped(handle @ DroppedHandle::DictationTicket(dropped))
                        if dropped == id =>
                    {
                        self.diagnostics
                            .record(SessionDiagnostic::HandleDropped(handle));
                    }
                    Input::Insertion(reported, report) if reported == id => {
                        self.dispatch(SessionEvent::Insertion(reported, report), now);
                        self.close();
                    }
                    _ => {}
                }
                return;
            }
            Life::Closed => return,
        }
        match input {
            Input::Trigger { trigger, at } => {
                self.dispatch(SessionEvent::Trigger { trigger, at }, now)
            }
            Input::RememberedText { reply } => {
                // A full channel means the asker gave up waiting; the answer is no longer wanted.
                let _ = reply.try_send(self.state.last_text().map(str::to_owned));
            }
            Input::Escape { at, reply } => {
                let trigger = SessionEvent::Trigger {
                    trigger: Trigger::CancelPressed,
                    at,
                };
                let effects = reduce(&mut self.state, trigger, &self.settings);
                // The answer goes before the work: the keyboard hook is waiting for it. A full channel means the
                // hook gave up waiting, and the answer is no longer wanted.
                let _ = reply.try_send(escape_consumed(&effects));
                self.perform_all(effects, now);
            }
            Input::Capture(id, CaptureInput::Audio(chunk)) => self.audio(id, &chunk),
            Input::Capture(id, CaptureInput::End) => self.capture_ended(id, now),
            Input::Capture(id, CaptureInput::Started) => {
                self.dispatch(capture(id, CaptureReport::Started), now)
            }
            Input::Capture(id, CaptureInput::Failed(failure)) => {
                self.dispatch(capture(id, CaptureReport::Failed(failure)), now);
            }
            Input::Capture(id, CaptureInput::Stalled) => {
                self.dispatch(capture(id, CaptureReport::Stalled), now)
            }
            Input::Capture(id, CaptureInput::Interrupted) => {
                self.dispatch(capture(id, CaptureReport::Interrupted), now);
            }
            Input::Transcript(id, result) => {
                self.dispatch(SessionEvent::Transcript(id, result), now)
            }
            Input::Insertion(id, report) => self.dispatch(SessionEvent::Insertion(id, report), now),
            Input::Reinsertion(replay, outcome) => {
                self.dispatch(SessionEvent::Reinsertion(replay, outcome), now)
            }
            Input::Dropped(handle) => self
                .diagnostics
                .record(SessionDiagnostic::HandleDropped(handle)),
            Input::Engine(readiness) => self.dispatch(SessionEvent::Engine(readiness), now),
            Input::Settings(settings) => self.settings = settings,
            Input::TextRules(rules) => self.rules = rules,
            Input::ForgetLast => self.dispatch(SessionEvent::ForgetLast, now),
            Input::Shutdown => self.shut_down(now),
        }
    }

    /// A chunk goes to the stream and the recording, and to the level sink if its dictation is the newest to have
    /// sent audio. Nothing is appended once the dictation is gone or its capture has ended.
    fn audio(&mut self, id: DictationId, chunk: &AudioChunk) {
        let Some(work) = self.work.get_mut(&id) else {
            return;
        };
        if work.capture_ended {
            return;
        }
        if let Some(stream) = &mut work.stream {
            stream.append(&chunk.samples);
        }
        work.recording.extend_from_slice(&chunk.samples);
        if self.levels.owner.is_none_or(|owner| id >= owner) {
            self.levels = LevelFollow {
                owner: Some(id),
                live: true,
            };
            self.ports.levels.heard(&chunk.samples, chunk.time);
        }
    }

    /// Every chunk the capture handed over has been appended (they came first on the same channel): now, and only
    /// now, the capture has ended, with as much audio as it delivered.
    fn capture_ended(&mut self, id: DictationId, now: Instant) {
        let Some(work) = self.work.get_mut(&id) else {
            return;
        };
        if work.capture_ended {
            return;
        }
        work.capture_ended = true;
        // The capture has done all it will; its handle is let go now rather than when the dictation leaves.
        work.capture = None;
        let samples = u64::try_from(work.recording.len()).unwrap_or(u64::MAX);
        let audio = Duration::from_nanos(samples.saturating_mul(NANOS_PER_SAMPLE));
        self.rest_levels(id);
        self.dispatch(capture(id, CaptureReport::Ended { audio }), now);
    }

    /// Rule 6 twice (a recording, then the pipeline), then every capture and stream let go. The dictation being
    /// pasted keeps only its recording, for its Run Log entry, while the session waits for its report.
    fn shut_down(&mut self, now: Instant) {
        for _ in 0..2 {
            self.dispatch(
                SessionEvent::Trigger {
                    trigger: Trigger::CancelPressed,
                    at: now,
                },
                now,
            );
        }
        let pasting = self.state.inserting().map(|item| item.id);
        let ids: Vec<DictationId> = self.work.keys().copied().collect();
        for id in ids {
            match self.work.get_mut(&id) {
                Some(work) if Some(id) == pasting => {
                    work.capture = None;
                    work.stream = None;
                }
                _ => {
                    self.work.remove(&id);
                }
            }
            self.rest_levels(id);
        }
        self.timers.clear();
        self.life = match (pasting, now.checked_add(timing::PASTE_AT_QUIT)) {
            (Some(id), Some(until)) => Life::Closing { id, until },
            _ => Life::Closed,
        };
        if self.life == Life::Closed {
            self.close();
        }
    }

    /// Nothing more is heard: whatever is left is let go.
    fn close(&mut self) {
        self.work.clear();
        self.timers.clear();
        self.life = Life::Closed;
    }

    // MARK: Events and effects

    fn dispatch(&mut self, event: SessionEvent, now: Instant) {
        let effects = reduce(&mut self.state, event, &self.settings);
        self.perform_all(effects, now);
    }

    fn perform_all(&mut self, effects: Vec<SessionEffect>, now: Instant) {
        for effect in effects {
            self.perform(effect, now);
        }
        self.show_view();
    }

    fn perform(&mut self, effect: SessionEffect, now: Instant) {
        match effect {
            SessionEffect::Begin { id, microphone } => {
                let stream = self
                    .ports
                    .speech
                    .open(TranscriptReply::new(id, self.inbox.clone()));
                let feed = StartingFeed::new(id, self.inbox.clone());
                let capture = self.ports.capture.start(microphone.as_ref(), feed);
                let work = Work {
                    rules: Arc::clone(&self.rules),
                    capture: Some(capture),
                    stream: Some(stream),
                    recording: Vec::new(),
                    capture_ended: false,
                };
                self.work.insert(id, work);
            }
            SessionEffect::StopCapture(id) => {
                if let Some(capture) = self
                    .work
                    .get_mut(&id)
                    .and_then(|work| work.capture.as_mut())
                {
                    capture.stop();
                }
            }
            SessionEffect::AbortCapture(id) => {
                if let Some(work) = self.work.get_mut(&id) {
                    work.capture = None;
                }
            }
            SessionEffect::FinishStream(id) => {
                if let Some(stream) = self.work.get_mut(&id).and_then(|work| work.stream.as_mut()) {
                    stream.finish();
                }
            }
            SessionEffect::Discard(id) => {
                self.work.remove(&id);
                self.rest_levels(id);
            }
            SessionEffect::Insert(request) => {
                let rules = self
                    .work
                    .get(&request.id)
                    .map_or_else(|| Arc::clone(&self.rules), |w| Arc::clone(&w.rules));
                let ticket = InsertionTicket::dictation(
                    request.id,
                    rules,
                    request.transcript,
                    request.style,
                    request.restore_clipboard,
                    self.inbox.clone(),
                );
                self.ports.inserter.insert(ticket);
            }
            SessionEffect::Reinsert {
                replay,
                text,
                restore_clipboard,
            } => {
                let ticket =
                    InsertionTicket::replay(replay, text, restore_clipboard, self.inbox.clone());
                self.ports.inserter.insert(ticket);
            }
            SessionEffect::SetTimer(timer, after) => {
                // A deadline past the end of the clock never comes, so such a timer is never armed.
                if let Some(deadline) = now.checked_add(after) {
                    self.timers.push(Armed {
                        deadline,
                        order: self.timers_armed,
                        timer,
                    });
                    self.timers_armed += 1;
                }
                if let TimerId::Notice(id) = timer
                    && let Some(notice) = self.state.notice()
                    && notice.id() == id
                {
                    self.diagnostics
                        .record(SessionDiagnostic::NoticeShown(notice.message()));
                }
            }
            SessionEffect::CancelTimer(timer) => self.timers.retain(|armed| armed.timer != timer),
            SessionEffect::Record(entry) => {
                let samples = self
                    .work
                    .get_mut(&entry.dictation)
                    .map(|work| mem::take(&mut work.recording));
                self.ports.run_log.record(RunLogDraft {
                    heard: entry.heard,
                    text: entry.text,
                    outcome: entry.outcome,
                    samples: samples.unwrap_or_default(),
                });
            }
            SessionEffect::Complete(id, ending) => {
                self.work.remove(&id);
                self.rest_levels(id);
                self.diagnostics
                    .record(SessionDiagnostic::DictationEnded { id, ending });
            }
        }
    }

    /// The level falls to rest if the sink is following this dictation and still hearing it.
    fn rest_levels(&mut self, id: DictationId) {
        if self.levels.live && self.levels.owner == Some(id) {
            self.levels.live = false;
            self.ports.levels.rest();
        }
    }

    // MARK: Timers and the view

    fn fire_due(&mut self, now: Instant) {
        while self.life == Life::Running {
            let due = self
                .timers
                .iter()
                .enumerate()
                .filter(|(_, armed)| armed.deadline <= now)
                .min_by_key(|(_, armed)| (armed.deadline, armed.order))
                .map(|(index, _)| index);
            let Some(index) = due else { return };
            let armed = self.timers.remove(index);
            self.dispatch(SessionEvent::Timer(armed.timer), now);
        }
    }

    fn show_view(&mut self) {
        if self.life != Life::Running {
            return;
        }
        let view = SessionView::of(&self.state);
        if self.shown != Some(view) {
            self.ports.view.show(&view);
            self.shown = Some(view);
        }
    }
}

const fn capture(id: DictationId, report: CaptureReport) -> SessionEvent {
    SessionEvent::Capture(id, report)
}

impl fmt::Debug for Runtime {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Runtime")
            .field("state", &self.state)
            .field("next_deadline", &self.next_deadline())
            .field("shut_down", &self.is_shut_down())
            .finish_non_exhaustive()
    }
}

/// The way into the session from any other thread. Every method queues an input and returns; only
/// [`escape`](Self::escape) waits, and at most 50 ms. After shutdown, inputs are ignored.
#[derive(Clone, Debug)]
pub struct SessionHandle {
    inbox: Inbox,
}

impl SessionHandle {
    /// Queues a trigger that happened at `at`. Never waits. Every caller but the keyboard hook's Escape uses this.
    pub fn trigger(&self, trigger: Trigger, at: Instant) {
        self.inbox.send(Input::Trigger { trigger, at });
    }

    /// Queues Escape (`CancelPressed`, at `at`) and waits at most [`ESCAPE_ANSWER`](timing::ESCAPE_ANSWER) for the
    /// session's answer: whether it cancelled something, and so whether the key is swallowed. False when the wait
    /// runs out or the session has shut down; the trigger is handled anyway.
    pub fn escape(&self, at: Instant) -> bool {
        let (reply, answer) = mpsc::sync_channel(1);
        self.inbox.send(Input::Escape { at, reply });
        answer.recv_timeout(timing::ESCAPE_ANSWER).unwrap_or(false)
    }

    /// The text the session remembers for Paste Again, for the tray's Copy Last Dictation (ruling A6). Waits at most
    /// [`REMEMBERED_TEXT_ANSWER`](timing::REMEMBERED_TEXT_ANSWER) for the session's answer. `None` when nothing is
    /// remembered, when the wait runs out, and at once after shutdown. For the app thread only; the text never
    /// travels in a [`SessionView`] or a diagnostic.
    pub fn remembered_text(&self) -> Option<String> {
        let (reply, answer) = mpsc::sync_channel(1);
        self.inbox.send(Input::RememberedText { reply });
        answer
            .recv_timeout(timing::REMEMBERED_TEXT_ANSWER)
            .ok()
            .flatten()
    }

    /// Replaces the settings the session reads, from the next input on.
    pub fn settings(&self, settings: SessionSettings) {
        self.inbox.send(Input::Settings(settings));
    }

    /// Replaces the text rules a dictation takes when it begins. Dictations already begun keep theirs.
    pub fn text_rules(&self, rules: Arc<dyn TextRules>) {
        self.inbox.send(Input::TextRules(rules));
    }

    /// Tells the session the engine's readiness.
    pub fn engine(&self, readiness: EngineReadiness) {
        self.inbox.send(Input::Engine(readiness));
    }

    /// The Run Log was cleared: forget the text Paste Again would insert.
    pub fn forget_last(&self) {
        self.inbox.send(Input::ForgetLast);
    }

    /// Ends the session: discard every dictation not being inserted and release every capture and stream. A paste
    /// already under way finishes on the inserter's own thread; the session waits for its report at most
    /// [`PASTE_AT_QUIT`](timing::PASTE_AT_QUIT), records its Run Log entry, and then returns from
    /// [`Runtime::run`]. Nothing else is handled after this, and nothing is drawn.
    pub fn shutdown(&self) {
        self.inbox.send(Input::Shutdown);
    }
}
