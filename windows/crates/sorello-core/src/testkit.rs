//! Fake ports and a manual clock, for tests: the ones this crate's own runtime tests use. Compiled only with the
//! `testkit` feature, which a crate enables in its `[dev-dependencies]`, so the app never carries it.
//!
//! Each fake is a cheap, cloneable probe: one clone goes into [`Ports`], the test keeps another and reads from it what
//! the runtime asked, and takes from it the feed, reply or ticket the runtime handed over, to play the adapter's
//! part. Nothing here starts a thread or sleeps.
//!
//! An adapter's own tests need no runtime: [`capture_feed`], [`dictation_ticket`] and [`replay_ticket`] hand out the
//! core's real handles, wired to a probe that reports what the session would have heard.

use std::fmt;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use std::sync::mpsc::{self, Receiver};

use crate::diagnostics::Diagnostics;
use crate::handles::{
    AudioChunk, InsertionContext, InsertionTicket, StartingFeed, TranscriptReply,
};
use crate::ids::{DictationId, ReplayId};
use crate::input::{CaptureInput, Inbox, Input};
use crate::ports::{
    AudioCapture, CaptureHandle, Inserter, LevelSink, Ports, RunLog, RunLogDraft, Speech,
    SpeechStream, TextRules, ViewSink,
};
use crate::runtime::Runtime;
use crate::settings::{MicrophoneId, SessionSettings};
use crate::view::SessionView;
use crate::vocabulary::{CaptureFailure, InsertionOutcome};
use crate::vocabulary::{Composed, DictationStyle, Trigger};

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A manual clock: instants a fixed origin plus whole microseconds, so `at(10.1)` and `at(10.4)` are exactly
/// 0.3 s apart.
#[derive(Clone, Copy, Debug)]
pub struct Timeline {
    origin: Instant,
}

impl Timeline {
    /// A timeline whose origin is now.
    pub fn new() -> Self {
        Self {
            origin: Instant::now(),
        }
    }

    /// The instant `seconds` after the origin, rounded to the microsecond. Negative seconds count as zero.
    pub fn at(&self, seconds: f64) -> Instant {
        self.origin + Duration::from_micros((seconds.max(0.0) * 1_000_000.0).round() as u64)
    }
}

impl Default for Timeline {
    fn default() -> Self {
        Self::new()
    }
}

/// Text rules whose output shows what they were given: `"<label> <transcript>"`, with `" prompt"` after the label in
/// prompt style and `" after <before>"` when there was text before the cursor. The transcript `"press enter"`
/// composes to Enter alone, and `"empty macro"` to nothing at all.
#[derive(Clone, Copy, Debug)]
pub struct LabelRules {
    label: &'static str,
}

impl LabelRules {
    /// Rules labelled `label`, shared as the runtime takes them.
    pub fn shared(label: &'static str) -> Arc<dyn TextRules> {
        Arc::new(Self { label })
    }
}

impl TextRules for LabelRules {
    fn process(
        &self,
        transcript: &str,
        style: DictationStyle,
        context: &InsertionContext,
    ) -> Composed {
        match transcript {
            "press enter" => {
                return Composed {
                    text: String::new(),
                    press_enter: true,
                };
            }
            "empty macro" => return Composed::default(),
            _ => {}
        }
        let style = match style {
            DictationStyle::Plain => "",
            DictationStyle::Prompt => " prompt",
        };
        let after = context
            .before
            .as_ref()
            .map(|before| format!(" after {before}"))
            .unwrap_or_default();
        Composed {
            text: format!("{}{style} {transcript}{after}", self.label),
            press_enter: false,
        }
    }
}

/// The fake microphone.
#[derive(Clone, Default)]
pub struct FakeCapture {
    starts: Arc<Mutex<Vec<Option<FakeStart>>>>,
}

/// One `start` the runtime asked for: what it was given, and the probe of the handle it got back.
#[derive(Debug)]
pub struct FakeStart {
    /// The microphone asked for.
    pub microphone: Option<MicrophoneId>,
    /// The feed to report through, as the adapter would.
    pub feed: StartingFeed,
    /// What the runtime did with the handle.
    pub handle: CaptureProbe,
}

impl FakeCapture {
    /// A fake with no starts yet.
    pub fn new() -> Self {
        Self::default()
    }

