//! Which bindings may be saved and matched. Settings asks before it saves one, the recorder itself never refuses a
//! key, and the shortcut thread is given only a set that passed: [`ValidBindings`].

use sorello_core::bindings::{Bindings, KeyCode, Modifiers, ShortcutAction, ShortcutBinding};

use crate::modifiers::modifier_key;

/// Why a binding cannot be saved.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum BindingProblem {
    /// A key binding names a key code the hook never reports: its make code is zero, or its high byte is neither
    /// `0x00` nor `0xE0` (a hand-edited settings file, say).
    UnknownKey,
    /// Escape is always Cancel.
    Escape,
    /// A key binding names a modifier key; a modifier is bound as a modifier-only binding instead.
    ModifierAsKey,
    /// The key types or edits text and has no modifier, or Shift alone.
    TypingKey,
    /// Windows acts on it whatever a hook does.
    Reserved(SystemShortcut),
    /// Another action has exactly this binding.
    UsedBy(ShortcutAction),
}

/// A combination Windows handles before any hook can stop it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SystemShortcut {
    /// Windows + L locks the session.
    LockWorkstation,
    /// Ctrl + Alt + Delete switches to the secure desktop.
    SecureAttention,
}

/// The problem with giving `binding` to `action`, or `None` when it may be saved. `action`'s own entry in
/// `bindings` is ignored, so re-saving a binding is allowed. `lock_key` is the key that types L in the current
/// layout (`Shortcuts::lock_key` asks Windows); `None` skips the Windows + L check.
pub fn binding_problem(
    binding: ShortcutBinding,
    action: ShortcutAction,
    bindings: &Bindings,
    lock_key: Option<KeyCode>,
) -> Option<BindingProblem> {
    if let ShortcutBinding::Key { key, modifiers } = binding {
        if !reportable(key) {
            return Some(BindingProblem::UnknownKey);
        }
        if key == KeyCode::ESCAPE {
            return Some(BindingProblem::Escape);
        }
        if modifier_key(key).is_some() {
            return Some(BindingProblem::ModifierAsKey);
        }
        if types_or_edits(key) && (modifiers.is_empty() || modifiers == Modifiers::SHIFT) {
            return Some(BindingProblem::TypingKey);
        }
        if Some(key) == lock_key && modifiers.contains(Modifiers::WINDOWS) {
            return Some(BindingProblem::Reserved(SystemShortcut::LockWorkstation));
        }
        let delete = matches!(key.get(), DELETE | KEYPAD_DELETE);
        if delete && modifiers.contains(Modifiers::CTRL.union(Modifiers::ALT)) {
            return Some(BindingProblem::Reserved(SystemShortcut::SecureAttention));
        }
    }
    ShortcutAction::ALL
        .into_iter()
        .filter(|other| *other != action)
        .find(|other| bindings.binding(*other) == Some(binding))
        .map(BindingProblem::UsedBy)
}

/// Whether the hook can report this key code: a non-zero make code, plain or with the `0xE0` prefix. The same
/// forms the normalizer makes from a hook call.
const fn reportable(key: KeyCode) -> bool {
    let code = key.get();
    code & 0xFF != 0 && matches!(code >> 8, 0x00 | 0xE0)
}

/// A set of bindings that passed [`binding_problem`] for every action, with this layout's lock key: the only form
/// in which the shortcut thread takes bindings, so it can never match a set Settings would refuse.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct ValidBindings(Bindings);

impl ValidBindings {
    /// `bindings` if every action's binding is allowed (`lock_key` as for [`binding_problem`]), or, per action, why
    /// not. Two actions sharing a binding are each refused as used by the other.
    pub fn new(
        bindings: Bindings,
        lock_key: Option<KeyCode>,
    ) -> Result<ValidBindings, InvalidBindings> {
        let problems = problems(&bindings, lock_key);
        if problems.iter().all(Option::is_none) {
            return Ok(ValidBindings(bindings));
        }
        Err(InvalidBindings {
            problems,
            fallback: fall_back(bindings, &problems, lock_key),
        })
    }

    /// The bindings.
    pub const fn get(self) -> Bindings {
        self.0
    }
}

