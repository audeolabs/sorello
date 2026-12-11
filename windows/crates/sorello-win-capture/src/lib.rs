//! Sorello's microphone on Windows: WASAPI capture in shared mode, its conversion to 16 kHz mono `f32`, and the
//! list of microphones.
//!
//! The crate is two halves. Everything that decides is portable and tested on any platform: the mix format
//! ([`MixFormat`]), the converter and resampler ([`Converter`], [`Resampler`]), which microphone to open
//! ([`choose_device`]) and the picker's order ([`picker_order`]), what an HRESULT means ([`open_failure`],
//! [`read_outcome`]), when a capture reports ([`CaptureRun`]), and the worker that runs captures one at a time
//! ([`Capturer`]) behind a seam ([`OpenSource`], [`RunningSource`]). The Win32 shell, compiled only for Windows,
//! gathers facts, calls the portable half, and does what it decided: `wasapi_capturer`, `DeviceWatcher` and
//! `open_microphone_privacy_settings`.
//!
//! [`Capturer`] implements `sorello-core`'s [`AudioCapture`](sorello_core::AudioCapture) port.
//!
//! Audio stays in memory and goes nowhere but the capture's feed. Nothing here opens a file.
#![cfg_attr(not(windows), forbid(unsafe_code))]
#![cfg_attr(windows, deny(unsafe_code))]

mod convert;
mod device;
mod diagnostic;
mod format;
mod outcome;
mod resample;
mod run;
#[cfg(any(windows, test))]
mod unwind;
mod worker;

#[cfg(windows)]
#[allow(unsafe_code)]
mod win;

pub use convert::{Converter, Packet, PacketError};
pub use device::{
    DeviceListChanges, IfAbsent, InputDevice, OpenPlan, choose_device, open_plan, picker_order,
    upgraded_choice,
};
pub use diagnostic::{CaptureDiagnostic, OpenError};
pub use format::{
    ExtensibleFields, FormatError, GuidFields, MAX_RATE, MIN_RATE, MixFormat, SUBTYPE_IEEE_FLOAT,
    SUBTYPE_PCM, SampleEncoding, WAVE_FORMAT_EXTENSIBLE, WAVE_FORMAT_IEEE_FLOAT, WAVE_FORMAT_PCM,
    WaveFormatFields,
};
pub use outcome::{
    AUDCLNT_E_BUFFER_OPERATION_PENDING, AUDCLNT_E_DEVICE_IN_USE, AUDCLNT_E_DEVICE_INVALIDATED,
    AUDCLNT_E_ENDPOINT_CREATE_FAILED, AUDCLNT_E_RESOURCES_INVALIDATED,
    AUDCLNT_E_SERVICE_NOT_RUNNING, AUDCLNT_E_UNSUPPORTED_FORMAT, E_ACCESSDENIED, E_OUTOFMEMORY,
    Interruption, NOT_FOUND, OpenStep, ReadOutcome, open_failure, read_outcome,
};
pub use resample::{CUTOFF, HALF_WIDTH, KAISER_BETA, OUTPUT_RATE, OVERSAMPLING, Resampler};
pub use run::{CaptureRun, RunReport, STALL_AFTER, WAKE_TIMEOUT};
pub use worker::{CaptureControl, Capturer, Clock, OpenSource, RunningSource, SystemClock, Waker};

#[cfg(windows)]
pub use win::{DeviceWatcher, open_microphone_privacy_settings, wasapi_capturer};
