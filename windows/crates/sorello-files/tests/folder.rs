//! The contract of `Folder` and `Patience`, through the public API, against real files in a scratch directory.

use std::fs;
use std::io::{self, Read as _, Seek as _, SeekFrom, Write as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use sorello_files::{Folder, Patience, Read, Stored, is_temporary};

/// A directory of its own under the system's temporary directory, removed when dropped.
struct Scratch {
    directory: PathBuf,
}

impl Scratch {
    fn new() -> Scratch {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let directory = std::env::temp_dir().join(format!(
            "sorello-files-tests-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&directory);
        fs::create_dir_all(&directory).expect("a scratch directory");
        Scratch { directory }
    }

    /// A folder whose root does not exist yet, one level down, so writing must make it.
    fn folder(&self) -> Folder {
        Folder::new(self.root(), Patience::brief())
    }

    fn root(&self) -> PathBuf {
        self.directory.join("Sorello")
    }

    /// Somewhere outside the folder's root.
    fn outside(&self) -> PathBuf {
        let outside = self.directory.join("elsewhere");
        fs::create_dir_all(&outside).expect("a directory outside the root");
        outside
    }

    /// The names in `directory`, sorted.
    fn listing(directory: &Path) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(directory)
            .map(|entries| {
                entries
                    .filter_map(Result::ok)
                    .map(|e| e.file_name().to_string_lossy().into_owned())
                    .collect()
            })
            .unwrap_or_default();
        names.sort();
        names
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        #[cfg(unix)]
        {
            // A test may leave a directory without permissions; give them back so it can be removed.
            use std::os::unix::fs::PermissionsExt as _;
            for entry in walk(&self.directory) {
                let _ = fs::set_permissions(&entry, fs::Permissions::from_mode(0o700));
            }
        }
        let _ = fs::remove_dir_all(&self.directory);
    }
}

#[cfg(unix)]
fn walk(directory: &Path) -> Vec<PathBuf> {
    use std::os::unix::fs::PermissionsExt as _;
    let _ = fs::set_permissions(directory, fs::Permissions::from_mode(0o700));
    let mut found = vec![directory.to_path_buf()];
    if let Ok(entries) = fs::read_dir(directory) {
        for entry in entries.filter_map(Result::ok) {
            if entry.file_type().is_ok_and(|t| t.is_dir()) {
                found.extend(walk(&entry.path()));
            }
        }
    }
    found
}

/// How many seconds of names a test fills in ahead of a move: far longer than a loaded machine takes to get there.
const WINDOW: u64 = 20;

fn seconds_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

// MARK: - Replacing

#[test]
fn replace_makes_the_root_and_writes_the_file_whole_leaving_no_temporary() {
    let scratch = Scratch::new();
    let folder = scratch.folder();
    folder.replace("settings.json", b"first").expect("written");
    assert_eq!(
        fs::read(scratch.root().join("settings.json")).unwrap(),
        b"first"
    );
    folder
        .replace("settings.json", b"second, longer")
        .expect("replaced");
    assert_eq!(
        fs::read(scratch.root().join("settings.json")).unwrap(),
        b"second, longer"
    );
    folder
        .replace("history/index.json", b"{}")
        .expect("a folder below is made");
    assert_eq!(
        fs::read(scratch.root().join("history/index.json")).unwrap(),
        b"{}"
    );
    assert_eq!(
        Scratch::listing(&scratch.root()),
        ["history", "settings.json"]
    );
    assert_eq!(
        Scratch::listing(&scratch.root().join("history")),
        ["index.json"]
    );
}

#[test]
fn a_replace_that_fails_leaves_the_old_content_and_no_temporary() {
    let scratch = Scratch::new();
    let folder = scratch.folder();
    // A folder with something in it cannot be renamed over, on any system.
    fs::create_dir_all(scratch.root().join("dictionary.json/kept")).unwrap();
    let error = folder
        .replace("dictionary.json", b"new")
        .expect_err("not replaced");
    assert_ne!(error.kind(), io::ErrorKind::InvalidInput);
    assert!(scratch.root().join("dictionary.json/kept").is_dir());
    assert_eq!(Scratch::listing(&scratch.root()), ["dictionary.json"]);
}

#[cfg(unix)]
#[test]
fn a_replace_that_cannot_create_its_temporary_changes_nothing() {
    use std::os::unix::fs::PermissionsExt as _;
    let scratch = Scratch::new();
    let folder = scratch.folder();
    folder.replace("macros.json", b"old").unwrap();
    fs::set_permissions(scratch.root(), fs::Permissions::from_mode(0o500)).unwrap();
    let refused = folder.replace("macros.json", b"new");
    fs::set_permissions(scratch.root(), fs::Permissions::from_mode(0o700)).unwrap();
    assert!(
        refused.is_err(),
        "a read-only folder refuses the new file (this test cannot bind as a superuser)"
    );
    assert_eq!(
        fs::read(scratch.root().join("macros.json")).unwrap(),
        b"old"
    );
    assert_eq!(Scratch::listing(&scratch.root()), ["macros.json"]);
}

#[test]
fn write_creates_or_truncates_in_place() {
    let scratch = Scratch::new();
    let folder = scratch.folder();
    folder
        .write("model/.marker", b"a long first content")
        .unwrap();
    folder.write("model/.marker", b"short").unwrap();
    assert_eq!(
        fs::read(scratch.root().join("model/.marker")).unwrap(),
        b"short"
    );
}

#[test]
fn open_to_append_continues_at_the_end_and_can_be_emptied() {
    let scratch = Scratch::new();
    let folder = scratch.folder();
    {
        let mut file = folder.open_to_append("m/tokenizer/vocab.txt").unwrap();
        file.write_all(b"abc").unwrap();
    }
    let mut file = folder.open_to_append("m/tokenizer/vocab.txt").unwrap();
    assert_eq!(file.stream_position().unwrap(), 3);
    file.write_all(b"def").unwrap();
    drop(file);
    let path = scratch.root().join("m/tokenizer/vocab.txt");
    assert_eq!(fs::read(&path).unwrap(), b"abcdef");
    let mut file = folder.open_to_append("m/tokenizer/vocab.txt").unwrap();
    file.set_len(0).unwrap();
    file.seek(SeekFrom::Start(0)).unwrap();
    file.write_all(b"x").unwrap();
    drop(file);
    assert_eq!(fs::read(&path).unwrap(), b"x");
}

#[test]
fn create_dirs_makes_every_folder_of_the_name() {
    let scratch = Scratch::new();
    scratch.folder().create_dirs("a/b/c").unwrap();
    assert!(scratch.root().join("a/b/c").is_dir());
    scratch
        .folder()
        .create_dirs("a/b/c")
        .expect("again is fine");
}

// MARK: - Reading

#[test]
fn read_tells_missing_from_bytes_from_too_large() {
    let scratch = Scratch::new();
    let folder = scratch.folder();
    assert!(
        matches!(folder.read("settings.json", 10), Read::Missing),
        "no root yet"
    );
    folder.replace("settings.json", b"0123456789").unwrap();
    assert!(matches!(folder.read("settings.json", 10), Read::Bytes(b) if b == b"0123456789"));
    assert!(matches!(folder.read("settings.json", 9), Read::TooLarge));
    assert!(matches!(folder.read("other.json", 10), Read::Missing));
    assert!(matches!(
        folder.read("absent/other.json", 10),
        Read::Missing
    ));
    assert!(matches!(folder.read("settings.json", 0), Read::TooLarge));
    folder.replace("empty.json", b"").unwrap();
    assert!(matches!(folder.read("empty.json", 0), Read::Bytes(b) if b.is_empty()));
}

#[test]
fn a_directory_is_not_missing_and_cannot_be_read() {
    let scratch = Scratch::new();
    let folder = scratch.folder();
    fs::create_dir_all(scratch.root().join("settings.json")).unwrap();
    assert!(matches!(
        folder.read("settings.json", 100),
        Read::Unopenable
    ));
    assert!(!folder.is_missing("settings.json"));
    assert_eq!(folder.len("settings.json"), None);
    assert!(folder.open("settings.json").is_err());
    // A file where a folder should be is not "nothing there" either.
    folder.replace("file", b"x").unwrap();
    assert!(matches!(folder.read("file/below", 100), Read::Unopenable));
    assert!(!folder.is_missing("file/below"));
}

#[cfg(unix)]
#[test]
fn a_file_in_a_folder_that_cannot_be_searched_is_unopenable_never_missing() {
    use std::os::unix::fs::PermissionsExt as _;
    let scratch = Scratch::new();
    let folder = scratch.folder();
    folder.replace("history/index.json", b"{}").unwrap();
    fs::set_permissions(
        scratch.root().join("history"),
        fs::Permissions::from_mode(0o000),
    )
    .unwrap();
    let read = folder.read("history/index.json", 100);
    let missing = folder.is_missing("history/index.json");
    fs::set_permissions(
        scratch.root().join("history"),
        fs::Permissions::from_mode(0o700),
    )
    .unwrap();
    assert!(
        matches!(read, Read::Unopenable),
        "this test cannot bind as a superuser"
    );
    assert!(!missing);
}

#[test]
fn len_and_open_see_regular_files_only() {
    let scratch = Scratch::new();
    let folder = scratch.folder();
    assert_eq!(folder.len("f"), None);
    assert!(
        folder
            .open("f")
            .expect("nothing there is not an error")
            .is_none()
    );
    folder.replace("f", b"12345").unwrap();
    assert_eq!(folder.len("f"), Some(5));
    let mut text = String::new();
    folder
        .open("f")
        .unwrap()
        .expect("there")
        .read_to_string(&mut text)
        .unwrap();
    assert_eq!(text, "12345");
}

// MARK: - Names

#[test]
fn a_name_that_is_not_a_plain_relative_path_is_refused_and_touches_nothing() {
    let scratch = Scratch::new();
    let folder = scratch.folder();
    let outside = scratch.outside();
    fs::write(outside.join("x"), b"outside").unwrap();
    for name in [
        "",
        "/",
        "a//b",
        "a/",
        "/abs",
        ".",
        "..",
        "../elsewhere/x",
        "a/../../elsewhere/x",
        "a\\b",
        "c:x",
        "x:stream",
        "./x",
    ] {
        assert!(
            matches!(folder.read(name, 100), Read::Unopenable),
            "{name:?}"
        );
        assert!(!folder.is_missing(name), "{name:?}");
        assert_eq!(folder.len(name), None, "{name:?}");
        assert!(folder.open(name).is_err(), "{name:?}");
        for refused in [
            folder.replace(name, b"no"),
            folder.write(name, b"no"),
            folder.open_to_append(name).map(drop),
            folder.create_dirs(name),
            folder.remove(name),
            folder.remove_tree(name),
        ] {
            assert_eq!(
                refused.map_err(|e| e.kind()),
                Err(io::ErrorKind::InvalidInput),
                "{name:?}"
            );
        }
        assert!(!folder.move_aside(name), "{name:?}");
        assert_eq!(folder.remove_temporaries(name), 0, "{name:?}");
    }
    assert!(!scratch.root().exists(), "nothing was made");
    assert_eq!(fs::read(outside.join("x")).unwrap(), b"outside");
}

// MARK: - Links

#[cfg(unix)]
fn link(target: &Path, at: &Path) {
    std::os::unix::fs::symlink(target, at).expect("a symbolic link");
}

#[cfg(unix)]
#[test]
fn a_link_at_the_name_is_never_read_through() {
    let scratch = Scratch::new();
    let folder = scratch.folder();
    let outside = scratch.outside();
    fs::write(outside.join("secret"), b"outside").unwrap();
    fs::create_dir_all(scratch.root()).unwrap();
    link(
        &outside.join("secret"),
        &scratch.root().join("settings.json"),
    );
    assert!(matches!(
        folder.read("settings.json", 100),
        Read::Unopenable
    ));
    assert!(!folder.is_missing("settings.json"));
    assert_eq!(folder.len("settings.json"), None);
    assert!(folder.open("settings.json").is_err());
    assert!(!folder.move_aside("settings.json"));
    // A link to nothing is still something there.
    link(&outside.join("absent"), &scratch.root().join("dangling"));
    assert!(matches!(folder.read("dangling", 100), Read::Unopenable));
    assert!(!folder.is_missing("dangling"));
}

#[cfg(unix)]
#[test]
fn writing_at_a_link_replaces_the_link_and_never_what_it_leads_to() {
    let scratch = Scratch::new();
    let folder = scratch.folder();
    let outside = scratch.outside();
    fs::create_dir_all(scratch.root()).unwrap();
    for (name, write) in [
        (
            "replaced",
            &(|f: &Folder, n: &str| f.replace(n, b"new"))
                as &dyn Fn(&Folder, &str) -> io::Result<()>,
        ),
        ("written", &|f: &Folder, n: &str| f.write(n, b"new")),
        ("appended", &|f: &Folder, n: &str| {
            f.open_to_append(n)?.write_all(b"new")
        }),
    ] {
        fs::write(outside.join(name), b"outside").unwrap();
        link(&outside.join(name), &scratch.root().join(name));
        write(&folder, name).expect(name);
        assert_eq!(fs::read(outside.join(name)).unwrap(), b"outside", "{name}");
        let at = fs::symlink_metadata(scratch.root().join(name)).unwrap();
        assert!(at.is_file() && !at.file_type().is_symlink(), "{name}");
        assert_eq!(
            fs::read(scratch.root().join(name)).unwrap(),
            b"new",
            "{name}"
        );
    }
}

#[cfg(unix)]
#[test]
fn a_linked_folder_below_the_root_is_removed_never_written_into() {
    let scratch = Scratch::new();
    let folder = scratch.folder();
    let outside = scratch.outside();
    fs::write(outside.join("vocab.txt"), b"outside").unwrap();
    fs::create_dir_all(scratch.root().join("model")).unwrap();
    link(&outside, &scratch.root().join("model/tokenizer"));
    assert!(matches!(
        folder.read("model/tokenizer/vocab.txt", 100),
        Read::Unopenable
    ));
    assert!(!folder.is_missing("model/tokenizer/vocab.txt"));
    assert_eq!(folder.len("model/tokenizer/vocab.txt"), None);
    assert!(folder.open("model/tokenizer/vocab.txt").is_err());

    let mut file = folder.open_to_append("model/tokenizer/vocab.txt").unwrap();
    file.write_all(b"inside").unwrap();
    drop(file);
    assert_eq!(fs::read(outside.join("vocab.txt")).unwrap(), b"outside");
    assert_eq!(Scratch::listing(&outside), ["vocab.txt"]);
    let tokenizer = fs::symlink_metadata(scratch.root().join("model/tokenizer")).unwrap();
    assert!(tokenizer.is_dir() && !tokenizer.file_type().is_symlink());

    for (name, write) in [
        (
            "a",
            &(|f: &Folder| f.replace("model/a/x", b"new")) as &dyn Fn(&Folder) -> io::Result<()>,
        ),
        ("b", &|f: &Folder| f.write("model/b/x", b"new")),
        ("c", &|f: &Folder| f.create_dirs("model/c/x")),
    ] {
        link(&outside, &scratch.root().join("model").join(name));
        write(&folder).expect(name);
        assert_eq!(Scratch::listing(&outside), ["vocab.txt"], "{name}");
        assert!(
            !fs::symlink_metadata(scratch.root().join("model").join(name))
                .unwrap()
                .file_type()
                .is_symlink()
        );
    }
}

#[cfg(unix)]
#[test]
fn removing_a_link_removes_the_link_alone() {
    let scratch = Scratch::new();
    let folder = scratch.folder();
    let outside = scratch.outside();
    fs::write(outside.join("file"), b"outside").unwrap();
    fs::create_dir_all(scratch.root()).unwrap();
    link(&outside.join("file"), &scratch.root().join("one"));
    link(&outside, &scratch.root().join("tree"));
    link(&outside, &scratch.root().join("parent"));
    folder.remove("one").unwrap();
    folder.remove_tree("tree").unwrap();
    // Through a linked folder, nothing is followed: the link at the segment is not walked into.
    let _ = folder.remove("parent/file");
    let _ = folder.remove_tree("parent/file");
    assert_eq!(fs::read(outside.join("file")).unwrap(), b"outside");
    assert_eq!(Scratch::listing(&scratch.root()), ["parent"]);
}

#[cfg(unix)]
#[test]
fn the_root_itself_may_be_a_link() {
    let scratch = Scratch::new();
    let outside = scratch.outside();
    link(&outside, &scratch.root());
    let folder = scratch.folder();
    folder.replace("settings.json", b"{}").unwrap();
    assert!(matches!(folder.read("settings.json", 10), Read::Bytes(_)));
    assert_eq!(fs::read(outside.join("settings.json")).unwrap(), b"{}");
}

// MARK: - Moving aside

#[test]
fn an_unreadable_file_is_moved_beside_itself_never_over_another() {
    let scratch = Scratch::new();
    let folder = scratch.folder();
    folder.replace("macros.json", b"first").unwrap();
    assert!(folder.move_aside("macros.json"));
    folder.replace("macros.json", b"second").unwrap();
    assert!(folder.move_aside("macros.json"));
    assert!(folder.is_missing("macros.json"));
    let moved: Vec<String> = Scratch::listing(&scratch.root());
    assert_eq!(moved.len(), 2);
    let mut contents: Vec<Vec<u8>> = moved
        .iter()
        .map(|name| {
            assert!(
                name.starts_with("macros-unreadable-") && name.ends_with(".json"),
                "{name}"
            );
            fs::read(scratch.root().join(name)).unwrap()
        })
        .collect();
    contents.sort();
    assert_eq!(contents, [b"first".to_vec(), b"second".to_vec()]);
}

#[test]
fn a_file_without_an_extension_keeps_having_none() {
    let scratch = Scratch::new();
    let folder = scratch.folder();
    folder.replace("sub/notes", b"x").unwrap();
    assert!(folder.move_aside("sub/notes"));
    let moved = Scratch::listing(&scratch.root().join("sub"));
    assert_eq!(moved.len(), 1);
    assert!(moved[0].starts_with("notes-unreadable-"));
    assert!(!moved[0].contains('.'), "{}", moved[0]);
}

#[test]
fn when_every_name_is_taken_nothing_is_moved_or_overwritten() {
    let scratch = Scratch::new();
    let folder = scratch.folder();
    folder.replace("settings.json", b"damaged").unwrap();
    let now = seconds_now();
    // Every name the next seconds could choose, each holding something of its own.
    for seconds in now..now + WINDOW {
        for n in 0..100 {
            let suffix = if n == 0 {
                String::new()
            } else {
                format!("-{n}")
            };
            let name = format!("settings-unreadable-{seconds}{suffix}.json");
            fs::write(scratch.root().join(&name), name.as_bytes()).unwrap();
        }
    }
    assert!(!folder.move_aside("settings.json"));
    assert_eq!(
        fs::read(scratch.root().join("settings.json")).unwrap(),
        b"damaged"
    );
    for seconds in now..now + WINDOW {
        for n in 0..100 {
            let suffix = if n == 0 {
                String::new()
            } else {
                format!("-{n}")
            };
            let name = format!("settings-unreadable-{seconds}{suffix}.json");
            assert_eq!(
                fs::read(scratch.root().join(&name)).unwrap(),
                name.as_bytes()
            );
        }
    }
}

#[test]
fn a_taken_name_is_skipped() {
    let scratch = Scratch::new();
    let folder = scratch.folder();
    folder.replace("dictionary.json", b"damaged").unwrap();
    let now = seconds_now();
    for seconds in now..now + WINDOW {
        let name = format!("dictionary-unreadable-{seconds}.json");
        fs::write(scratch.root().join(&name), b"someone else's").unwrap();
    }
    assert!(folder.move_aside("dictionary.json"));
    let names = Scratch::listing(&scratch.root());
    let moved: Vec<&String> = names.iter().filter(|n| n.ends_with("-1.json")).collect();
    assert_eq!(moved.len(), 1, "{names:?}");
    assert_eq!(fs::read(scratch.root().join(moved[0])).unwrap(), b"damaged");
    for seconds in now..now + WINDOW {
        let name = format!("dictionary-unreadable-{seconds}.json");
        assert_eq!(
            fs::read(scratch.root().join(&name)).unwrap(),
            b"someone else's"
        );
    }
}

#[test]
fn only_a_regular_file_is_moved_aside() {
    let scratch = Scratch::new();
    let folder = scratch.folder();
    assert!(!folder.move_aside("absent.json"));
    fs::create_dir_all(scratch.root().join("folder.json")).unwrap();
    assert!(!folder.move_aside("folder.json"));
    assert_eq!(Scratch::listing(&scratch.root()), ["folder.json"]);
}

// MARK: - Removing

#[test]
fn remove_and_remove_tree_count_gone_as_removed() {
    let scratch = Scratch::new();
    let folder = scratch.folder();
    folder.remove("absent").expect("gone is removed");
    folder.remove_tree("absent").expect("gone is removed");
    folder.replace("a/b/c.wav", b"x").unwrap();
    // In a folder that exists too.
    folder.remove("absent.wav").expect("gone is removed");
    folder.remove("a/absent.wav").expect("gone is removed");
    folder.remove_tree("a/absent").expect("gone is removed");
    folder.replace("a/d.wav", b"x").unwrap();
    folder.replace("e.wav", b"x").unwrap();
    folder.remove("e.wav").unwrap();
    assert!(folder.is_missing("e.wav"));
    folder.remove_tree("a").unwrap();
    assert!(folder.is_missing("a"));
    folder.replace("f", b"x").unwrap();
    folder.remove_tree("f").expect("a file is a tree of one");
    assert!(folder.is_missing("f"));
}

#[test]
fn stale_temporaries_of_one_name_are_removed_and_nothing_else() {
    let scratch = Scratch::new();
    let folder = scratch.folder();
    folder.replace("history/index.json", b"{}").unwrap();
    let history = scratch.root().join("history");
    for name in [
        ".index.json.123.456.0.tmp",
        ".index.json.9.tmp",
        ".other.json.1.2.0.tmp",
        "index.json.tmp",
        ".index.json.bak",
        "1.wav",
    ] {
        fs::write(history.join(name), b"x").unwrap();
    }
    assert_eq!(folder.remove_temporaries("history/index.json"), 2);
    assert_eq!(
        Scratch::listing(&history),
        [
            ".index.json.bak",
            ".other.json.1.2.0.tmp",
            "1.wav",
            "index.json",
            "index.json.tmp"
        ]
    );
    assert_eq!(folder.remove_temporaries("history/index.json"), 0);
    assert_eq!(folder.remove_temporaries("absent/index.json"), 0);
}

#[test]
fn what_replace_leaves_is_temporary_and_nothing_else_is() {
    assert!(is_temporary(".settings.json.123.456.0.tmp"));
    assert!(is_temporary(".1700000000000.wav.1.2.3.tmp"));
    assert!(!is_temporary("settings.json"));
    assert!(!is_temporary("1.wav"));
    assert!(!is_temporary("index.json.tmp"));
    assert!(!is_temporary(".hidden"));
}

// MARK: - Opening a store's file: the one policy

fn decode(bytes: &[u8]) -> Option<String> {
    let text = std::str::from_utf8(bytes).ok()?;
    text.strip_prefix("v1:").map(str::to_owned)
}

fn empty() -> Option<Vec<u8>> {
    Some(b"v1:".to_vec())
}

#[test]
fn a_store_opens_nothing_as_new_and_writes_nothing() {
    let scratch = Scratch::new();
    let folder = scratch.folder();
    let found = folder.open_stored("store.json", 100, decode, empty);
    assert_eq!(found, Stored::New);
    assert!(found.may_write());
    assert!(!scratch.root().exists());
}

#[test]
fn a_store_loads_its_file_and_sweeps_its_temporaries_first() {
    let scratch = Scratch::new();
    let folder = scratch.folder();
    folder.replace("store.json", b"v1:words").unwrap();
    fs::write(scratch.root().join(".store.json.1.2.0.tmp"), b"half").unwrap();
    fs::write(scratch.root().join(".other.json.1.2.0.tmp"), b"not mine").unwrap();
    let found = folder.open_stored("store.json", 100, decode, empty);
    assert_eq!(found, Stored::Loaded("words".to_owned()));
    assert!(found.may_write());
    assert_eq!(
        Scratch::listing(&scratch.root()),
        [".other.json.1.2.0.tmp", "store.json"]
    );
}

#[test]
fn an_unreadable_store_file_is_moved_aside_and_replaced_with_the_empty_one() {
    for (contents, max) in [(&b"garbage"[..], 100), (&b"v1:far too long"[..], 5)] {
        let scratch = Scratch::new();
        let folder = scratch.folder();
        folder.replace("store.json", contents).unwrap();
        let found = folder.open_stored("store.json", max, decode, empty);
        assert_eq!(found, Stored::Unreadable { moved: true });
        assert!(found.may_write());
        assert_eq!(fs::read(scratch.root().join("store.json")).unwrap(), b"v1:");
        let names = Scratch::listing(&scratch.root());
        assert_eq!(names.len(), 2, "{names:?}");
        let moved = names
            .iter()
            .find(|n| n.starts_with("store-unreadable-"))
            .unwrap();
        assert_eq!(fs::read(scratch.root().join(moved)).unwrap(), contents);
    }
    // With no empty file to write, nothing is written in its place: the store's first change writes it.
    let scratch = Scratch::new();
    let folder = scratch.folder();
    folder.replace("store.json", b"garbage").unwrap();
    let found = folder.open_stored("store.json", 100, decode, || None);
    assert_eq!(found, Stored::Unreadable { moved: true });
    assert!(folder.is_missing("store.json"));
}

#[test]
fn something_a_store_cannot_read_is_left_alone() {
    let scratch = Scratch::new();
    let folder = scratch.folder();
    fs::create_dir_all(scratch.root().join("store.json/inside")).unwrap();
    let found = folder.open_stored("store.json", 100, decode, empty);
    assert_eq!(found, Stored::Unopenable);
    assert!(!found.may_write());
    assert!(scratch.root().join("store.json/inside").is_dir());
    assert_eq!(Scratch::listing(&scratch.root()), ["store.json"]);
}

#[cfg(unix)]
#[test]
fn an_unreadable_store_file_that_cannot_be_moved_is_left_in_place_and_not_written_over() {
    use std::os::unix::fs::PermissionsExt as _;
    let scratch = Scratch::new();
    let folder = scratch.folder();
    folder.replace("store.json", b"garbage").unwrap();
    fs::set_permissions(scratch.root(), fs::Permissions::from_mode(0o500)).unwrap();
    let found = folder.open_stored("store.json", 100, decode, empty);
    fs::set_permissions(scratch.root(), fs::Permissions::from_mode(0o700)).unwrap();
    assert_eq!(
        found,
        Stored::Unreadable { moved: false },
        "this test cannot bind as a superuser"
    );
    assert!(!found.may_write());
    assert_eq!(
        fs::read(scratch.root().join("store.json")).unwrap(),
        b"garbage"
    );
    // Opened again once it can be moved, it is.
    assert_eq!(
        folder.open_stored("store.json", 100, decode, empty),
        Stored::Unreadable { moved: true }
    );
}

// MARK: - Patience

#[test]
fn patience_returns_the_first_success() {
    for patience in [
        Patience::brief(),
        Patience::long(),
        Patience::long().giving_way_to(|| true),
    ] {
        let calls = AtomicUsize::new(0);
        let got = patience.retry(|| {
            calls.fetch_add(1, Ordering::Relaxed);
            Ok::<_, io::Error>(7)
        });
        assert_eq!(got.unwrap(), 7);
        assert_eq!(calls.load(Ordering::Relaxed), 1);
    }
}

#[cfg(not(windows))]
#[test]
fn elsewhere_than_windows_nothing_is_tried_twice() {
    // On Windows these codes are a sharing violation and an access denial; here they mean other things, and an
    // open file never blocks an operation.
    for code in [5, 13, 32, 33, 1224] {
        let calls = AtomicUsize::new(0);
        let started = std::time::Instant::now();
        let got = Patience::long().retry(|| {
            calls.fetch_add(1, Ordering::Relaxed);
            Err::<(), _>(io::Error::from_raw_os_error(code))
        });
        assert_eq!(got.unwrap_err().raw_os_error(), Some(code));
        assert_eq!(calls.load(Ordering::Relaxed), 1);
        assert!(started.elapsed() < std::time::Duration::from_millis(100));
    }
}

#[test]
fn the_first_attempt_is_made_even_when_stopped() {
    let calls = AtomicUsize::new(0);
    let got = Patience::brief().giving_way_to(|| true).retry(|| {
        calls.fetch_add(1, Ordering::Relaxed);
        Err::<(), _>(io::Error::from(io::ErrorKind::NotFound))
    });
    assert_eq!(got.unwrap_err().kind(), io::ErrorKind::NotFound);
    assert_eq!(calls.load(Ordering::Relaxed), 1);
}

#[test]
fn debug_shows_no_path() {
    let folder = Folder::new("/Users/someone/private", Patience::brief());
    let shown = format!("{folder:?} {:?}", Patience::long());
    assert!(!shown.contains("someone"), "{shown}");
}

// MARK: - Windows only: another process holding a file

/// Holds `path` open, sharing nothing, for `held`, on another thread; returns once it is open.
#[cfg(windows)]
fn hold(path: &Path, held: std::time::Duration) -> std::thread::JoinHandle<()> {
    use std::os::windows::fs::OpenOptionsExt as _;
    let file = fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(path)
        .expect("held");
    std::thread::spawn(move || {
        std::thread::sleep(held);
        drop(file);
    })
}

#[cfg(windows)]
#[test]
fn a_file_held_for_a_moment_is_replaced_read_and_removed() {
    use std::time::Duration;
    let scratch = Scratch::new();
    let folder = scratch.folder();
    folder.replace("settings.json", b"old").unwrap();
    let path = scratch.root().join("settings.json");
    let holder = hold(&path, Duration::from_millis(150));
    folder
        .replace("settings.json", b"new")
        .expect("replaced once let go");
    holder.join().unwrap();
    let holder = hold(&path, Duration::from_millis(150));
    assert!(matches!(folder.read("settings.json", 10), Read::Bytes(b) if b == b"new"));
    holder.join().unwrap();
    let holder = hold(&path, Duration::from_millis(150));
    assert!(folder.move_aside("settings.json"));
    holder.join().unwrap();
    assert_eq!(Scratch::listing(&scratch.root()).len(), 1);
}

#[cfg(windows)]
#[test]
fn a_file_held_throughout_is_not_replaced_and_nothing_is_lost() {
    use std::time::{Duration, Instant};
    let scratch = Scratch::new();
    let folder = scratch.folder();
    folder.replace("settings.json", b"old").unwrap();
    let path = scratch.root().join("settings.json");
    let holder = hold(&path, Duration::from_secs(2));
    let started = Instant::now();
    assert!(folder.replace("settings.json", b"new").is_err());
    let took = started.elapsed();
    holder.join().unwrap();
    assert!(
        took >= Duration::from_millis(600) && took < Duration::from_millis(1500),
        "{took:?}"
    );
    assert_eq!(fs::read(&path).unwrap(), b"old");
    assert_eq!(Scratch::listing(&scratch.root()), ["settings.json"]);
}

#[cfg(windows)]
#[test]
fn a_held_file_gives_way_to_a_stop_promptly() {
    use std::sync::Arc;
    use std::sync::atomic::AtomicBool;
    use std::time::{Duration, Instant};
    let scratch = Scratch::new();
    let stop = Arc::new(AtomicBool::new(false));
    let flag = stop.clone();
    let folder = Folder::new(
        scratch.root(),
        Patience::long().giving_way_to(move || flag.load(Ordering::SeqCst)),
    );
    folder.write("m/export.safetensors", b"part").unwrap();
    let holder = hold(
        &scratch.root().join("m/export.safetensors"),
        Duration::from_secs(4),
    );
    let stopper = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(300));
        stop.store(true, Ordering::SeqCst);
        Instant::now()
    });
    let refused = folder.remove("m/export.safetensors");
    let ended = Instant::now();
    let stopped = stopper.join().unwrap();
    assert_eq!(refused.unwrap_err().kind(), io::ErrorKind::Interrupted);
    assert!(ended.duration_since(stopped) < Duration::from_millis(100));
    holder.join().unwrap();
}
