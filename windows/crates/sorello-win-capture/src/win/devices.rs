//! Reading the list of microphones.

use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Foundation::PROPERTYKEY;
use windows::Win32::Media::Audio::{
    DEVICE_STATE_ACTIVE, IMMDevice, IMMDeviceEnumerator, eCapture, eConsole,
};
use windows::Win32::System::Com::STGM_READ;
use windows::core::GUID;

use super::com::{string_property, take_co_string};
use crate::device::InputDevice;

/// `PKEY_AudioEndpoint_StableId`: `{1da5d803-d492-4edd-8c23-e0c0ffee7f0e}`, pid 12. The `windows` crate 0.62 and
/// llvm-mingw's headers lack it. The GUID is the one every `PKEY_AudioEndpoint_*` key shares (mingw's `mmdeviceapi.h`
/// defines pids 0–8 with it); pid 12 is as the Windows SDK 10.0.26100 `mmdeviceapi.h` defines it, read from SDL's copy
/// (`SDL_PKEY_AudioEndpoint_StableId`). Checked on Windows by `VERIFICATION.md`, sorello-win-capture, row 10.
pub(super) const PKEY_AUDIO_ENDPOINT_STABLE_ID: PROPERTYKEY = PROPERTYKEY {
    fmtid: GUID::from_u128(0x1da5d803_d492_4edd_8c23_e0c0ffee7f0e),
    pid: 12,
};

/// The endpoint ID of the console-role default capture endpoint, or `None` when there is none.
fn default_endpoint_id(enumerator: &IMMDeviceEnumerator) -> Option<String> {
    // SAFETY: plain COM calls on a live enumerator; the device is released when it goes out of scope.
    let device = unsafe { enumerator.GetDefaultAudioEndpoint(eCapture, eConsole) }.ok()?;
    endpoint_id(&device)
}

/// `IMMDevice::GetId`, copied and freed.
pub(super) fn endpoint_id(device: &IMMDevice) -> Option<String> {
    // SAFETY: GetId allocates the string; `take_co_string` frees it.
    take_co_string(unsafe { device.GetId() }.ok()?)
}

/// Every active capture endpoint, in the order Windows lists them. An endpoint that cannot be read while it is
/// being listed (it went away meanwhile) is left out.
pub(super) fn list(enumerator: &IMMDeviceEnumerator) -> Result<Vec<InputDevice>, i32> {
    let default = default_endpoint_id(enumerator);
    // SAFETY: plain COM calls on a live enumerator; the collection is released when it goes out of scope.
    let collection = unsafe { enumerator.EnumAudioEndpoints(eCapture, DEVICE_STATE_ACTIVE) }
        .map_err(|error| error.code().0)?;
    // SAFETY: as above.
    let count = unsafe { collection.GetCount() }.map_err(|error| error.code().0)?;
    let mut devices = Vec::with_capacity(count as usize);
    for index in 0..count {
        // SAFETY: `index` is below the count the collection gave.
        let Ok(device) = (unsafe { collection.Item(index) }) else {
            continue;
        };
        let Some(endpoint) = endpoint_id(&device) else {
            continue;
        };
        // SAFETY: STGM_READ opens the endpoint's property store for reading; it is released at the end of the
        // iteration.
        let store = unsafe { device.OpenPropertyStore(STGM_READ) }.ok();
        let stable = store
            .as_ref()
            .and_then(|store| string_property(store, &PKEY_AUDIO_ENDPOINT_STABLE_ID));
        let name = store
            .as_ref()
            .and_then(|store| string_property(store, &PKEY_Device_FriendlyName))
            .unwrap_or_default();
        devices.push(InputDevice {
            is_default: default.as_deref() == Some(endpoint.as_str()),
            id: stable.unwrap_or_else(|| endpoint.clone()),
            endpoint_id: endpoint,
            name,
        });
    }
    Ok(devices)
}
