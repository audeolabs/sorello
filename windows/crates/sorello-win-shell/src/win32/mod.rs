//! The Win32 half: it gathers facts, hands them to the pure modules, and does what they decide. Every `unsafe` block
//! wraps one call or one pointer read and says why it is sound.

mod environment;
mod identity;
mod integrity;
mod login;
mod look;
mod system;
mod volume;
mod wave_out;
mod winhttp;
mod zone;

pub use environment::{remove_process_variable, set_process_variable};
pub use identity::{data_folder, set_app_user_model_id};
pub use integrity::IntegrityReader;
pub use login::LaunchAtLogin;
pub use look::{appearance, foreground_display, light_taskbar};
pub use system::{SystemWatch, SystemWatchError, current_input_desktop};
pub use volume::free_space;
pub use wave_out::WaveOut;
pub use winhttp::WinHttpTransport;
pub use zone::local_utc_offset;

/// `text` as a NUL-terminated UTF-16 string, for a `PCWSTR`.
fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

/// The Win32 error number in a `windows` error: the low 16 bits of an `HRESULT_FROM_WIN32`, or the whole `HRESULT`
/// when it is not one.
fn win32_code(error: &windows::core::Error) -> u32 {
    let hresult = error.code().0 as u32;
    if hresult & 0xFFFF_0000 == 0x8007_0000 {
        hresult & 0xFFFF
    } else {
        hresult
    }
}
