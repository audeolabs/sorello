//! The apps a word can be limited to (DESIGN §3.6). On Windows an app is the executable the foreground window
//! belongs to, identified by its file name.

use crate::text::fold;

/// The most apps the dictionary knows.
pub const APP_CAPACITY: usize = 32;

/// The longest id, in UTF-8 bytes, which bounds the file's size as the Mac's bundle identifiers do.
const MAX_ID_BYTES: usize = 155;
/// The longest name, in scalars.
const MAX_NAME_SCALARS: usize = 100;
/// What a Windows file name cannot hold, besides control characters.
const RESERVED: [char; 9] = ['<', '>', ':', '"', '/', '\\', '|', '?', '*'];

/// An app's identity: its executable's file name, folded, so `WINWORD.EXE` and `winword.exe` are one app. It holds
/// 1 to 155 bytes of UTF-8, no control character and none of `< > : " / \ | ? *`.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct AppId(String);

impl AppId {
    /// The id of the executable named `executable_name` (a file name such as `Code.exe`, not a path), or `None` when
    /// it cannot be one.
    pub fn new(executable_name: &str) -> Option<AppId> {
        let folded = fold(executable_name);
        let valid = !folded.is_empty()
            && folded.len() <= MAX_ID_BYTES
            && !folded
                .chars()
                .any(|c| c.is_control() || RESERVED.contains(&c));
        valid.then_some(AppId(folded))
    }

    /// The id stored as `stored`, which must be exactly what [`AppId::new`] makes of it.
    pub(crate) fn from_stored(stored: &str) -> Option<AppId> {
        AppId::new(stored).filter(|id| id.0 == stored)
    }

    /// The folded file name.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// An app words can be limited to, with the last display name seen for it, so a word stays listed under its app's
/// name after the app is uninstalled.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct App {
    id: AppId,
    name: String,
}

impl App {
    /// The app `id` shown as `name`: control characters removed, whitespace trimmed, cut to 100 scalars and trimmed
    /// again; when nothing is left, the id. Making an app from its own id and name gives it back unchanged.
    pub fn new(id: AppId, name: &str) -> App {
        let visible: String = name.chars().filter(|c| !c.is_control()).collect();
        let cut: String = visible.trim().chars().take(MAX_NAME_SCALARS).collect();
        let name = match cut.trim_end() {
            "" => id.0.clone(),
            trimmed => trimmed.to_owned(),
        };
        App { id, name }
    }

    /// Its identity.
    pub fn id(&self) -> &AppId {
        &self.id
    }

    /// The name to show.
    pub fn name(&self) -> &str {
        &self.name
    }
}