    /// How many starts the runtime has asked for.
    pub fn starts(&self) -> usize {
        lock(&self.starts).len()
    }

    /// The oldest start not taken yet, if any.
    pub fn take_start(&self) -> Option<FakeStart> {
        lock(&self.starts).iter_mut().find_map(Option::take)
    }
}

impl AudioCapture for FakeCapture {
    fn start(
        &mut self,
        microphone: Option<&MicrophoneId>,
        feed: StartingFeed,
    ) -> Box<dyn CaptureHandle> {
        let handle = CaptureProbe::default();
        lock(&self.starts).push(Some(FakeStart {
            microphone: microphone.cloned(),
            feed,
            handle: handle.clone(),
        }));
        Box::new(FakeCaptureHandle(handle))
    }
}

impl fmt::Debug for FakeCapture {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FakeCapture")
            .field("starts", &self.starts())
            .finish()
    }
}

/// What the runtime did with one capture handle.
#[derive(Clone, Default, Debug)]
pub struct CaptureProbe {
    log: Arc<Mutex<HandleLog>>,
}

#[derive(Default, Debug)]
struct HandleLog {
    stops: usize,
    dropped: bool,
}

impl CaptureProbe {
    /// How many times `stop` was called.
    pub fn stops(&self) -> usize {
        lock(&self.log).stops
    }

    /// Whether the handle was dropped, which aborts the capture.
    pub fn dropped(&self) -> bool {
        lock(&self.log).dropped
    }
}

struct FakeCaptureHandle(CaptureProbe);

impl CaptureHandle for FakeCaptureHandle {
    fn stop(&mut self) {
        lock(&self.0.log).stops += 1;
    }
}

impl Drop for FakeCaptureHandle {
    fn drop(&mut self) {
        lock(&self.0.log).dropped = true;
    }
}

/// The fake speech engine.
#[derive(Clone, Default)]
pub struct FakeSpeech {
    streams: Arc<Mutex<Vec<StreamProbe>>>,
}

impl FakeSpeech {
    /// A fake with no streams yet.
    pub fn new() -> Self {
        Self::default()
    }

    /// How many streams the runtime has opened.
    pub fn opened(&self) -> usize {
        lock(&self.streams).len()
    }

    /// The probe of the `index`th stream opened, counting from 0.
    pub fn stream(&self, index: usize) -> Option<StreamProbe> {
        lock(&self.streams).get(index).cloned()
    }
}

impl Speech for FakeSpeech {
    fn open(&mut self, reply: TranscriptReply) -> Box<dyn SpeechStream> {
        let probe = StreamProbe::default();
        lock(&probe.log).reply = Some(reply);
        lock(&self.streams).push(probe.clone());
        Box::new(FakeStream(probe))
    }
}

impl fmt::Debug for FakeSpeech {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FakeSpeech")
            .field("opened", &self.opened())
            .finish()
    }
}

/// What the runtime did with one stream.
#[derive(Clone, Default, Debug)]
pub struct StreamProbe {
    log: Arc<Mutex<StreamLog>>,
}

#[derive(Default)]
struct StreamLog {
    appended: Vec<f32>,
    finishes: usize,
    dropped: bool,
    reply: Option<TranscriptReply>,
}

impl fmt::Debug for StreamLog {
    /// How many samples were appended, never the samples.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("StreamLog")
            .field("appended", &format_args!("{} samples", self.appended.len()))
            .field("finishes", &self.finishes)
            .field("dropped", &self.dropped)
            .field("reply", &self.reply)
            .finish()
    }
}

impl StreamProbe {
    /// Every sample appended, in order.
    pub fn appended(&self) -> Vec<f32> {
        lock(&self.log).appended.clone()
    }

    /// How many times `finish` was called.
    pub fn finishes(&self) -> usize {
        lock(&self.log).finishes
    }

    /// Whether the stream was dropped, which cancels it.
    pub fn dropped(&self) -> bool {
        lock(&self.log).dropped
    }

    /// The reply the stream was opened with, to answer as the engine would. `None` once taken.
    pub fn take_reply(&self) -> Option<TranscriptReply> {
        lock(&self.log).reply.take()
    }
}

struct FakeStream(StreamProbe);

impl SpeechStream for FakeStream {
    fn append(&mut self, samples: &[f32]) {
        lock(&self.0.log).appended.extend_from_slice(samples);
    }

