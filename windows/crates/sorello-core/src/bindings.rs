//! What the user presses for each action, as plain values. Settings store them and the shortcut adapter matches
//! them; the session never reads them.
//!
//! These values are unvalidated (ruling S6): any of them can be built, including bindings no one may use (Escape,
//! a bare typing key, a modifier as a key, the same binding for two actions) and key codes no keyboard sends.
//! Whether a binding is allowed, and matching key events against it, belong to the shortcut adapter's pure half,
//! which refuses a set of bindings that fails its validation; the composition validates bindings loaded from
//! settings before handing them over. [`KeyCode::is_valid`] is the one rule here, for whoever checks a key code.

/// A physical key: its Set 1 make code, plus `0xE000` for a key sent with the `0xE0` prefix (the extended bit), so
/// `0xE01D` is Right Ctrl. It names the same key whatever the keyboard layout; the layout only decides what the key
/// is called. [`KeyCode::new`] takes any number; [`KeyCode::is_valid`] says whether it names a key.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub struct KeyCode(u16);

impl KeyCode {
    /// Escape.
    pub const ESCAPE: Self = Self(0x0001);

    /// The key with this code (the make code, plus `0xE000` when extended). Not checked: see
    /// [`is_valid`](Self::is_valid).
    pub const fn new(code: u16) -> Self {
        Self(code)
    }

    /// Whether a keyboard can send this code: a make code that is not zero, with no prefix or the `0xE0` prefix.
    /// Any non-zero make byte is allowed, since some keys (Korean keyboards' Hangul and Hanja, `0xF2` and `0xF1`)
    /// send codes above `0x7F`.
    pub const fn is_valid(self) -> bool {
        let prefix = self.0 >> 8;
        (prefix == 0 || prefix == 0xE0) && self.0 & 0xFF != 0
    }

    /// Its code.
    pub const fn get(self) -> u16 {
        self.0
    }

    /// Whether the key is sent with the `0xE0` prefix: the high byte is exactly `0xE0`.
    pub const fn is_extended(self) -> bool {
        self.0 >> 8 == 0xE0
    }
}

/// One physical modifier key, left and right told apart.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub enum ModifierKey {
    /// Left Ctrl.
    LeftCtrl,
    /// Right Ctrl.
    RightCtrl,
    /// Left Shift.
    LeftShift,
    /// Right Shift.
    RightShift,
    /// Left Alt.
    LeftAlt,
    /// Right Alt (AltGr on some layouts).
    RightAlt,
    /// Left Windows.
    LeftWindows,
    /// Right Windows.
    RightWindows,
}

impl ModifierKey {
    /// Every modifier key, in a fixed order.
    pub const ALL: [Self; 8] = [
        Self::LeftCtrl,
        Self::RightCtrl,
        Self::LeftShift,
        Self::RightShift,
        Self::LeftAlt,
        Self::RightAlt,
        Self::LeftWindows,
        Self::RightWindows,
    ];

    const fn bit(self) -> u8 {
        1 << self as u8
    }

    /// The same modifier with its side forgotten.
    pub const fn sideless(self) -> Modifiers {
        match self {
            Self::LeftCtrl | Self::RightCtrl => Modifiers::CTRL,
            Self::LeftShift | Self::RightShift => Modifiers::SHIFT,
            Self::LeftAlt | Self::RightAlt => Modifiers::ALT,
            Self::LeftWindows | Self::RightWindows => Modifiers::WINDOWS,
        }
    }
}

/// A set of physical modifier keys, possibly empty.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub struct ModifierKeys(u8);

impl ModifierKeys {
    /// No modifier key.
    pub const EMPTY: Self = Self(0);

    /// This set with `key` in it.
    pub const fn with(self, key: ModifierKey) -> Self {
        Self(self.0 | key.bit())
    }

    /// This set without `key`.
    pub const fn without(self, key: ModifierKey) -> Self {
        Self(self.0 & !key.bit())
    }

    /// Whether `key` is in the set.
    pub const fn contains(self, key: ModifierKey) -> bool {
        self.0 & key.bit() != 0
    }

    /// Whether the set is empty.
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// The keys in the set, in [`ModifierKey::ALL`]'s order.
    pub fn iter(self) -> impl Iterator<Item = ModifierKey> {
        ModifierKey::ALL
            .into_iter()
            .filter(move |key| self.contains(*key))
    }

