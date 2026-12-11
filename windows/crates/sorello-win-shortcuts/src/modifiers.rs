//! Which key codes are modifier keys. Windows reports a modifier as an ordinary key, so its side comes from its
//! key code (Keyboard Input Overview, the scan code table), never from the virtual key.

use sorello_core::bindings::{KeyCode, ModifierKey, ModifierKeys};

/// The modifier key this key code names, or `None` for any other key: `0x001D` and `0xE01D` Ctrl, `0x002A` and
/// `0x0036` Shift, `0x0038` and `0xE038` Alt, `0xE05B` and `0xE05C` Windows.
pub const fn modifier_key(key: KeyCode) -> Option<ModifierKey> {
    match key.get() {
        0x001D => Some(ModifierKey::LeftCtrl),
        0xE01D => Some(ModifierKey::RightCtrl),
        0x002A => Some(ModifierKey::LeftShift),
        0x0036 => Some(ModifierKey::RightShift),
        0x0038 => Some(ModifierKey::LeftAlt),
        0xE038 => Some(ModifierKey::RightAlt),
        0xE05B => Some(ModifierKey::LeftWindows),
        0xE05C => Some(ModifierKey::RightWindows),
        _ => None,
    }
}

/// The key code of a modifier key; [`modifier_key`] maps it back.
pub const fn modifier_key_code(key: ModifierKey) -> KeyCode {
    KeyCode::new(match key {
        ModifierKey::LeftCtrl => 0x001D,
        ModifierKey::RightCtrl => 0xE01D,
        ModifierKey::LeftShift => 0x002A,
        ModifierKey::RightShift => 0x0036,
        ModifierKey::LeftAlt => 0x0038,
        ModifierKey::RightAlt => 0xE038,
        ModifierKey::LeftWindows => 0xE05B,
        ModifierKey::RightWindows => 0xE05C,
    })
}

/// The keys in both sets.
pub(crate) fn intersection(a: ModifierKeys, b: ModifierKeys) -> ModifierKeys {
    a.iter().filter(|key| b.contains(*key)).collect()
}

/// How many keys a set has.
pub(crate) fn count(keys: ModifierKeys) -> usize {
    keys.iter().count()
}