    fn finish(&mut self) {
        lock(&self.0.log).finishes += 1;
    }
}

impl Drop for FakeStream {
    fn drop(&mut self) {
        lock(&self.0.log).dropped = true;
    }
}

/// The fake inserter: it keeps every ticket for the test to compose and finish.
#[derive(Clone, Default)]
pub struct FakeInserter {
    tickets: Arc<Mutex<Vec<InsertionTicket>>>,
    given: Arc<Mutex<usize>>,
}

impl FakeInserter {
    /// A fake with no tickets yet.
    pub fn new() -> Self {
        Self::default()
    }

    /// How many tickets the runtime has handed over in all.
    pub fn given(&self) -> usize {
        *lock(&self.given)
    }

    /// The oldest ticket not taken yet.
    pub fn take(&self) -> Option<InsertionTicket> {
        let mut tickets = lock(&self.tickets);
        if tickets.is_empty() {
            None
        } else {
            Some(tickets.remove(0))
        }
    }
}

impl Inserter for FakeInserter {
    fn insert(&mut self, ticket: InsertionTicket) {
        *lock(&self.given) += 1;
        lock(&self.tickets).push(ticket);
    }
}

impl fmt::Debug for FakeInserter {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FakeInserter")
            .field("given", &self.given())
            .finish()
    }
}

/// The fake Run Log.
#[derive(Clone, Default, Debug)]
pub struct FakeRunLog {
    drafts: Arc<Mutex<Vec<RunLogDraft>>>,
}

impl FakeRunLog {
    /// A fake with nothing recorded.
    pub fn new() -> Self {
        Self::default()
    }

    /// Every draft recorded, in order.
    pub fn drafts(&self) -> Vec<RunLogDraft> {
        lock(&self.drafts).clone()
    }
}

impl RunLog for FakeRunLog {
    fn record(&mut self, draft: RunLogDraft) {
        lock(&self.drafts).push(draft);
    }
}

/// What the level sink heard.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum LevelEvent {
    /// `heard`, with how many samples and their time.
    Heard {
        /// How many samples.
        samples: usize,
        /// When the last one was heard.
        at: Instant,
    },
    /// `rest`.
    Rest,
}

/// The fake level sink.
#[derive(Clone, Default, Debug)]
pub struct FakeLevels {
    events: Arc<Mutex<Vec<LevelEvent>>>,
}

impl FakeLevels {
    /// A fake that has heard nothing.
    pub fn new() -> Self {
        Self::default()
    }

    /// Everything the sink was told, in order.
    pub fn events(&self) -> Vec<LevelEvent> {
        lock(&self.events).clone()
    }
}

impl LevelSink for FakeLevels {
    fn heard(&mut self, samples: &[f32], at: Instant) {
        lock(&self.events).push(LevelEvent::Heard {
            samples: samples.len(),
            at,
        });
    }

    fn rest(&mut self) {
        lock(&self.events).push(LevelEvent::Rest);
    }
}

/// The fake view sink.
#[derive(Clone, Default, Debug)]
pub struct FakeView {
    views: Arc<Mutex<Vec<SessionView>>>,
}

impl FakeView {
    /// A fake that has been shown nothing.
    pub fn new() -> Self {
        Self::default()
    }

    /// Every view shown, in order.
    pub fn views(&self) -> Vec<SessionView> {
        lock(&self.views).clone()
    }

    /// The view shown last.
    pub fn last(&self) -> Option<SessionView> {
        lock(&self.views).last().copied()
    }
}

impl ViewSink for FakeView {
    fn show(&mut self, view: &SessionView) {
        lock(&self.views).push(*view);
    }
}

/// Diagnostics that keep each event's `Debug` form.
#[derive(Clone, Default, Debug)]
pub struct DiagnosticLog {
    lines: Arc<Mutex<Vec<String>>>,
}

impl DiagnosticLog {
    /// An empty log.
    pub fn new() -> Self {
        Self::default()
    }

    /// Diagnostics that write to this log.
    pub fn diagnostics(&self) -> Diagnostics {
        let lines = Arc::clone(&self.lines);
        Diagnostics::new(move |event| lock(&lines).push(format!("{event:?}")))
    }

    /// Every event recorded, in order.
    pub fn lines(&self) -> Vec<String> {
        lock(&self.lines).clone()
    }
}

