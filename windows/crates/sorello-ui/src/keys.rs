//! Shortcuts as Windows writes them (ui.md, 4.3): Win, Ctrl, Alt, Shift, then the key, as caps, inline
//! ("Ctrl+Alt+Space", "Right Ctrl") and spoken ("Control Alt Space", "Right Control"). Shared by Shortcuts, setup
//! and the tray menu.

use crate::strings::keys as words;

/// A modifier key.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, PartialOrd, Ord)]
pub enum ModifierName {
    /// The Windows key.
    Win,
    /// Control.
    Ctrl,
    /// Alt.
    Alt,
    /// Shift.
    Shift,
}

/// Which of a pair of modifier keys.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, PartialOrd, Ord)]
pub enum Side {
    /// The left one.
    Left,
    /// The right one.
    Right,
}

/// A modifier in a shortcut: sided in a shortcut of modifiers alone, either side with a key.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, PartialOrd, Ord)]
pub struct Modifier {
    /// Which modifier.
    pub name: ModifierName,
    /// Which side, if it matters.
    pub side: Option<Side>,
}

/// A key as the keyboard layout names it, given by `sorello-app` from the shortcuts adapter.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub struct KeyName {
    /// What its cap reads: "Space", "F5", "D", "Right".
    pub label: String,
    /// What a screen reader says: "Space", "F5", "D", "Right Arrow".
    pub spoken: String,
}

/// A shortcut: modifiers in Windows' order, then at most one key. Never empty.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub struct KeyCombo {
    modifiers: Vec<Modifier>,
    key: Option<KeyName>,
}

/// One cap of a shortcut.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Cap {
    /// "left" or "right" before a sided modifier's name, drawn small.
    pub side: Option<&'static str>,
    /// The name on the cap.
    pub label: String,
}

impl KeyCombo {
    /// The shortcut of `modifiers` (put in Windows' order, duplicates dropped) and `key`; `None` when both are
    /// empty.
    pub fn new(mut modifiers: Vec<Modifier>, key: Option<KeyName>) -> Option<Self> {
        modifiers.sort();
        modifiers.dedup();
        (!modifiers.is_empty() || key.is_some()).then_some(KeyCombo { modifiers, key })
    }

    /// Its caps, modifiers first.
    pub fn caps(&self) -> Vec<Cap> {
        let mut caps: Vec<Cap> = self
            .modifiers
            .iter()
            .map(|m| Cap {
                side: m.side.map(side_word),
                label: short(m.name).to_string(),
            })
            .collect();
        if let Some(key) = &self.key {
            caps.push(Cap {
                side: None,
                label: key.label.clone(),
            });
        }
        caps
    }

    /// As a sentence or the tray writes it: "Ctrl+Alt+Space", "Right Ctrl", "Left Win+Left Ctrl".
    pub fn inline_label(&self) -> String {
        self.parts(|m| sided(m.side, short(m.name)), |k| k.label.clone())
            .join("+")
    }

    /// As a screen reader says it: "Control Alt Space", "Right Control".
    pub fn spoken_label(&self) -> String {
        self.parts(|m| sided(m.side, long(m.name)), |k| k.spoken.clone())
            .join(" ")
    }

    fn parts(
        &self,
        modifier: impl Fn(&Modifier) -> String,
        key: impl Fn(&KeyName) -> String,
    ) -> Vec<String> {
        self.modifiers
            .iter()
            .map(modifier)
            .chain(self.key.iter().map(key))
            .collect()
    }
}

fn side_word(side: Side) -> &'static str {
    match side {
        Side::Left => words::LEFT_CAP,
        Side::Right => words::RIGHT_CAP,
    }
}

fn sided(side: Option<Side>, name: &str) -> String {
    match side {
        Some(Side::Left) => words::left(name),
        Some(Side::Right) => words::right(name),
        None => name.to_string(),
    }
}

fn index(name: ModifierName) -> usize {
    match name {
        ModifierName::Win => 0,
        ModifierName::Ctrl => 1,
        ModifierName::Alt => 2,
        ModifierName::Shift => 3,
    }
}

fn short(name: ModifierName) -> &'static str {
    words::SHORT[index(name)]
}

fn long(name: ModifierName) -> &'static str {
    words::LONG[index(name)]
}
