//! The Win32 shell: gathers facts, calls the portable half, and does what it decided. Compiled only for Windows.

mod capture;
mod com;
mod devices;
mod privacy;
mod watcher;

pub use capture::wasapi_capturer;
pub use privacy::open_microphone_privacy_settings;
pub use watcher::DeviceWatcher;

/// The portable half spells out Windows' constants so it needs no Windows crate; these assertions prove, at compile
/// time, that each one equals the bindings' value where the bindings define it.
mod constants {
    use windows::Win32::Foundation::{E_ACCESSDENIED, E_OUTOFMEMORY, ERROR_NOT_FOUND};
    use windows::Win32::Media::Audio as audio;
    use windows::Win32::Media::KernelStreaming::{
        KSDATAFORMAT_SUBTYPE_PCM, WAVE_FORMAT_EXTENSIBLE,
    };
    use windows::Win32::Media::Multimedia::{
        KSDATAFORMAT_SUBTYPE_IEEE_FLOAT, WAVE_FORMAT_IEEE_FLOAT,
    };
    use windows::core::GUID;

    use crate::format::{self, GuidFields};
    use crate::outcome;

    const fn same_guid(guid: GUID, fields: GuidFields) -> bool {
        let mut index = 0;
        while index < 8 {
            if guid.data4[index] != fields.3[index] {
                return false;
            }
            index += 1;
        }
        guid.data1 == fields.0 && guid.data2 == fields.1 && guid.data3 == fields.2
    }

    const _: () = assert!(outcome::E_ACCESSDENIED == E_ACCESSDENIED.0);
    const _: () = assert!(outcome::E_OUTOFMEMORY == E_OUTOFMEMORY.0);
    // HRESULT_FROM_WIN32: severity error, FACILITY_WIN32 (7), the low 16 bits of the code.
    const _: () = assert!(outcome::NOT_FOUND as u32 == 0x8007_0000 | (ERROR_NOT_FOUND.0 & 0xFFFF));
    const _: () =
        assert!(outcome::AUDCLNT_E_DEVICE_INVALIDATED == audio::AUDCLNT_E_DEVICE_INVALIDATED.0);
    const _: () =
        assert!(outcome::AUDCLNT_E_UNSUPPORTED_FORMAT == audio::AUDCLNT_E_UNSUPPORTED_FORMAT.0);
    const _: () = assert!(outcome::AUDCLNT_E_DEVICE_IN_USE == audio::AUDCLNT_E_DEVICE_IN_USE.0);
    const _: () = assert!(
        outcome::AUDCLNT_E_BUFFER_OPERATION_PENDING == audio::AUDCLNT_E_BUFFER_OPERATION_PENDING.0
    );
    const _: () = assert!(
        outcome::AUDCLNT_E_ENDPOINT_CREATE_FAILED == audio::AUDCLNT_E_ENDPOINT_CREATE_FAILED.0
    );
    const _: () =
        assert!(outcome::AUDCLNT_E_SERVICE_NOT_RUNNING == audio::AUDCLNT_E_SERVICE_NOT_RUNNING.0);
    const _: () = assert!(
        outcome::AUDCLNT_E_RESOURCES_INVALIDATED == audio::AUDCLNT_E_RESOURCES_INVALIDATED.0
    );
    const _: () = assert!(format::WAVE_FORMAT_PCM as u32 == audio::WAVE_FORMAT_PCM);
    const _: () = assert!(format::WAVE_FORMAT_IEEE_FLOAT as u32 == WAVE_FORMAT_IEEE_FLOAT);
    const _: () = assert!(format::WAVE_FORMAT_EXTENSIBLE as u32 == WAVE_FORMAT_EXTENSIBLE);
    const _: () = assert!(same_guid(KSDATAFORMAT_SUBTYPE_PCM, format::SUBTYPE_PCM));
    const _: () = assert!(same_guid(
        KSDATAFORMAT_SUBTYPE_IEEE_FLOAT,
        format::SUBTYPE_IEEE_FLOAT
    ));
}
