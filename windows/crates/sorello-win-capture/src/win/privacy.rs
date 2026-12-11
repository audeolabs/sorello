//! Opening Windows' microphone privacy page, for the notice shown when access is denied (ruling W1).

use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::{PCWSTR, w};

use super::com::Apartment;

/// Opens Settings at Privacy & security → Microphone (`ms-settings:privacy-microphone`). Sorello never changes the
/// setting itself. Call it on the UI thread when the user presses the button. `Err` carries what `ShellExecuteW`
/// returned (a value of 32 or less).
pub fn open_microphone_privacy_settings() -> Result<(), usize> {
    // ShellExecuteW wants COM initialised as a single-threaded apartment. If this thread is already in another
    // apartment, joining fails and the call goes ahead in the apartment the thread has.
    let _apartment = Apartment::single_threaded().ok();
    // SAFETY: no owner window; every string is a static null-terminated literal or null; the call returns a
    // pseudo-HINSTANCE that is only compared, never used as a handle.
    let result = unsafe {
        ShellExecuteW(
            None,
            w!("open"),
            w!("ms-settings:privacy-microphone"),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    };
    // Documented: a value greater than 32 means success.
    let value = result.0 as usize;
    if value > 32 { Ok(()) } else { Err(value) }
}