/// A runtime over every fake, with the probes and a timeline.
pub struct Rig {
    /// The runtime under test.
    pub runtime: Runtime,
    /// The microphone.
    pub capture: FakeCapture,
    /// The speech engine.
    pub speech: FakeSpeech,
    /// The inserter.
    pub inserter: FakeInserter,
    /// The Run Log.
    pub run_log: FakeRunLog,
    /// The level sink.
    pub levels: FakeLevels,
    /// The view sink.
    pub view: FakeView,
    /// The diagnostics recorded.
    pub diagnostics: DiagnosticLog,
    /// The manual clock.
    pub time: Timeline,
}

impl Rig {
    /// A rig with a new installation's settings and `LabelRules` labelled `"v1"`.
    pub fn new() -> Self {
        Self::with(SessionSettings::new(), LabelRules::shared("v1"))
    }

    /// A rig with these settings and rules.
    pub fn with(settings: SessionSettings, rules: Arc<dyn TextRules>) -> Self {
        let (capture, speech, inserter) =
            (FakeCapture::new(), FakeSpeech::new(), FakeInserter::new());
        let (run_log, levels, view, diagnostics) = (
            FakeRunLog::new(),
            FakeLevels::new(),
            FakeView::new(),
            DiagnosticLog::new(),
        );
        let ports = Ports {
            capture: Box::new(capture.clone()),
            speech: Box::new(speech.clone()),
            inserter: Box::new(inserter.clone()),
            run_log: Box::new(run_log.clone()),
            levels: Box::new(levels.clone()),
            view: Box::new(view.clone()),
        };
        let runtime = Runtime::new(ports, settings, rules, diagnostics.diagnostics());
        Self {
            runtime,
            capture,
            speech,
            inserter,
            run_log,
            levels,
            view,
            diagnostics,
            time: Timeline::new(),
        }
    }

    /// The instant `seconds` into the timeline.
    pub fn at(&self, seconds: f64) -> Instant {
        self.time.at(seconds)
    }

    /// A trigger that happened at `seconds`, handled at once: [`Runtime::trigger`] with both times the same.
    pub fn trigger(&mut self, trigger: Trigger, seconds: f64) -> bool {
        let at = self.at(seconds);
        self.runtime.trigger(trigger, at, at)
    }

    /// [`Runtime::pump`] at `seconds`.
    pub fn pump(&mut self, seconds: f64) {
        let now = self.at(seconds);
        self.runtime.pump(now);
    }
}

impl Default for Rig {
    fn default() -> Self {
        Self::new()
    }
}

impl fmt::Debug for Rig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Rig")
            .field("runtime", &self.runtime)
            .finish_non_exhaustive()
    }
}

// MARK: Handles for an adapter's own tests

/// The session's end of a channel that handles report into, for a probe to read.
#[derive(Clone)]
struct Heard(Arc<Mutex<Receiver<Input>>>);

impl Heard {
    fn new() -> (Inbox, Self) {
        let (sender, receiver) = mpsc::channel();
        (Inbox::new(sender), Self(Arc::new(Mutex::new(receiver))))
    }

    /// Every input sent since the last call, in order.
    fn take(&self) -> Vec<Input> {
        lock(&self.0).try_iter().collect()
    }
}

/// What a capture adapter reported through a feed from [`capture_feed`], as the session would hear it.
#[derive(Clone, PartialEq, Debug)]
pub enum FeedReport {
    /// [`StartingFeed::started`].
    Started,
    /// [`StartingFeed::failed`] or [`RecordingFeed::failed`](crate::RecordingFeed::failed).
    Failed(CaptureFailure),
    /// A chunk.
    Audio(AudioChunk),
    /// `stalled`.
    Stalled,
    /// `interrupted`.
    Interrupted,
    /// `end`.
    Ended,
    /// The feed was dropped without its report: the session would record `HandleDropped` (ruling S4). The fallback
    /// it would apply follows: `Failed(Failed)` for a starting feed, `Ended` for a recording one.
    Dropped,
}

/// Reads what a feed from [`capture_feed`] reported. Cloneable; any thread may read it.
#[derive(Clone)]
pub struct FeedProbe {
    heard: Heard,
    reports: Arc<Mutex<Vec<FeedReport>>>,
}

