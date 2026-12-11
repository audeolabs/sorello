//! The device watcher: hears Windows' notices about capture endpoints and hands the app the whole list again.

use std::panic::AssertUnwindSafe;
use std::sync::Arc;
use std::thread::{self, JoinHandle};

use sorello_core::Diagnostics;
use windows::Win32::Foundation::{PROPERTYKEY, WAIT_OBJECT_0};
use windows::Win32::Media::Audio::{
    DEVICE_STATE, EDataFlow, ERole, IMMDeviceEnumerator, IMMNotificationClient,
    IMMNotificationClient_Impl, MMDeviceEnumerator,
};
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance};
use windows::Win32::System::Threading::{INFINITE, WaitForMultipleObjects};
use windows::core::PCWSTR;
use windows_core::implement;

use super::com::{Apartment, Event};
use super::devices;
use crate::device::{DeviceListChanges, InputDevice};
use crate::diagnostic::CaptureDiagnostic;
use crate::unwind::contain;

/// Watches the capture endpoints and hands every changed list, in picker order, to its callback, on the watcher's
/// own thread. The first list is handed over as soon as the watcher runs. Stops when dropped.
pub struct DeviceWatcher {
    quit: Arc<Event>,
    thread: Option<JoinHandle<()>>,
}

impl DeviceWatcher {
    /// Starts watching. `on_list` must return promptly; it runs on the watcher's thread. `Err` carries the
    /// HRESULT (or `E_FAIL` when the thread could not be started) and nothing is watched.
    pub fn start(
        on_list: impl FnMut(Vec<InputDevice>) + Send + 'static,
        diagnostics: Diagnostics,
    ) -> Result<Self, i32> {
        let quit = Arc::new(Event::new()?);
        let thread = {
            let quit = Arc::clone(&quit);
            thread::Builder::new()
                .name("device watcher".into())
                .spawn(move || {
                    if let Err(code) = watch(&quit, on_list, &diagnostics) {
                        diagnostics.record(CaptureDiagnostic::WatcherFailed { code });
                    }
                })
                .map_err(|_| i32::from_ne_bytes(0x8000_4005_u32.to_ne_bytes()))?
        };
        Ok(Self {
            quit,
            thread: Some(thread),
        })
    }
}

impl Drop for DeviceWatcher {
    /// Stops the watcher and waits for its thread, which unregisters its callback and leaves COM.
    fn drop(&mut self) {
        self.quit.set();
        if let Some(thread) = self.thread.take() {
            // A panic on the watcher has been reported by the panic hook; there is nothing more to do.
            let _ = thread.join();
        }
    }
}

/// The watcher thread.
fn watch(
    quit: &Event,
    mut on_list: impl FnMut(Vec<InputDevice>),
    diagnostics: &Diagnostics,
) -> Result<(), i32> {
    let code = |error: windows::core::Error| error.code().0;
    let _apartment = Apartment::multithreaded()?;
    // SAFETY: COM is initialised on this thread for longer than the enumerator lives (it is declared after the
    // apartment, so dropped before it); no aggregation.
    let enumerator: IMMDeviceEnumerator =
        unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }.map_err(code)?;
    let changed = Arc::new(Event::new()?);
    let client: IMMNotificationClient = Notifier {
        changed: Arc::clone(&changed),
        diagnostics: diagnostics.clone(),
    }
    .into();
    // Registered before the first read, so no change between the two is missed.
    // SAFETY: the registration takes no reference of its own (Microsoft's page for this method); the guard below
    // holds `client` until it has been unregistered, on this thread, outside any callback.
    unsafe { enumerator.RegisterEndpointNotificationCallback(&client) }.map_err(code)?;
    // Declared after the enumerator, so dropped before it; dropped on every way out, a panic in `on_list` included.
    let _registration = Registration {
        enumerator: &enumerator,
        client,
    };

    let mut changes = DeviceListChanges::new();
    let mut read = |on_list: &mut dyn FnMut(Vec<InputDevice>)| {
        // A list that cannot be read is skipped; the next notice reads it again.
        if let Ok(devices) = devices::list(&enumerator)
            && let Some(changed) = changes.offer(devices)
        {
            on_list(changed);
        }
    };
    read(&mut on_list);
    let handles = [changed.handle(), quit.handle()];
    loop {
        // SAFETY: both handles are valid events for the duration of the call.
        let woke = unsafe { WaitForMultipleObjects(&handles, false, INFINITE) };
        if woke == WAIT_OBJECT_0 {
            read(&mut on_list);
        } else {
            // The quit event, or a failed wait: either way the watcher stops.
            break;
        }
    }
    Ok(())
}

/// A registered notification client. `RegisterEndpointNotificationCallback` does not AddRef the client, so the
/// client must outlive its registration: this holds the client and unregisters it when dropped, on the thread that
/// registered it, outside any callback. Without it, a panic in the app's `on_list` would unwind past the
/// unregistration and free the client while Windows can still call it.
struct Registration<'a> {
    enumerator: &'a IMMDeviceEnumerator,
    client: IMMNotificationClient,
}

impl Drop for Registration<'_> {
    fn drop(&mut self) {
        // SAFETY: unregisters the client this value holds, which was registered on this enumerator, on this
        // thread, outside any callback; the client is released only after this returns (field drop follows).
        let _ = unsafe {
            self.enumerator
                .UnregisterEndpointNotificationCallback(&self.client)
        };
    }
}

/// The notification client. Every callback only signals `changed`: it never blocks, never registers or
/// unregisters, and holds no device, as `IMMNotificationClient`'s rules require. No panic leaves one (ruling W21):
/// each answers `S_OK`, which tells the audio service to carry on.
#[implement(IMMNotificationClient)]
struct Notifier {
    changed: Arc<Event>,
    diagnostics: Diagnostics,
}

impl Notifier {
    /// Signals that the list may have changed. A panic is recorded and the notification still answered as handled.
    fn signal(&self) -> windows::core::Result<()> {
        contain(
            // Setting an event changes nothing of ours that a panic could leave half-done.
            AssertUnwindSafe(|| self.changed.set()),
            AssertUnwindSafe(|| {
                self.diagnostics
                    .record(CaptureDiagnostic::DeviceNotificationPanicked);
            }),
            (),
        );
        Ok(())
    }
}

impl IMMNotificationClient_Impl for Notifier_Impl {
    fn OnDeviceStateChanged(
        &self,
        _device: &PCWSTR,
        _state: DEVICE_STATE,
    ) -> windows::core::Result<()> {
        self.signal()
    }

    fn OnDeviceAdded(&self, _device: &PCWSTR) -> windows::core::Result<()> {
        self.signal()
    }

    fn OnDeviceRemoved(&self, _device: &PCWSTR) -> windows::core::Result<()> {
        self.signal()
    }

    fn OnDefaultDeviceChanged(
        &self,
        _flow: EDataFlow,
        _role: ERole,
        _device: &PCWSTR,
    ) -> windows::core::Result<()> {
        self.signal()
    }

    fn OnPropertyValueChanged(
        &self,
        _device: &PCWSTR,
        _key: &PROPERTYKEY,
    ) -> windows::core::Result<()> {
        self.signal()
    }
}
