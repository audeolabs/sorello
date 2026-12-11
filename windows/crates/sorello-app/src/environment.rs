//! What of the user's environment the app removes from its own before the UI framework starts (ruling A29). Rune
//! reads about 130 variables named `RUNE_...` in any build, and its debug builds read a collector's address: none of
//! them may decide what the app does. This module names them and clears them through two functions it is given, so
//! the rule and the clearing are tested on any system; `windows::run` gives it the process's real environment.

use std::ffi::{OsStr, OsString};

/// Every name that begins with this, compared without regard to ASCII case as Windows compares names, is removed.
pub const FRAMEWORK_PREFIX: &str = "RUNE_";

/// A name outside the prefix that is removed as well: the collector address Rune's debug builds send timings to.
pub const COLLECTOR_ADDRESS: &str = "OTEL_EXPORTER_OTLP_ENDPOINT";

/// The one framework variable kept: Rune sets it, to the quitting copy's process id, on the copy it starts for a
/// launch that came while the app quit, and that copy's single-instance claim reads it to wait for the quitting one
/// to let go (ruling W4). It is kept only while its value is a process id as Rune writes one, so its whole effect is
/// a bounded wait for a process.
pub const HAND_OVER: &str = "RUNE_INSTANCE_HANDED";

/// How many times the environment is read and cleared before clearing gives up.
pub const CLEARING_PASSES: usize = 4;

/// The names among `vars` (name and value, as `std::env::vars_os` gives them) that the app removes, in their order:
/// every name that begins [`FRAMEWORK_PREFIX`] and [`COLLECTOR_ADDRESS`], each compared without regard to ASCII case,
/// except [`HAND_OVER`] while its value is a process id (decimal digits only, at most `u32::MAX`).
///
/// A name that is not Unicode stays: every name the framework reads is ASCII and Windows looks up whole names, so it
/// can never be one of them (and could not be passed to the shell's remover). Case is folded for ASCII letters only:
/// every letter of the prefix and of the collector's name is ASCII.
pub fn framework_variables<N, V>(vars: impl IntoIterator<Item = (N, V)>) -> Vec<String>
where
    N: AsRef<OsStr>,
    V: AsRef<OsStr>,
{
    vars.into_iter()
        .filter_map(|(name, value)| {
            let name = name.as_ref().to_str()?;
            removed(name, value.as_ref()).then(|| name.to_owned())
        })
        .collect()
}

fn removed(name: &str, value: &OsStr) -> bool {
    if name.eq_ignore_ascii_case(HAND_OVER) {
        return !value.to_str().is_some_and(is_process_id);
    }
    name.eq_ignore_ascii_case(COLLECTOR_ADDRESS)
        || name
            .get(..FRAMEWORK_PREFIX.len())
            .is_some_and(|start| start.eq_ignore_ascii_case(FRAMEWORK_PREFIX))
}

fn is_process_id(value: &str) -> bool {
    !value.is_empty() && value.bytes().all(|b| b.is_ascii_digit()) && value.parse::<u32>().is_ok()
}

/// Clears the framework's variables: `read` gives the environment, `remove` removes one name and says whether it
/// could. The environment is read again after each pass, since one removal may take only one of two spellings of a
/// name. True once [`framework_variables`] names nothing; false as soon as a removal fails, or when something is still
/// named after [`CLEARING_PASSES`] passes.
pub fn clear_framework_variables(
    mut read: impl FnMut() -> Vec<(OsString, OsString)>,
    mut remove: impl FnMut(&str) -> bool,
) -> bool {
    for _ in 0..CLEARING_PASSES {
        let names = framework_variables(read());
        if names.is_empty() {
            return true;
        }
        if !names.iter().all(|name| remove(name)) {
            return false;
        }
    }
    framework_variables(read()).is_empty()
}
