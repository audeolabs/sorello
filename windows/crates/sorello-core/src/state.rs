//! The value that holds all dictation state. Only [`reduce`](crate::reduce) changes it: every field is private and
//! read through a method, so a caller can look at any part of it but set none.

use std::time::{Duration, Instant};

use crate::ids::{DictationId, ReplayId, TimerId};
use crate::notice::Notice;
use crate::timing;
use crate::vocabulary::{DictationStyle, EngineReadiness, TriggerMode};

/// Everything the session knows about dictation, in one value.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct SessionState {
    pub(crate) capture: Capture,
    pub(crate) pipeline: Vec<PipelineItem>,
    pub(crate) output: Output,
    pub(crate) engine: EngineReadiness,
    pub(crate) notice: Option<Notice>,
    pub(crate) last_text: Option<String>,
    pub(crate) tap: Option<TapArm>,
    pub(crate) microphone: MicrophoneState,
    pub(crate) next_dictation: u64,
    pub(crate) next_notice: u64,
    pub(crate) next_replay: u64,
}

impl SessionState {
    /// A session at launch: nothing recording, nothing waiting, the engine still preparing.
    pub const fn new() -> Self {
        Self {
            capture: Capture::Idle,
            pipeline: Vec::new(),
            output: Output::Free,
            engine: EngineReadiness::Preparing,
            notice: None,
            last_text: None,
            tap: None,
            microphone: MicrophoneState::Unknown,
            next_dictation: 1,
            next_notice: 1,
            next_replay: 1,
        }
    }

    /// The microphone slot.
    pub const fn capture(&self) -> &Capture {
        &self.capture
    }

    /// Dictations whose audio has stopped and that are not being inserted, oldest first.
    pub fn pipeline(&self) -> &[PipelineItem] {
        &self.pipeline
    }

    /// The insertion or replay under way.
    pub const fn output(&self) -> &Output {
        &self.output
    }

    /// The engine's readiness, as it last reported it.
    pub const fn engine(&self) -> EngineReadiness {
        self.engine
    }

    /// The message on the pill, if any.
    pub const fn notice(&self) -> Option<&Notice> {
        self.notice.as_ref()
    }

    /// The last text inserted or left on the clipboard, for Paste Again. Never empty.
    pub fn last_text(&self) -> Option<&str> {
        self.last_text.as_deref()
    }

    /// The double tap's arm, if a tap is waiting for its second press.
    pub const fn tap(&self) -> Option<TapArm> {
        self.tap
    }

    /// What the session knows of access to the microphone, from how captures started (ruling A2).
    pub const fn microphone(&self) -> MicrophoneState {
        self.microphone
    }

    /// How many dictations exist: the one holding the microphone, the pipeline, and the one being inserted. Never
    /// more than [`MAXIMUM_DICTATIONS`](crate::MAXIMUM_DICTATIONS).
    pub fn dictation_count(&self) -> usize {
        usize::from(self.capture.live().is_some())
            + self.pipeline.len()
            + usize::from(self.inserting().is_some())
    }

    /// Every dictation the session holds, oldest first: the one being inserted, the pipeline, then the live one.
    pub fn dictation_ids(&self) -> Vec<DictationId> {
        let inserting = self.inserting().map(|item| item.id);
        let pipeline = self.pipeline.iter().map(|item| item.id);
        let live = self.capture.live().map(|live| live.id);
        inserting.into_iter().chain(pipeline).chain(live).collect()
    }

    /// Whether the session holds this dictation. An event naming one it does not hold is stale.
    pub fn holds(&self, id: DictationId) -> bool {
        self.capture.live().is_some_and(|live| live.id == id)
            || self.inserting().is_some_and(|item| item.id == id)
            || self.pipeline.iter().any(|item| item.id == id)
    }

    /// Whether this timer is armed and has neither fired nor been cancelled. The state is the only record of it: a
    /// timer is armed exactly while the phase it guards lasts.
    pub fn is_armed(&self, timer: TimerId) -> bool {
        match timer {
            TimerId::CaptureStart(id) => {
                matches!(self.capture, Capture::Starting { live, .. } if live.id == id)
            }
            TimerId::CaptureLimit(id) => {
                matches!(self.capture, Capture::Recording(live) if live.id == id)
            }
            TimerId::CaptureDrain(id) => self
                .pipeline
                .iter()
                .any(|item| item.id == id && item.phase == Phase::Draining(DrainTimer::Armed)),
            TimerId::Notice(id) => self.notice.is_some_and(|notice| notice.id == id),
        }
    }