impl FeedProbe {
    /// Every report so far, in the order sent.
    pub fn reports(&self) -> Vec<FeedReport> {
        let mut reports = lock(&self.reports);
        for input in self.heard.take() {
            reports.push(match input {
                Input::Capture(_, CaptureInput::Started) => FeedReport::Started,
                Input::Capture(_, CaptureInput::Failed(failure)) => FeedReport::Failed(failure),
                Input::Capture(_, CaptureInput::Audio(chunk)) => FeedReport::Audio(chunk),
                Input::Capture(_, CaptureInput::Stalled) => FeedReport::Stalled,
                Input::Capture(_, CaptureInput::Interrupted) => FeedReport::Interrupted,
                Input::Capture(_, CaptureInput::End) => FeedReport::Ended,
                // A feed sends nothing else.
                _ => FeedReport::Dropped,
            });
        }
        reports.clone()
    }
}

impl fmt::Debug for FeedProbe {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FeedProbe").finish_non_exhaustive()
    }
}

/// A real [`StartingFeed`], as [`AudioCapture::start`] is given one, and the probe that hears it. For a capture
/// adapter's own tests.
pub fn capture_feed() -> (StartingFeed, FeedProbe) {
    let (inbox, heard) = Heard::new();
    let probe = FeedProbe {
        heard,
        reports: Arc::default(),
    };
    (StartingFeed::new(DictationId::new(1), inbox), probe)
}

/// How a ticket from [`dictation_ticket`] or [`replay_ticket`] ended, as the session would hear it.
#[derive(Clone, PartialEq, Debug)]
pub enum TicketReport {
    /// [`InsertionTicket::finish`]. `composed` is what `compose` answered before it, for a dictation's ticket
    /// (`None` if it was never called); a replay's ticket never reports it, so it is always `None` there.
    Finished {
        /// The outcome.
        outcome: InsertionOutcome,
        /// What the text rules made.
        composed: Option<Composed>,
    },
    /// The ticket was dropped unfinished: the session would record `HandleDropped` (ruling S4). The fallback,
    /// `Finished` with `Failed(Abandoned)`, follows.
    Dropped,
}

/// Reads what a ticket from [`dictation_ticket`] or [`replay_ticket`] reported. Cloneable; any thread may read it.
#[derive(Clone)]
pub struct TicketProbe {
    heard: Heard,
    reports: Arc<Mutex<Vec<TicketReport>>>,
}

impl TicketProbe {
    /// Every report so far, in the order sent.
    pub fn reports(&self) -> Vec<TicketReport> {
        let mut reports = lock(&self.reports);
        for input in self.heard.take() {
            reports.push(match input {
                Input::Insertion(_, report) => TicketReport::Finished {
                    outcome: report.outcome,
                    composed: report.composed,
                },
                Input::Reinsertion(_, outcome) => TicketReport::Finished {
                    outcome,
                    composed: None,
                },
                // A ticket sends nothing else.
                _ => TicketReport::Dropped,
            });
        }
        reports.clone()
    }
}

impl fmt::Debug for TicketProbe {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TicketProbe").finish_non_exhaustive()
    }
}

/// A real dictation's [`InsertionTicket`], as [`Inserter::insert`] is given one: it composes `transcript` in
/// `style` with `rules` once the destination is known. For an insertion adapter's own tests; a test sees when
/// `compose` runs through its own `rules`.
pub fn dictation_ticket(
    transcript: &str,
    style: DictationStyle,
    rules: Arc<dyn TextRules>,
    restore_clipboard: bool,
) -> (InsertionTicket, TicketProbe) {
    let (inbox, heard) = Heard::new();
    let ticket = InsertionTicket::dictation(
        DictationId::new(1),
        rules,
        transcript.to_owned(),
        style,
        restore_clipboard,
        inbox,
    );
    let probe = TicketProbe {
        heard,
        reports: Arc::default(),
    };
    (ticket, probe)
}

/// A real Paste Again [`InsertionTicket`]: it composes `text` verbatim, never with Enter.
pub fn replay_ticket(text: &str, restore_clipboard: bool) -> (InsertionTicket, TicketProbe) {
    let (inbox, heard) = Heard::new();
    let ticket =
        InsertionTicket::replay(ReplayId::new(1), text.to_owned(), restore_clipboard, inbox);
    let probe = TicketProbe {
        heard,
        reports: Arc::default(),
    };
    (ticket, probe)
}
