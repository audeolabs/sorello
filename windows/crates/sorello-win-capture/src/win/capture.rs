//! WASAPI shared-mode capture: the opener and the running stream the worker drives.

use std::ffi::c_void;
use std::sync::Arc;
use std::time::Duration;

use sorello_core::Diagnostics;
use windows::Win32::Foundation::WAIT_FAILED;
use windows::Win32::Media::Audio::{
    AUDCLNT_BUFFERFLAGS_DATA_DISCONTINUITY, AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_SHAREMODE_SHARED,
    AUDCLNT_STREAMFLAGS_EVENTCALLBACK, DEVICE_STATE_ACTIVE, IAudioCaptureClient, IAudioClient,
    IMMDevice, IMMDeviceEnumerator, MMDeviceEnumerator, WAVEFORMATEX, WAVEFORMATEXTENSIBLE,
    eCapture, eConsole,
};
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance, CoTaskMemFree};
use windows::Win32::System::Threading::WaitForMultipleObjects;
use windows::core::HSTRING;

use super::com::{Apartment, Event, Mmcss};
use super::devices;
use crate::convert::Packet;
use crate::device::{IfAbsent, OpenPlan, open_plan};
use crate::diagnostic::OpenError;
use crate::format::{ExtensibleFields, MixFormat, WAVE_FORMAT_EXTENSIBLE, WaveFormatFields};
use crate::outcome::OpenStep;
use crate::worker::{Capturer, OpenSource, RunningSource, SystemClock, Waker};

/// `E_FAIL` (winerror.h), for a failure that has no HRESULT of its own.
const E_FAIL: i32 = i32::from_ne_bytes(0x8000_4005_u32.to_ne_bytes());

/// The capture adapter on WASAPI: a [`Capturer`] whose worker opens the default or chosen microphone in shared
/// mode, event driven. Never fails to build; if the worker's wake event cannot be made, every start fails.
pub fn wasapi_capturer(diagnostics: Diagnostics) -> Capturer {
    let wake = Event::new().map(Arc::new);
    let waker = Arc::new(WakeEvent(wake.as_ref().ok().cloned()));
    Capturer::new(
        waker,
        move || WasapiOpener::new(wake),
        SystemClock,
        diagnostics,
    )
}

/// Sets the worker's wake event, from any thread.
struct WakeEvent(Option<Arc<Event>>);

impl Waker for WakeEvent {
    fn wake(&self) {
        if let Some(event) = &self.0 {
            event.set();
        }
    }
}

/// The worker's COM state, made on the worker thread when it starts and dropped there when it ends.
struct WasapiOpener {
    // Field order is drop order: the enumerator is released before the apartment is left.
    ready: Result<Ready, OpenError>,
}

struct Ready {
    enumerator: IMMDeviceEnumerator,
    wake: Arc<Event>,
    _apartment: Apartment,
}

impl WasapiOpener {
    fn new(wake: Result<Arc<Event>, i32>) -> Self {
        let failed = |code| OpenError::Call {
            step: OpenStep::Open,
            code,
        };
        let ready = (|| {
            let wake = wake.map_err(failed)?;
            let apartment = Apartment::multithreaded().map_err(failed)?;
            // SAFETY: COM is initialised on this thread (the apartment above outlives the enumerator, see Ready's
            // field order); no aggregation.
            let enumerator: IMMDeviceEnumerator =
                unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }
                    .map_err(|error| failed(error.code().0))?;
            Ok(Ready {
                enumerator,
                wake,
                _apartment: apartment,
            })
        })();
        Self { ready }
    }
}

