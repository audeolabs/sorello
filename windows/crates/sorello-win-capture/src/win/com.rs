//! Owners for the Win32 resources the capture shell holds, each released in its `Drop`.

use std::ffi::c_void;

use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::System::Com::StructuredStorage::{PROPVARIANT, PropVariantClear};
use windows::Win32::System::Com::{
    COINIT, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, COINIT_MULTITHREADED, CoInitializeEx,
    CoTaskMemFree, CoUninitialize,
};
use windows::Win32::System::Threading::{
    AvRevertMmThreadCharacteristics, AvSetMmThreadCharacteristicsW, CreateEventW, SetEvent,
};
use windows::Win32::System::Variant::VT_LPWSTR;
use windows::Win32::UI::Shell::PropertiesSystem::IPropertyStore;
use windows::core::{PCWSTR, PWSTR, w};

use windows::Win32::Foundation::PROPERTYKEY;

/// COM joined on this thread; left when dropped, on the same thread (it is neither `Send` nor `Sync`).
pub(super) struct Apartment {
    _not_send: std::marker::PhantomData<*const ()>,
}

impl Apartment {
    /// Joins the multithreaded apartment, for a thread that waits on kernel events and never pumps messages.
    pub(super) fn multithreaded() -> Result<Self, i32> {
        Self::join(COINIT_MULTITHREADED)
    }

    /// Joins a single-threaded apartment, as `ShellExecuteW` asks of its caller.
    pub(super) fn single_threaded() -> Result<Self, i32> {
        Self::join(COINIT(
            COINIT_APARTMENTTHREADED.0 | COINIT_DISABLE_OLE1DDE.0,
        ))
    }

    fn join(model: COINIT) -> Result<Self, i32> {
        // SAFETY: the reserved argument must be None. Every success (S_OK, or S_FALSE when this thread had already
        // joined that apartment) is balanced by the CoUninitialize in Drop, on this thread, since the value cannot
        // leave it. A failure (RPC_E_CHANGED_MODE) joined nothing and is not balanced.
        let result = unsafe { CoInitializeEx(None, model) };
        if result.is_ok() {
            Ok(Self {
                _not_send: std::marker::PhantomData,
            })
        } else {
            Err(result.0)
        }
    }
}

impl Drop for Apartment {
    fn drop(&mut self) {
        // SAFETY: balances the successful CoInitializeEx made on this thread when the value was made. Every COM
        // object this thread used is released before (owners declare the apartment last or drop it last).
        unsafe { CoUninitialize() };
    }
}

/// An unnamed auto-reset event, closed when dropped. Signalled from any thread.
pub(super) struct Event(HANDLE);

// SAFETY: an event handle is a process-wide kernel object reference. SetEvent and the wait functions may use it
// from any thread; the handle is closed only in Drop, when no other reference to this value remains.
unsafe impl Send for Event {}
// SAFETY: as above; `set` and `handle` only read the handle value.
unsafe impl Sync for Event {}

impl Event {
    /// A new auto-reset event, not signalled.
    pub(super) fn new() -> Result<Self, i32> {
        // SAFETY: default security (None), auto-reset (false), not signalled (false), unnamed (null). The returned
        // handle is owned by the value and closed once in Drop.
        unsafe { CreateEventW(None, false, false, PCWSTR::null()) }
            .map(Self)
            .map_err(|error| error.code().0)
    }

    /// Signals the event. A failure here could only mean the handle is invalid, which ownership rules out; it is
    /// ignored, and the waiter's timeout still ends its wait.
    pub(super) fn set(&self) {
        // SAFETY: the handle is a valid event handle for as long as `self` lives.
        let _ = unsafe { SetEvent(self.0) };
    }

    /// The handle, valid while `self` lives.
    pub(super) const fn handle(&self) -> HANDLE {
        self.0
    }
}

impl Drop for Event {
    fn drop(&mut self) {
        // SAFETY: the handle came from CreateEventW, is owned only by this value, and is closed exactly once.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

/// Takes ownership of a string the callee allocated with `CoTaskMemAlloc` (as `IMMDevice::GetId` does), copies it,
/// and frees it. `None` when it is null or not valid UTF-16.
pub(super) fn take_co_string(text: PWSTR) -> Option<String> {
    if text.is_null() {
        return None;
    }
    // SAFETY: a non-null PWSTR from GetId points to a null-terminated UTF-16 string that the caller owns; it is
    // read here, before it is freed below.
    let copied = unsafe { text.to_string() }.ok();
    // SAFETY: the string was allocated with CoTaskMemAlloc (GetId's contract), is freed once, and not used after.
    unsafe { CoTaskMemFree(Some(text.0 as *const c_void)) };
    copied
}

/// A property's value, cleared when dropped.
struct PropVariant(PROPVARIANT);

impl Drop for PropVariant {
    fn drop(&mut self) {
        // SAFETY: the value came from IPropertyStore::GetValue, which the caller must clear with PropVariantClear;
        // it is cleared exactly once. A failure leaves nothing to do.
        let _ = unsafe { PropVariantClear(&mut self.0) };
    }
}

/// A string property, or `None` when it is absent, not a `VT_LPWSTR`, or unreadable.
pub(super) fn string_property(store: &IPropertyStore, key: &PROPERTYKEY) -> Option<String> {
    // SAFETY: `key` points to a valid PROPERTYKEY for the call; the returned PROPVARIANT is owned by the guard.
    let value = PropVariant(unsafe { store.GetValue(key) }.ok()?);
    // SAFETY: reading the union's tag is always valid; the string field is read only when the tag says VT_LPWSTR,
    // and it stays valid until the guard clears the value at the end of this function.
    unsafe {
        let inner = &value.0.Anonymous.Anonymous;
        if inner.vt != VT_LPWSTR || inner.Anonymous.pwszVal.is_null() {
            return None;
        }
        inner.Anonymous.pwszVal.to_string().ok()
    }
}

/// This thread registered with MMCSS's "Audio" task; reverted when dropped, on the same thread.
pub(super) struct Mmcss {
    task: HANDLE,
    _not_send: std::marker::PhantomData<*const ()>,
}

impl Mmcss {
    /// Registers this thread, or `None` when MMCSS refuses (the thread then runs at its normal priority).
    pub(super) fn audio() -> Option<Self> {
        let mut index = 0_u32;
        // SAFETY: the task name is a static null-terminated string; `index` must be 0 on the first call for this
        // thread and is written by the call. The handle is reverted in Drop on this thread (the value is !Send).
        let task = unsafe { AvSetMmThreadCharacteristicsW(w!("Audio"), &mut index) }.ok()?;
        Some(Self {
            task,
            _not_send: std::marker::PhantomData,
        })
    }
}

impl Drop for Mmcss {
    fn drop(&mut self) {
        // SAFETY: the handle came from AvSetMmThreadCharacteristicsW on this thread and is reverted once.
        let _ = unsafe { AvRevertMmThreadCharacteristics(self.task) };
    }
}
