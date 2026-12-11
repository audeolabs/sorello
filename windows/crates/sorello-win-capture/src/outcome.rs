//! What an HRESULT from the device and audio client APIs means for a capture.
//!
//! HRESULTs are plain `i32` here, so this module needs no Windows crate. Each constant carries its source; under
//! `cfg(windows)` the Win32 shell asserts at compile time that every one the bindings also define has the same
//! value there.

use sorello_core::CaptureFailure;

/// Builds an `i32` HRESULT from its documented `u32` spelling.
const fn hresult(bits: u32) -> i32 {
    i32::from_ne_bytes(bits.to_ne_bytes())
}

/// `E_ACCESSDENIED` (winerror.h): the privacy settings deny the microphone **[unconfirmed for WASAPI]**.
pub const E_ACCESSDENIED: i32 = hresult(0x8007_0005);
/// `E_OUTOFMEMORY` (winerror.h).
pub const E_OUTOFMEMORY: i32 = hresult(0x8007_000E);
/// `HRESULT_FROM_WIN32(ERROR_NOT_FOUND)`: `ERROR_NOT_FOUND` is 1168 (winerror.h), so `0x80070490`. What
/// `GetDefaultAudioEndpoint` returns when there is no device ("returns ERROR_NOT_FOUND", its remarks), and what
/// its table and `GetDevice`'s call `E_NOTFOUND`. It is *not* the bindings' `E_NOTFOUND`, which is HTML Help's
/// `0x8000100D`.
pub const NOT_FOUND: i32 = hresult(0x8007_0490);
/// `AUDCLNT_E_DEVICE_INVALIDATED`, `AUDCLNT_ERR(0x004)` (audioclient.h; `FACILITY_AUDCLNT` is 0x889).
pub const AUDCLNT_E_DEVICE_INVALIDATED: i32 = hresult(0x8889_0004);
/// `AUDCLNT_E_UNSUPPORTED_FORMAT`, `AUDCLNT_ERR(0x008)` (audioclient.h).
pub const AUDCLNT_E_UNSUPPORTED_FORMAT: i32 = hresult(0x8889_0008);
/// `AUDCLNT_E_DEVICE_IN_USE`, `AUDCLNT_ERR(0x00a)` (audioclient.h): another app holds it exclusively.
pub const AUDCLNT_E_DEVICE_IN_USE: i32 = hresult(0x8889_000A);
/// `AUDCLNT_E_BUFFER_OPERATION_PENDING`, `AUDCLNT_ERR(0x00b)` (audioclient.h): a stream reset is in progress.
pub const AUDCLNT_E_BUFFER_OPERATION_PENDING: i32 = hresult(0x8889_000B);
/// `AUDCLNT_E_ENDPOINT_CREATE_FAILED`, `AUDCLNT_ERR(0x00f)` (audioclient.h).
pub const AUDCLNT_E_ENDPOINT_CREATE_FAILED: i32 = hresult(0x8889_000F);
/// `AUDCLNT_E_SERVICE_NOT_RUNNING`, `AUDCLNT_ERR(0x010)` (audioclient.h).
pub const AUDCLNT_E_SERVICE_NOT_RUNNING: i32 = hresult(0x8889_0010);
/// `AUDCLNT_E_RESOURCES_INVALIDATED`, `AUDCLNT_ERR(0x026)` (audioclient.h).
pub const AUDCLNT_E_RESOURCES_INVALIDATED: i32 = hresult(0x8889_0026);

/// Where an open failed.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum OpenStep {
    /// `GetDefaultAudioEndpoint`, when no device was chosen from the list.
    FindDefault,
    /// `GetDevice` with the identifier the list gave.
    FindById,
    /// `Activate`, `GetMixFormat`, `Initialize`, `SetEventHandle`, `GetService` or `Start`.
    Open,
}

/// Why a running capture's stream went away. Only diagnostics tell the two apart: the session hears
/// `interrupted` for both (ruling S5).
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Interruption {
    /// The device is no longer active: unplugged or disabled.
    DeviceRemoved,
    /// The stream was closed with the device still there: its format changed, another app took it exclusively,
    /// the audio service stopped, or a Remote Desktop session was disconnected.
    StreamClosed,
}

/// What a failed open means.
///
/// `E_ACCESSDENIED` is [`AccessDenied`](CaptureFailure::AccessDenied) at every step (ruling W1). Any failure to
/// find the device the list chose is [`DeviceUnavailable`](CaptureFailure::DeviceUnavailable): it is gone, and the
/// start never falls back to another one. [`NOT_FOUND`] for the default (there is no microphone) is
/// `DeviceUnavailable` too. While opening, a device that was invalidated, could not be created or is held
/// exclusively is `DeviceUnavailable`. Everything else is [`Failed`](CaptureFailure::Failed).
pub fn open_failure(step: OpenStep, hr: i32) -> CaptureFailure {
    match (step, hr) {
        (_, E_ACCESSDENIED) => CaptureFailure::AccessDenied,
        (OpenStep::FindDefault, NOT_FOUND) => CaptureFailure::DeviceUnavailable,
        (OpenStep::FindById, _) => CaptureFailure::DeviceUnavailable,
        (
            OpenStep::Open,
            AUDCLNT_E_DEVICE_INVALIDATED
            | AUDCLNT_E_ENDPOINT_CREATE_FAILED
            | AUDCLNT_E_DEVICE_IN_USE,
        ) => CaptureFailure::DeviceUnavailable,
        _ => CaptureFailure::Failed,
    }
}

/// What a failed read from a running stream means.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum ReadOutcome {
    /// Nothing to report: this pass read nothing, and the next wake tries again.
    SkipPass,
    /// The stream went away.
    Interrupted(Interruption),
    /// The capture broke.
    Failed(CaptureFailure),
}

/// `AUDCLNT_E_BUFFER_OPERATION_PENDING` skips the pass. `AUDCLNT_E_DEVICE_INVALIDATED` is a removed device when
/// the endpoint is no longer active, otherwise a closed stream; `AUDCLNT_E_RESOURCES_INVALIDATED` and
/// `AUDCLNT_E_SERVICE_NOT_RUNNING` are a closed stream. `E_ACCESSDENIED` fails with `AccessDenied`; anything
/// else fails with `Failed`.
pub fn read_outcome(hr: i32, device_active: bool) -> ReadOutcome {
    match hr {
        AUDCLNT_E_BUFFER_OPERATION_PENDING => ReadOutcome::SkipPass,
        AUDCLNT_E_DEVICE_INVALIDATED if !device_active => {
            ReadOutcome::Interrupted(Interruption::DeviceRemoved)
        }
        AUDCLNT_E_DEVICE_INVALIDATED
        | AUDCLNT_E_RESOURCES_INVALIDATED
        | AUDCLNT_E_SERVICE_NOT_RUNNING => ReadOutcome::Interrupted(Interruption::StreamClosed),
        E_ACCESSDENIED => ReadOutcome::Failed(CaptureFailure::AccessDenied),
        _ => ReadOutcome::Failed(CaptureFailure::Failed),
    }
}
