//! The dictation session: its state, the one function that changes it, the runtime that performs what it decides,
//! and the ports the adapters implement.
//!
//! A *dictation* is one recording and what becomes of it. All dictation state lives in one value,
//! [`SessionState`], and only [`reduce`] changes it. `reduce` reads no clock and calls no port: it is given an
//! event and the current settings, and returns the work to do as [`SessionEffect`] values. The [`Runtime`] owns the
//! state on the session thread, performs those effects through the [`Ports`], and turns what the ports report
//! through their single-use handles ([`StartingFeed`], [`RecordingFeed`], [`TranscriptReply`],
//! [`InsertionTicket`]) into further events. Other threads reach it through a [`SessionHandle`].
//!
//! [`SessionView`] is a pure function of the state: what the pill and the tray menu draw. [`Diagnostics`] is the
//! only way anything in Sorello records what happened, and its events cannot carry text. The [`bindings`] module
//! holds the shortcut bindings as plain values, which the session never reads.
//!
//! This crate depends on `std` alone. No Windows, UI or storage type enters it. With the `testkit` feature it also
//! carries the `testkit` module: the fake ports its own tests use, for other crates' tests.
#![forbid(unsafe_code)]

pub mod bindings;
mod diagnostics;
mod event;
mod handles;
mod ids;
mod input;
mod notice;
mod pill;
mod ports;
mod reduce;
mod runtime;
mod settings;
mod state;
#[cfg(feature = "testkit")]
pub mod testkit;
pub mod timing;
mod view;
mod vocabulary;

pub use diagnostics::{DiagnosticEvent, Diagnostics, DroppedHandle, SessionDiagnostic};
pub use event::{
    CaptureReport, DictationEnding, InsertionReport, InsertionRequest, RunLogEntry, RunLogOutcome,
    SessionEffect, SessionEvent,
};
pub use handles::{
    AudioChunk, Destination, InsertionContext, InsertionTicket, RecordingFeed, StartingFeed,
    TranscriptReply,
};
pub use ids::{DictationId, NoticeId, ReplayId, TimerId};
pub use notice::{Notice, NoticeKind, NoticeMessage};
pub use pill::{Listening, PillContent, WaitReason};
pub use ports::{
    AudioCapture, CaptureHandle, Inserter, LevelSink, Ports, RunLog, RunLogDraft, Speech,
    SpeechStream, TextRules, ViewSink,
};
pub use reduce::{MAXIMUM_DICTATIONS, escape_consumed, reduce};
pub use runtime::{Runtime, SessionHandle};
pub use settings::{DoubleTap, MicrophoneId, SessionSettings};
pub use state::{
    AfterStart, Capture, DrainTimer, Inserting, LiveDictation, MicrophoneState, Output, Phase,
    PipelineItem, SessionState, TapArm,
};
pub use view::SessionView;
pub use vocabulary::{
    CaptureFailure, ClipboardReason, Composed, DictationStyle, EngineFailure, EngineReadiness,
    InsertionFailure, InsertionOutcome, ReleaseOrigin, SpeechFailure, Trigger, TriggerMode,
};
