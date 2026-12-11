//! A binding as the UI writes it, `sorello-core`'s physical keys to `sorello-ui`'s caps, named by the keyboard
//! layout as the UI thread last read it (ruling A12).

use std::collections::BTreeMap;

use sorello_core::bindings::{KeyCode, ModifierKey, Modifiers, ShortcutBinding};
use sorello_ui::keys::{KeyCombo, KeyName, Modifier, ModifierName, Side};

use crate::platform::Keyboard;

/// What the user's keyboard layout says, read whole on the UI thread and replaced whole (ruling A12): the key that
/// types L, for the Windows + L check, and the name of every key the layout names.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub(crate) struct KeyboardLayout {
    /// The key that types L; `None` when the layout has none (the check is then skipped).
    pub lock_key: Option<KeyCode>,
    /// Each key the layout names, by its code. A key not here is shown by its code.
    pub names: BTreeMap<KeyCode, String>,
}

/// A layout that names no key and has no lock key, for tests that build `Facts` by hand.
#[cfg(test)]
pub(crate) static UNNAMED: KeyboardLayout = KeyboardLayout {
    lock_key: None,
    names: BTreeMap::new(),
};

impl KeyboardLayout {
    /// Reads the layout through `keyboard`: the lock key and the name of every valid key code (no prefix or the
    /// `0xE0` prefix, make bytes 1 to `0xFF`). An empty name counts as none. Call on the UI thread: the keyboard
    /// answers for the calling thread's layout (the shortcuts contract, item 6).
    pub(crate) fn read(keyboard: &dyn Keyboard) -> KeyboardLayout {
        let names = [0x0000_u16, 0xE000]
            .into_iter()
            .flat_map(|prefix| (0x01..=0xFF_u16).map(move |make| KeyCode::new(prefix | make)))
            .filter_map(|key| {
                keyboard
                    .key_name(key)
                    .filter(|name| !name.is_empty())
                    .map(|name| (key, name))
            })
            .collect();
        KeyboardLayout {
            lock_key: keyboard.lock_key(),
            names,
        }
    }
}

/// The caps of `binding`, its key named by `layout`: modifiers alone keep their sides; a key's modifiers are either
/// side.
pub(crate) fn combo(binding: ShortcutBinding, layout: &KeyboardLayout) -> KeyCombo {
    let (modifiers, key) = match binding {
        ShortcutBinding::Modifiers(chord) => (chord.keys().iter().map(sided).collect(), None),
        ShortcutBinding::Key { key, modifiers } => (sideless(modifiers), Some(name(key, layout))),
    };
    // A binding is never empty: a chord has a key in it, and a key binding has its key.
    KeyCombo::new(modifiers, key).expect("a binding always has a key or a modifier")
}

/// A key's name in `layout`, or, when the layout names none, its code ("Key 0x003F"). A screen reader says the
/// same words: the layout gives one name.
fn name(key: KeyCode, layout: &KeyboardLayout) -> KeyName {
    let label = layout
        .names
        .get(&key)
        .cloned()
        .unwrap_or_else(|| format!("Key {:#06X}", key.get()));
    KeyName {
        spoken: label.clone(),
        label,
    }
}

fn sided(key: ModifierKey) -> Modifier {
    let (name, side) = match key {
        ModifierKey::LeftCtrl => (ModifierName::Ctrl, Side::Left),
        ModifierKey::RightCtrl => (ModifierName::Ctrl, Side::Right),
        ModifierKey::LeftShift => (ModifierName::Shift, Side::Left),
        ModifierKey::RightShift => (ModifierName::Shift, Side::Right),
        ModifierKey::LeftAlt => (ModifierName::Alt, Side::Left),
        ModifierKey::RightAlt => (ModifierName::Alt, Side::Right),
        ModifierKey::LeftWindows => (ModifierName::Win, Side::Left),
        ModifierKey::RightWindows => (ModifierName::Win, Side::Right),
    };
    Modifier {
        name,
        side: Some(side),
    }
}

fn sideless(modifiers: Modifiers) -> Vec<Modifier> {
    [
        (Modifiers::WINDOWS, ModifierName::Win),
        (Modifiers::CTRL, ModifierName::Ctrl),
        (Modifiers::ALT, ModifierName::Alt),
        (Modifiers::SHIFT, ModifierName::Shift),
    ]
    .into_iter()
    .filter(|(modifier, _)| modifiers.contains(*modifier))
    .map(|(_, name)| Modifier { name, side: None })
    .collect()
}
