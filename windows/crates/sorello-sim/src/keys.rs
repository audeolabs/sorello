//! The simulator's keys: what a key pressed in the control window stands for on Windows. A Mac key is mapped to the
//! scan code the same physical key has on a Windows keyboard (ruling W14), so a recorded binding is what Windows
//! would record, and the simulated layout names those keys as a US layout does.

use rune::{Mods, PhysicalKeyCode};
use sorello_core::bindings::{KeyCode, Modifiers};

/// Every key the simulator can record, with its Windows scan code (set 1) and its name on a US layout.
const KEYS: &[(PhysicalKeyCode, u16, &str)] = &[
    (PhysicalKeyCode::KeyA, 0x1E, "A"),
    (PhysicalKeyCode::KeyB, 0x30, "B"),
    (PhysicalKeyCode::KeyC, 0x2E, "C"),
    (PhysicalKeyCode::KeyD, 0x20, "D"),
    (PhysicalKeyCode::KeyE, 0x12, "E"),
    (PhysicalKeyCode::KeyF, 0x21, "F"),
    (PhysicalKeyCode::KeyG, 0x22, "G"),
    (PhysicalKeyCode::KeyH, 0x23, "H"),
    (PhysicalKeyCode::KeyI, 0x17, "I"),
    (PhysicalKeyCode::KeyJ, 0x24, "J"),
    (PhysicalKeyCode::KeyK, 0x25, "K"),
    (PhysicalKeyCode::KeyL, 0x26, "L"),
    (PhysicalKeyCode::KeyM, 0x32, "M"),
    (PhysicalKeyCode::KeyN, 0x31, "N"),
    (PhysicalKeyCode::KeyO, 0x18, "O"),
    (PhysicalKeyCode::KeyP, 0x19, "P"),
    (PhysicalKeyCode::KeyQ, 0x10, "Q"),
    (PhysicalKeyCode::KeyR, 0x13, "R"),
    (PhysicalKeyCode::KeyS, 0x1F, "S"),
    (PhysicalKeyCode::KeyT, 0x14, "T"),
    (PhysicalKeyCode::KeyU, 0x16, "U"),
    (PhysicalKeyCode::KeyV, 0x2F, "V"),
    (PhysicalKeyCode::KeyW, 0x11, "W"),
    (PhysicalKeyCode::KeyX, 0x2D, "X"),
    (PhysicalKeyCode::KeyY, 0x15, "Y"),
    (PhysicalKeyCode::KeyZ, 0x2C, "Z"),
    (PhysicalKeyCode::Digit1, 0x02, "1"),
    (PhysicalKeyCode::Digit2, 0x03, "2"),
    (PhysicalKeyCode::Digit3, 0x04, "3"),
    (PhysicalKeyCode::Digit4, 0x05, "4"),
    (PhysicalKeyCode::Digit5, 0x06, "5"),
    (PhysicalKeyCode::Digit6, 0x07, "6"),
    (PhysicalKeyCode::Digit7, 0x08, "7"),
    (PhysicalKeyCode::Digit8, 0x09, "8"),
    (PhysicalKeyCode::Digit9, 0x0A, "9"),
    (PhysicalKeyCode::Digit0, 0x0B, "0"),
    (PhysicalKeyCode::F1, 0x3B, "F1"),
    (PhysicalKeyCode::F2, 0x3C, "F2"),
    (PhysicalKeyCode::F3, 0x3D, "F3"),
    (PhysicalKeyCode::F4, 0x3E, "F4"),
    (PhysicalKeyCode::F5, 0x3F, "F5"),
    (PhysicalKeyCode::F6, 0x40, "F6"),
    (PhysicalKeyCode::F7, 0x41, "F7"),
    (PhysicalKeyCode::F8, 0x42, "F8"),
    (PhysicalKeyCode::F9, 0x43, "F9"),
    (PhysicalKeyCode::F10, 0x44, "F10"),
    (PhysicalKeyCode::F11, 0x57, "F11"),
    (PhysicalKeyCode::F12, 0x58, "F12"),
    (PhysicalKeyCode::Space, 0x39, "Space"),
];

/// What a key pressed in the control window does.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Role {
    /// Control, either side: Hold to Talk, down while it is held.
    Hold,
    /// Option (Alt), either side: Tap to Toggle.
    Toggle,
    /// Escape.
    Escape,
    /// A key a recording can take: its Windows scan code.
    Key(KeyCode),
    /// Anything else.
    Other,
}

/// What `key` does in the control window.
pub fn role(key: PhysicalKeyCode) -> Role {
    match key {
        PhysicalKeyCode::ControlLeft | PhysicalKeyCode::ControlRight => Role::Hold,
        PhysicalKeyCode::AltLeft | PhysicalKeyCode::AltRight => Role::Toggle,
        PhysicalKeyCode::Escape => Role::Escape,
        _ => KEYS
            .iter()
            .find(|(physical, _, _)| *physical == key)
            .map_or(Role::Other, |(_, code, _)| Role::Key(KeyCode::new(*code))),
    }
}

/// Every key the simulator can record, by scan code, with its name on a US layout: what the simulated layout is
/// told to call them (`Simulation::name_key`).
pub fn names() -> impl Iterator<Item = (KeyCode, &'static str)> {
    KEYS.iter()
        .map(|(_, code, name)| (KeyCode::new(*code), *name))
}

/// The Windows modifiers held, as Rune reports them on a Mac: Command stands for the Windows key.
pub fn modifiers(mods: Mods) -> Modifiers {
    let mut held = Modifiers::NONE;
    for (on, modifier) in [
        (mods.ctrl, Modifiers::CTRL),
        (mods.alt, Modifiers::ALT),
        (mods.shift, Modifiers::SHIFT),
        (
            mods.logo || (cfg!(target_os = "macos") && mods.cmd),
            Modifiers::WINDOWS,
        ),
    ] {
        if on {
            held = held.union(modifier);
        }
    }
    held
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_have_windows_scan_codes_and_names() {
        assert_eq!(role(PhysicalKeyCode::KeyL), Role::Key(KeyCode::new(0x26)));
        assert_eq!(role(PhysicalKeyCode::F12), Role::Key(KeyCode::new(0x58)));
        assert_eq!(role(PhysicalKeyCode::ControlRight), Role::Hold);
        assert_eq!(role(PhysicalKeyCode::AltLeft), Role::Toggle);
        assert_eq!(role(PhysicalKeyCode::Escape), Role::Escape);
        assert_eq!(role(PhysicalKeyCode::ArrowUp), Role::Other);
        let names: Vec<_> = names().collect();
        assert_eq!(names.len(), KEYS.len());
        assert!(names.contains(&(KeyCode::new(0x1E), "A")));
        // No scan code twice.
        let mut codes: Vec<u16> = names.iter().map(|(code, _)| code.get()).collect();
        codes.sort_unstable();
        codes.dedup();
        assert_eq!(codes.len(), KEYS.len());
    }

    #[test]
    fn command_is_the_windows_key() {
        let mods = Mods {
            ctrl: true,
            shift: true,
            ..Mods::default()
        };
        let held = modifiers(mods);
        assert!(held.contains(Modifiers::CTRL) && held.contains(Modifiers::SHIFT));
        assert!(!held.contains(Modifiers::WINDOWS) && !held.contains(Modifiers::ALT));
        let logo = Mods {
            logo: true,
            ..Mods::default()
        };
        assert_eq!(modifiers(logo), Modifiers::WINDOWS);
    }
}