impl OpenSource for WasapiOpener {
    fn open(&mut self, chosen_id: Option<&str>) -> Result<Box<dyn RunningSource>, OpenError> {
        let ready = self.ready.as_ref().map_err(|error| *error)?;
        let call = |step| {
            move |error: windows::core::Error| OpenError::Call {
                step,
                code: error.code().0,
            }
        };

        // A list that cannot be read is an empty one: a chosen microphone is then asked for directly.
        let devices = devices::list(&ready.enumerator).unwrap_or_default();
        let system_default = || {
            // SAFETY: plain COM call on a live enumerator.
            unsafe { ready.enumerator.GetDefaultAudioEndpoint(eCapture, eConsole) }
                .map_err(call(OpenStep::FindDefault))
        };
        let device: IMMDevice = match open_plan(&devices, chosen_id) {
            OpenPlan::Find { id, if_absent } => {
                // SAFETY: the identifier is a null-terminated wide string for the duration of the call.
                let found = unsafe { ready.enumerator.GetDevice(&HSTRING::from(id)) };
                match (found, if_absent) {
                    (Ok(device), IfAbsent::Fail) => device,
                    (Err(error), IfAbsent::Fail) => return Err(call(OpenStep::FindById)(error)),
                    // GetDevice also finds disabled and unplugged endpoints, so "absent" includes not active.
                    (Ok(device), IfAbsent::UseDefault) if is_active(&device) => device,
                    (_, IfAbsent::UseDefault) => system_default()?,
                }
            }
            OpenPlan::SystemDefault => system_default()?,
        };
        // Made before the client, so that on every early return below the client is released before the event is
        // closed (locals drop in reverse order), as it is in WasapiSource: the engine may still use a handle it was
        // given with SetEventHandle until the stream is released.
        let audio = Event::new().map_err(|code| OpenError::Call {
            step: OpenStep::Open,
            code,
        })?;
        // SAFETY: no activation parameters; the client is released before the device (WasapiSource's field order).
        let client: IAudioClient =
            unsafe { device.Activate(CLSCTX_ALL, None) }.map_err(call(OpenStep::Open))?;
        let mix = MixFormatBlock::of(&client).map_err(call(OpenStep::Open))?;
        let format = MixFormat::from_fields(&mix.fields()).map_err(OpenError::Format)?;
        // SAFETY: shared mode in the engine's own mix format, which it always accepts; event driven; buffer and
        // period 0 (the engine's defaults, which shared mode requires of an event-driven stream); the format
        // pointer stays valid through the call (freed when `mix` drops); no session GUID.
        unsafe {
            client.Initialize(
                AUDCLNT_SHAREMODE_SHARED,
                AUDCLNT_STREAMFLAGS_EVENTCALLBACK,
                0,
                0,
                mix.pointer(),
                None,
            )
        }
        .map_err(call(OpenStep::Open))?;
        drop(mix);
        // SAFETY: the event outlives the stream: WasapiSource releases the client before it closes the event.
        unsafe { client.SetEventHandle(audio.handle()) }.map_err(call(OpenStep::Open))?;
        // SAFETY: plain COM call on an initialised client.
        let capture: IAudioCaptureClient =
            unsafe { client.GetService() }.map_err(call(OpenStep::Open))?;
        let priority = Mmcss::audio();
        let mut source = WasapiSource {
            capture,
            client,
            device,
            audio,
            wake: Arc::clone(&ready.wake),
            priority,
            format,
            running: false,
        };
        // SAFETY: plain COM call on an initialised client whose event handle is set.
        unsafe { source.client.Start() }.map_err(call(OpenStep::Open))?;
        source.running = true;
        Ok(Box::new(source))
    }
}

/// Whether the endpoint is `DEVICE_STATE_ACTIVE` now. A failed `GetState` counts as not active.
fn is_active(device: &IMMDevice) -> bool {
    // SAFETY: plain COM call on a live device; the state is written to a local the bindings own.
    unsafe { device.GetState() }.is_ok_and(|state| state == DEVICE_STATE_ACTIVE)
}

/// The mix format `GetMixFormat` allocated, freed when dropped.
struct MixFormatBlock(*mut WAVEFORMATEX);

impl MixFormatBlock {
    fn of(client: &IAudioClient) -> windows::core::Result<Self> {
        // SAFETY: on success the pointer is a CoTaskMemAlloc'ed WAVEFORMATEX (or larger) that the caller frees.
        let pointer = unsafe { client.GetMixFormat() }?;
        if pointer.is_null() {
            return Err(windows::core::Error::from_hresult(windows::core::HRESULT(
                E_FAIL,
            )));
        }
        Ok(Self(pointer))
    }

    const fn pointer(&self) -> *const WAVEFORMATEX {
        self.0
    }