    pub(crate) const fn inserting(&self) -> Option<&Inserting> {
        match &self.output {
            Output::Inserting(item) => Some(item),
            Output::Free | Output::Replaying(_) => None,
        }
    }
}

impl Default for SessionState {
    /// The same as [`SessionState::new`].
    fn default() -> Self {
        Self::new()
    }
}

/// What the session knows of access to the microphone (ruling A2), learnt only from how captures start: Windows
/// has no way to ask beforehand (W1). Only the answer to a start changes it; a start that fails for another reason,
/// or that the start timer gives up on, says nothing about access and leaves it as it was.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub enum MicrophoneState {
    /// No capture has started or been refused access since launch.
    #[default]
    Unknown,
    /// The last capture whose start answered the question opened the microphone.
    Opened,
    /// The last capture whose start answered the question was refused access (`CaptureFailure::AccessDenied`).
    Denied,
}

/// The microphone slot. One value, so two captures, or a capture without its dictation, cannot be written down.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Capture {
    /// Nothing holds the microphone.
    Idle,
    /// The capture has been asked for and has not reported that it started.
    Starting {
        /// The dictation that asked for it.
        live: LiveDictation,
        /// What to do when it starts: a stop asked for meanwhile is applied then (rule 3).
        then: AfterStart,
    },
    /// The microphone is running for this dictation.
    Recording(LiveDictation),
}

impl Capture {
    /// The dictation that holds the microphone, if any.
    pub const fn live(&self) -> Option<&LiveDictation> {
        match self {
            Self::Starting { live, .. } | Self::Recording(live) => Some(live),
            Self::Idle => None,
        }
    }

    pub(crate) const fn live_mut(&mut self) -> Option<&mut LiveDictation> {
        match self {
            Self::Starting { live, .. } | Self::Recording(live) => Some(live),
            Self::Idle => None,
        }
    }
}

/// What a starting capture does once it has started (rule 3).
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum AfterStart {
    /// Record.
    Record,
    /// Stop at once: the user stopped it while it was starting.
    Stop,
}

/// The dictation that holds the microphone, while it starts or records.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct LiveDictation {
    pub(crate) id: DictationId,
    pub(crate) press_time: Instant,
    pub(crate) keys: Keys,
}

impl LiveDictation {
    /// Its id.
    pub const fn id(&self) -> DictationId {
        self.id
    }

    /// When the press that started it arrived. The pill counts elapsed time from here, and the double tap measures
    /// the hold from here.
    pub const fn press_time(&self) -> Instant {
        self.press_time
    }

    /// Whether it records while Hold to Talk is down or until it is stopped. A hands-free recording is a toggle
    /// recording.
    pub const fn mode(&self) -> TriggerMode {
        match self.keys {
            Keys::Hold(_) | Keys::PromptHold(_) => TriggerMode::Hold,
            Keys::Toggle(_) => TriggerMode::Toggle,
        }
    }

    /// The kind of text it will produce. Only the held second press of a prompt double tap is in prompt style.
    pub const fn style(&self) -> DictationStyle {
        match self.keys {
            Keys::PromptHold(_) => DictationStyle::Prompt,
            Keys::Hold(_) | Keys::Toggle(_) => DictationStyle::Plain,
        }
    }
}

/// How the live dictation records, and what the session remembers about Hold to Talk's key for it (rule 5). A
/// plain hold carries its part in the double tap; a prompt hold can never arm one; a toggle recording carries what
/// Hold to Talk's key is doing during it. None can carry another's, so a prompt hold that arms the double tap, a
/// toggle recording in prompt style, or a toggle recording discarded as a quick release cannot be written down.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) enum Keys {
    /// Hold to Talk in plain style.
    Hold(TapRole),
    /// Hold to Talk in prompt style: the held second press of a prompt double tap.
    PromptHold(Enrolment),
    /// A toggle recording, started by Tap to Toggle or by a hands-free double tap. `None` while Hold to Talk's key
    /// is up, as far as this recording is concerned.
    Toggle(Option<HoldKey>),
}