    /// The sides forgotten: which of Ctrl, Alt, Shift and Windows are in the set.
    pub fn sideless(self) -> Modifiers {
        self.iter()
            .fold(Modifiers::NONE, |all, key| all.union(key.sideless()))
    }
}

impl FromIterator<ModifierKey> for ModifierKeys {
    fn from_iter<I: IntoIterator<Item = ModifierKey>>(keys: I) -> Self {
        keys.into_iter().fold(Self::EMPTY, Self::with)
    }
}

/// Ctrl, Alt, Shift and Windows without sides, for a binding that is a key with modifiers ("Ctrl+Shift+Space").
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub struct Modifiers(u8);

impl Modifiers {
    /// No modifier.
    pub const NONE: Self = Self(0);
    /// Either Ctrl.
    pub const CTRL: Self = Self(1);
    /// Either Alt.
    pub const ALT: Self = Self(1 << 1);
    /// Either Shift.
    pub const SHIFT: Self = Self(1 << 2);
    /// Either Windows key.
    pub const WINDOWS: Self = Self(1 << 3);
    /// The four, in a fixed order.
    pub const ALL: [Self; 4] = [Self::CTRL, Self::ALT, Self::SHIFT, Self::WINDOWS];

    /// Both sets together.
    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    /// Whether every modifier in `other` is in this set.
    pub const fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }

    /// Whether the set is empty.
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }
}

/// A non-empty set of modifier keys: all a binding of modifiers alone can hold.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct ModifierChord(ModifierKeys);

impl ModifierChord {
    /// The chord of these keys, or `None` for the empty set.
    pub const fn new(keys: ModifierKeys) -> Option<Self> {
        if keys.is_empty() {
            None
        } else {
            Some(Self(keys))
        }
    }

    /// Its keys. Never empty.
    pub const fn keys(self) -> ModifierKeys {
        self.0
    }
}

/// What the user presses for one action. Unvalidated: the shortcut adapter's `binding_problem` says whether one may
/// be used.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum ShortcutBinding {
    /// A key with exactly these modifiers, on either side.
    Key {
        /// The key.
        key: KeyCode,
        /// The modifiers held with it.
        modifiers: Modifiers,
    },
    /// Exactly these modifier keys and no other key.
    Modifiers(ModifierChord),
}

impl ShortcutBinding {
    /// Left Ctrl and Left Windows held together: Hold to Talk's default.
    pub const HOLD_TO_TALK_DEFAULT: Self = Self::Modifiers(ModifierChord(
        ModifierKeys::EMPTY
            .with(ModifierKey::LeftCtrl)
            .with(ModifierKey::LeftWindows),
    ));
}

/// An action a shortcut can be bound to.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum ShortcutAction {
    /// Hold to Talk, and its double tap.
    HoldToTalk,
    /// Tap to Toggle.
    TapToToggle,
    /// Paste Again.
    PasteAgain,
}

impl ShortcutAction {
    /// Every action, in a fixed order.
    pub const ALL: [Self; 3] = [Self::HoldToTalk, Self::TapToToggle, Self::PasteAgain];
}

/// Every action's binding, if it has one. Unvalidated: the shortcut adapter refuses a set that fails its validation,
/// and the composition validates a set loaded from settings before handing it over.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Bindings {
    /// Hold to Talk.
    pub hold_to_talk: Option<ShortcutBinding>,
    /// Tap to Toggle.
    pub tap_to_toggle: Option<ShortcutBinding>,
    /// Paste Again.
    pub paste_again: Option<ShortcutBinding>,
}

impl Bindings {
    /// A new installation's bindings: Hold to Talk on its default, the others unset.
    pub const fn new() -> Self {
        Self {
            hold_to_talk: Some(ShortcutBinding::HOLD_TO_TALK_DEFAULT),
            tap_to_toggle: None,
            paste_again: None,
        }
    }

    /// The binding for `action`, if it has one.
    pub const fn binding(&self, action: ShortcutAction) -> Option<ShortcutBinding> {
        match action {
            ShortcutAction::HoldToTalk => self.hold_to_talk,
            ShortcutAction::TapToToggle => self.tap_to_toggle,
            ShortcutAction::PasteAgain => self.paste_again,
        }
    }
}

impl Default for Bindings {
    /// The same as [`Bindings::new`].
    fn default() -> Self {
        Self::new()
    }
}
