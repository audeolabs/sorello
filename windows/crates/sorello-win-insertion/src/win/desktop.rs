//! The keyboard and the window in front: `GetAsyncKeyState`, `GetForegroundWindow`, the layout's scan codes and
//! `SendInput`. None of these needs a particular thread.

use std::mem::size_of;

use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, GetKeyboardLayout, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBD_EVENT_FLAGS,
    KEYBDINPUT, KEYEVENTF_KEYUP, MAPVK_VK_TO_VSC, MapVirtualKeyExW, SendInput, VIRTUAL_KEY,
    VK_CONTROL, VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT,
};
use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};

use super::process::{hosted_content, hwnd, window_pid};
use crate::gate::{Foreground, HeldModifiers, WindowId};
use crate::keys::Stroke;
use crate::transaction::Desktop;

/// The real keyboard, stamping every event it posts with the injected-event tag.
pub(crate) struct Win32Desktop {
    tag: usize,
}

impl Win32Desktop {
    pub(crate) fn new(tag: usize) -> Self {
        Win32Desktop { tag }
    }
}

/// Whether `key` is down now: the most significant bit of `GetAsyncKeyState`'s answer.
fn down(key: VIRTUAL_KEY) -> bool {
    // SAFETY: plain call with a virtual-key code. It reads 0 (up) on another desktop or across UIPI; both are
    // refused before the modifiers matter (`blocking_reason`'s order).
    let state = unsafe { GetAsyncKeyState(i32::from(key.0)) };
    state < 0
}

impl Desktop for Win32Desktop {
    fn held_modifiers(&self) -> HeldModifiers {
        HeldModifiers {
            ctrl: down(VK_CONTROL),
            alt: down(VK_MENU),
            shift: down(VK_SHIFT),
            win: down(VK_LWIN) || down(VK_RWIN),
        }
    }

    fn foreground(&self) -> Option<Foreground> {
        // SAFETY: plain call; it may return null while activation changes, handled below.
        let window = unsafe { GetForegroundWindow() };
        if window.is_invalid() {
            return None;
        }
        let pid = window_pid(window)?;
        Some(Foreground {
            window: WindowId(window.0 as usize),
            pid,
        })
    }

    fn content_process(&self, foreground: Foreground) -> Option<u32> {
        hosted_content(foreground)
    }

    fn scan_code(&self, foreground: Foreground, vk: u16) -> u32 {
        // SAFETY: plain call; a window that is gone gives thread 0, handled below.
        let thread = unsafe { GetWindowThreadProcessId(hwnd(foreground.window), None) };
        if thread == 0 {
            return 0;
        }
        // SAFETY: plain calls; `GetKeyboardLayout` takes any thread ID and `MapVirtualKeyExW` answers 0 when there
        // is no translation.
        unsafe {
            MapVirtualKeyExW(
                u32::from(vk),
                MAPVK_VK_TO_VSC,
                Some(GetKeyboardLayout(thread)),
            )
        }
    }

    fn post(&self, strokes: &[Stroke]) -> usize {
        let inputs: Vec<INPUT> = strokes
            .iter()
            .map(|stroke| INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT {
                        wVk: VIRTUAL_KEY(stroke.vk),
                        wScan: stroke.scan,
                        dwFlags: if stroke.up {
                            KEYEVENTF_KEYUP
                        } else {
                            KEYBD_EVENT_FLAGS(0)
                        },
                        time: 0,
                        dwExtraInfo: self.tag,
                    },
                },
            })
            .collect();
        let Ok(size) = i32::try_from(size_of::<INPUT>()) else {
            return 0;
        };
        // SAFETY: `inputs` is a valid slice of fully initialised `INPUT` records for the call's duration, and
        // `size` is the size of one record, as the function requires.
        let inserted = unsafe { SendInput(&inputs, size) };
        usize::try_from(inserted).unwrap_or(0)
    }
}