/// How a plain hold takes part in the double tap (rule 5).
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) enum TapRole {
    /// Not at all: the double tap was off when it was pressed, or has been seen off since. A quick release stops
    /// it like any hold.
    Outside,
    /// A quick release discards it as a tap but arms nothing: something was in progress at the press, or another
    /// trigger has arrived since.
    Enrolled,
    /// A quick release with a genuine key-up discards it and arms the double tap.
    Arming,
}

/// Whether a prompt hold still takes part in the double tap (rule 5).
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) enum Enrolment {
    /// A quick release discards it (and arms nothing).
    Enrolled,
    /// The double tap has been seen off since its press: a quick release stops it like any hold.
    Outside,
}

/// Hold to Talk's key while it is down during a toggle recording (rule 5).
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) enum HoldKey {
    /// The second press of the double tap that started this hands-free recording. Its release does nothing; if it
    /// turns out to be the start of a chord, the recording is discarded like any abandoned hold.
    Starting,
    /// A press that arrived during the recording. Released with a genuine key-up, it stops the recording; abandoned
    /// as a chord or ended without a key-up, it does nothing.
    Stopping,
}

/// A dictation whose audio has stopped, waiting for its last audio, its transcript, or its turn to be inserted.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct PipelineItem {
    pub(crate) id: DictationId,
    pub(crate) style: DictationStyle,
    pub(crate) phase: Phase,
}

impl PipelineItem {
    /// Its id.
    pub const fn id(&self) -> DictationId {
        self.id
    }

    /// The kind of text it will produce, fixed when it started.
    pub const fn style(&self) -> DictationStyle {
        self.style
    }

    /// Where it is on its way to the cursor.
    pub const fn phase(&self) -> &Phase {
        &self.phase
    }
}

/// Where a stopped dictation is on its way to the cursor. The dictation being inserted is not here: it is held by
/// [`Output::Inserting`], so an insertion without the output slot cannot be written down.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub enum Phase {
    /// The capture was asked to stop; waiting for it to report that it ended.
    Draining(DrainTimer),
    /// The stream is finishing.
    Transcribing {
        /// How much audio the capture delivered.
        audio: Duration,
    },
    /// The transcript is in, and not blank; waiting for every older dictation to be inserted first.
    Ready(String),
}

/// The drain timer of a draining dictation (rule 4).
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum DrainTimer {
    /// Still running.
    Armed,
    /// Fired: the capture was aborted, and its end is still awaited.
    Fired,
}

/// The dictation that holds the output slot while it is inserted.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Inserting {
    pub(crate) id: DictationId,
    pub(crate) style: DictationStyle,
    pub(crate) transcript: String,
}

impl Inserting {
    /// Its id.
    pub const fn id(&self) -> DictationId {
        self.id
    }

    /// The kind of text it produces.
    pub const fn style(&self) -> DictationStyle {
        self.style
    }

    /// The recognizer's transcript, before any text rule.
    pub fn transcript(&self) -> &str {
        &self.transcript
    }
}

/// The output slot: one insertion or one replay at a time.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Output {
    /// Nothing is being inserted.
    Free,
    /// A dictation is being inserted.
    Inserting(Inserting),
    /// Paste Again is under way.
    Replaying(ReplayId),
}

/// The double tap's arm: a qualifying tap came up at this time (rule 5).
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct TapArm {
    pub(crate) release_time: Instant,
}

impl TapArm {
    /// When the tap came up.
    pub const fn release_time(&self) -> Instant {
        self.release_time
    }

    /// Whether a Hold to Talk press at `time` is the second tap. Inclusive at both ends.
    pub(crate) fn admits(self, time: Instant) -> bool {
        time >= self.release_time && time.duration_since(self.release_time) <= timing::TAP_WINDOW
    }
}

/// The next number for each kind of id.
pub(crate) fn take_next(counter: &mut u64) -> u64 {
    let number = *counter;
    *counter = counter.saturating_add(1);
    number
}