impl Default for ValidBindings {
    /// A new installation's bindings ([`Bindings::new`]), which are valid under any layout.
    fn default() -> ValidBindings {
        ValidBindings(Bindings::new())
    }
}

/// Why a set of bindings was refused, per action, and the valid set to use instead.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct InvalidBindings {
    problems: [Option<BindingProblem>; 3],
    fallback: ValidBindings,
}

impl InvalidBindings {
    /// Why `action`'s binding was refused, or `None` if it was not.
    pub fn problem(&self, action: ShortcutAction) -> Option<BindingProblem> {
        self.problems[index(action)]
    }

    /// The set with every refused action on its default binding (Hold to Talk's, or none), except that an action
    /// whose default another action kept is left unset.
    pub const fn fallback(&self) -> ValidBindings {
        self.fallback
    }
}

fn problems(bindings: &Bindings, lock_key: Option<KeyCode>) -> [Option<BindingProblem>; 3] {
    ShortcutAction::ALL.map(|action| {
        bindings
            .binding(action)
            .and_then(|binding| binding_problem(binding, action, bindings, lock_key))
    })
}

fn fall_back(
    bindings: Bindings,
    problems: &[Option<BindingProblem>; 3],
    lock_key: Option<KeyCode>,
) -> ValidBindings {
    let defaults = Bindings::new();
    let mut fallback = bindings;
    for action in ShortcutAction::ALL {
        if problems[index(action)].is_some() {
            set(&mut fallback, action, defaults.binding(action));
        }
    }
    // A default can only clash with a binding that was kept; the kept one stays, the default goes. Removing a
    // binding cannot make another invalid, so one pass suffices.
    let clashes = self::problems(&fallback, lock_key);
    for action in ShortcutAction::ALL {
        if clashes[index(action)].is_some() && problems[index(action)].is_some() {
            set(&mut fallback, action, None);
        }
    }
    ValidBindings(fallback)
}

const fn index(action: ShortcutAction) -> usize {
    match action {
        ShortcutAction::HoldToTalk => 0,
        ShortcutAction::TapToToggle => 1,
        ShortcutAction::PasteAgain => 2,
    }
}

fn set(bindings: &mut Bindings, action: ShortcutAction, binding: Option<ShortcutBinding>) {
    match action {
        ShortcutAction::HoldToTalk => bindings.hold_to_talk = binding,
        ShortcutAction::TapToToggle => bindings.tap_to_toggle = binding,
        ShortcutAction::PasteAgain => bindings.paste_again = binding,
    }
}

/// The Delete key in the navigation cluster.
const DELETE: u16 = 0xE053;
/// The keypad's Del (`.`), which also sends Ctrl + Alt + Delete.
const KEYPAD_DELETE: u16 = 0x0053;

/// Whether a key types or edits text: letters, digits, punctuation, Space, Enter, Tab, Backspace, Insert, Delete,
/// the arrows, Home, End, Page Up and Page Down, and the numeric keypad. Judged by position, from the Set 1 scan
/// code table in Microsoft's Keyboard Input Overview; function, lock, media and IME keys do not type.
pub fn types_or_edits(key: KeyCode) -> bool {
    match key.get() {
        // Digits, - and =, Backspace, Tab, the Q row, Enter.
        0x02..=0x1C => true,
        // The A row, ' and `.
        0x1E..=0x29 => true,
        // \, the Z row and /.
        0x2B..=0x35 => true,
        // Keypad *, Space.
        0x37 | 0x39 => true,
        // The keypad: 7 8 9 - 4 5 6 + 1 2 3 0 and its decimal key.
        0x47..=0x53 => true,
        // The ISO key beside Left Shift, keypad = on some keyboards, the JIS and ABNT extra keys.
        0x56 | 0x59 | 0x73 | 0x7D | 0x7E => true,
        // Keypad Enter and keypad /.
        0xE01C | 0xE035 => true,
        // Home, Up, Page Up, Left, Right, End, Down, Page Down, Insert, Delete.
        0xE047..=0xE049 | 0xE04B | 0xE04D | 0xE04F..=0xE053 => true,
        _ => false,
    }
}