    /// Copies the fields out. The structure is packed, so each is read unaligned.
    fn fields(&self) -> WaveFormatFields {
        // SAFETY: the pointer is non-null and points to at least a WAVEFORMATEX for as long as `self` lives.
        let base = unsafe { self.0.read_unaligned() };
        // WAVEFORMATEXTENSIBLE adds 22 bytes after WAVEFORMATEX, and cbSize says how many bytes follow it.
        let extensible = (base.wFormatTag == WAVE_FORMAT_EXTENSIBLE
            && usize::from(base.cbSize)
                >= size_of::<WAVEFORMATEXTENSIBLE>() - size_of::<WAVEFORMATEX>())
        .then(|| {
            // SAFETY: cbSize covers the extensible part, so the allocation holds a whole WAVEFORMATEXTENSIBLE.
            let whole = unsafe { self.0.cast::<WAVEFORMATEXTENSIBLE>().read_unaligned() };
            // SAFETY: for a PCM or float sub-format the union holds wValidBitsPerSample; every member is a u16,
            // so reading it is defined whatever it holds.
            let valid = unsafe { whole.Samples.wValidBitsPerSample };
            let sub = whole.SubFormat;
            ExtensibleFields {
                valid_bits_per_sample: valid,
                sub_format: (sub.data1, sub.data2, sub.data3, sub.data4),
            }
        });
        WaveFormatFields {
            tag: base.wFormatTag,
            channels: base.nChannels,
            samples_per_sec: base.nSamplesPerSec,
            block_align: base.nBlockAlign,
            bits_per_sample: base.wBitsPerSample,
            extensible,
        }
    }
}

impl Drop for MixFormatBlock {
    fn drop(&mut self) {
        // SAFETY: GetMixFormat allocated it with CoTaskMemAlloc; freed once, and never read after.
        unsafe { CoTaskMemFree(Some(self.0 as *const c_void)) };
    }
}

/// One running stream. Field order is drop order: the capture client, the audio client and the device are
/// released, then the audio event is closed, then the thread's priority is reverted.
struct WasapiSource {
    capture: IAudioCaptureClient,
    client: IAudioClient,
    device: IMMDevice,
    audio: Event,
    wake: Arc<Event>,
    priority: Option<Mmcss>,
    format: MixFormat,
    running: bool,
}

impl RunningSource for WasapiSource {
    fn format(&self) -> MixFormat {
        self.format
    }

    fn raised_priority(&self) -> bool {
        self.priority.is_some()
    }

    fn wait(&mut self, timeout: Duration) {
        let handles = [self.audio.handle(), self.wake.handle()];
        let millis = u32::try_from(timeout.as_millis()).unwrap_or(u32::MAX);
        // SAFETY: both handles are valid events for the duration of the call (owned by self).
        let result = unsafe { WaitForMultipleObjects(&handles, false, millis) };
        if result == WAIT_FAILED {
            // Cannot happen with valid handles. Sleeping keeps a broken wait from spinning the worker.
            std::thread::sleep(timeout);
        }
    }

    fn drain(&mut self, each: &mut dyn FnMut(Packet<'_>, bool)) -> Result<(), i32> {
        let frame_bytes = self.format.frame_bytes();
        loop {
            let mut data: *mut u8 = std::ptr::null_mut();
            let mut frames = 0_u32;
            let mut flags = 0_u32;
            // SAFETY: the out-pointers are valid locals; the positions are not wanted. GetBuffer and ReleaseBuffer
            // are called alternately on this one thread, as required.
            unsafe {
                self.capture
                    .GetBuffer(&mut data, &mut frames, &mut flags, None, None)
            }
            .map_err(|error| error.code().0)?;
            // AUDCLNT_S_BUFFER_EMPTY: no packet, nothing acquired, nothing to release.
            if frames == 0 {
                return Ok(());
            }
            let lost = flags & (AUDCLNT_BUFFERFLAGS_DATA_DISCONTINUITY.0 as u32) != 0;
            if flags & (AUDCLNT_BUFFERFLAGS_SILENT.0 as u32) != 0 || data.is_null() {
                each(Packet::Silent { frames }, lost);
            } else {
                // SAFETY: the packet holds `frames` whole frames of the stream's format, valid until ReleaseBuffer
                // below; the slice does not outlive this block.
                let bytes =
                    unsafe { std::slice::from_raw_parts(data, frames as usize * frame_bytes) };
                each(Packet::Audio(bytes), lost);
            }
            // SAFETY: releases the whole packet just read, as the API requires.
            unsafe { self.capture.ReleaseBuffer(frames) }.map_err(|error| error.code().0)?;
        }
    }

    fn device_active(&self) -> bool {
        is_active(&self.device)
    }

    fn stop(&mut self) {
        if self.running {
            self.running = false;
            // SAFETY: plain COM call on a started client. A failure leaves the stream to be released anyway.
            let _ = unsafe { self.client.Stop() };
        }
    }
}

impl Drop for WasapiSource {
    fn drop(&mut self) {
        // The worker stops a stream before it drops it; this covers any path that does not.
        self.stop();
    }
}
