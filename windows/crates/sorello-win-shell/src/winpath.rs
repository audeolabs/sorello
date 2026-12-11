//! Windows path rules, applied to strings so they hold on every host: `std::path::Path` follows the host's rules,
//! and on the Mac `C:\Users` is not absolute.

/// Whether `path` is absolute by Windows' rules: a drive letter followed by a separator (`C:\`), or two separators
/// (`\\server\share`, `\\?\C:\`). `C:name` (relative to the drive's current folder) and `\name` (relative to the
/// current drive) are not.
pub(crate) fn is_absolute(path: &str) -> bool {
    let mut chars = path.chars();
    match (chars.next(), chars.next(), chars.next()) {
        (Some(first), Some(second), _) if is_separator(first) && is_separator(second) => true,
        (Some(drive), Some(':'), Some(separator)) => {
            drive.is_ascii_alphabetic() && is_separator(separator)
        }
        _ => false,
    }
}

/// Windows accepts both slashes as separators.
pub(crate) fn is_separator(c: char) -> bool {
    c == '\\' || c == '/'
}

/// Whether two paths name the same file as far as text can tell: equal after simple lowercasing, char by char.
/// NTFS compares names without regard to case; it does not resolve links here, and neither does this.
pub(crate) fn same_path(a: &str, b: &str) -> bool {
    a.chars()
        .map(simple_lowercase)
        .eq(b.chars().map(simple_lowercase))
}

/// Unicode's simple lowercase mapping: one character for one. `char::to_lowercase` is the full mapping, which
/// differs only where it yields more than one character; there the simple mapping is the first of them for
/// U+0130 (İ → i) and the character itself otherwise.
fn simple_lowercase(c: char) -> char {
    if c == '\u{130}' {
        return 'i';
    }
    let mut lower = c.to_lowercase();
    match (lower.next(), lower.next()) {
        (Some(single), None) => single,
        _ => c,
    }
}
