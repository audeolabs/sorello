//! Which variables the app removes from its own environment before the UI framework starts, and the clearing that
//! reads the environment again until none is left (ruling A29).

use std::ffi::OsString;

use sorello_app::{CLEARING_PASSES, clear_framework_variables, framework_variables};

fn vars(pairs: &[(&str, &str)]) -> Vec<(OsString, OsString)> {
    pairs
        .iter()
        .map(|&(name, value)| (OsString::from(name), OsString::from(value)))
        .collect()
}

fn named(pairs: &[(&str, &str)]) -> Vec<String> {
    framework_variables(vars(pairs))
}

/// A string that is not Unicode, as this platform spells one.
fn not_unicode(prefix: &str) -> OsString {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStringExt;
        let mut bytes = prefix.as_bytes().to_vec();
        bytes.push(0xFF);
        OsString::from_vec(bytes)
    }
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStringExt;
        let mut units: Vec<u16> = prefix.encode_utf16().collect();
        units.push(0xD800);
        OsString::from_wide(&units)
    }
}

#[test]
fn every_name_beginning_rune_underscore_goes() {
    assert_eq!(
        named(&[
            ("RUNE_PERF", "1"),
            ("RUNE_READY_DIR", "C:\\somewhere"),
            ("RUNE_", "x"),
            ("RUNE_X_Y_Z", ""),
        ]),
        ["RUNE_PERF", "RUNE_READY_DIR", "RUNE_", "RUNE_X_Y_Z"]
    );
}

#[test]
fn case_does_not_matter_as_it_does_not_to_windows() {
    assert_eq!(
        named(&[
            ("rune_perf", "1"),
            ("Rune_Ready_Dir", "x"),
            ("rUNE_dirs_root", "x")
        ]),
        ["rune_perf", "Rune_Ready_Dir", "rUNE_dirs_root"]
    );
    assert_eq!(
        named(&[("otel_exporter_otlp_endpoint", "http://127.0.0.1:27686")]),
        ["otel_exporter_otlp_endpoint"]
    );
}

#[test]
fn the_collector_address_goes() {
    assert_eq!(
        named(&[("OTEL_EXPORTER_OTLP_ENDPOINT", "http://127.0.0.1:4318")]),
        ["OTEL_EXPORTER_OTLP_ENDPOINT"]
    );
}

#[test]
fn nothing_else_goes_whatever_it_looks_like() {
    assert!(
        named(&[
            ("PATH", "C:\\Windows"),
            ("RUNE", "1"),
            ("RUNECRAFT", "1"),
            ("RUNE-PERF", "1"),
            ("MY_RUNE_PERF", "1"),
            (" RUNE_PERF", "1"),
            ("_RUNE_PERF", "1"),
            ("OTEL_EXPORTER_OTLP_ENDPOINT_X", "x"),
            ("OTEL_EXPORTER_OTLP_TRACES_ENDPOINT", "x"),
            ("OTEL_SERVICE_NAME", "x"),
            ("WGPU_ADAPTER_NAME", "x"),
            ("", ""),
        ])
        .is_empty()
    );
}

#[test]
fn a_name_that_is_not_unicode_stays() {
    // Every name the framework reads is ASCII and Windows compares whole names, so such a name is never one of them.
    let names = framework_variables([
        (not_unicode("RUNE_"), OsString::from("1")),
        (OsString::from("RUNE_PERF"), OsString::from("1")),
    ]);
    assert_eq!(names, ["RUNE_PERF"]);
}

#[test]
fn a_value_decides_nothing_but_for_the_hand_over() {
    assert_eq!(
        framework_variables([(OsString::from("RUNE_PERF"), not_unicode("1"))]),
        ["RUNE_PERF"]
    );
}

#[test]
fn the_framework_s_own_hand_over_stays_while_it_holds_a_process_id() {
    // Rune sets it, to the quitting copy's process id, on the copy it starts for a launch that came while the app quit.
    assert!(named(&[("RUNE_INSTANCE_HANDED", "4242")]).is_empty());
    assert!(named(&[("rune_instance_handed", "0")]).is_empty());
    assert!(named(&[("RUNE_INSTANCE_HANDED", "4294967295")]).is_empty());
}

#[test]
fn a_hand_over_that_is_not_a_process_id_goes() {
    for value in [
        "",
        "x",
        "+42",
        "-1",
        " 42",
        "42 ",
        "4294967296",
        "1e3",
        "0x10",
    ] {
        assert_eq!(
            named(&[("RUNE_INSTANCE_HANDED", value)]),
            ["RUNE_INSTANCE_HANDED"],
            "{value:?}"
        );
    }
    assert_eq!(
        framework_variables([(OsString::from("RUNE_INSTANCE_HANDED"), not_unicode("42"))]),
        ["RUNE_INSTANCE_HANDED"]
    );
}

#[test]
fn the_relaunch_variable_goes() {
    // Set only when an app asks the framework to restart it, which Sorello never does.
    assert_eq!(
        named(&[("RUNE_RELAUNCH_AFTER", "4242")]),
        ["RUNE_RELAUNCH_AFTER"]
    );
}

#[test]
fn the_order_of_the_environment_is_kept() {
    assert_eq!(
        named(&[
            ("RUNE_B", ""),
            ("PATH", ""),
            ("OTEL_EXPORTER_OTLP_ENDPOINT", ""),
            ("RUNE_A", "")
        ]),
        ["RUNE_B", "OTEL_EXPORTER_OTLP_ENDPOINT", "RUNE_A"]
    );
}

/// An environment that removes as Windows does: the first entry whose name matches without regard to case.
struct Fake {
    entries: Vec<(OsString, OsString)>,
    removed: Vec<String>,
    refuse: Option<&'static str>,
    deaf: bool,
}

impl Fake {
    fn new(pairs: &[(&str, &str)]) -> Self {
        Fake {
            entries: vars(pairs),
            removed: Vec::new(),
            refuse: None,
            deaf: false,
        }
    }

    fn clear(&mut self) -> bool {
        let cell = std::cell::RefCell::new(self);
        clear_framework_variables(
            || cell.borrow().entries.clone(),
            |name| {
                let mut fake = cell.borrow_mut();
                fake.removed.push(name.to_owned());
                if fake.refuse == Some(name) {
                    return false;
                }
                if !fake.deaf
                    && let Some(at) = fake.entries.iter().position(|(entry, _)| {
                        entry.to_str().is_some_and(|e| e.eq_ignore_ascii_case(name))
                    })
                {
                    fake.entries.remove(at);
                }
                true
            },
        )
    }

    fn names(&self) -> Vec<String> {
        self.entries
            .iter()
            .map(|(name, _)| name.to_string_lossy().into_owned())
            .collect()
    }
}

#[test]
fn clearing_removes_each_and_leaves_the_rest() {
    let mut env = Fake::new(&[
        ("PATH", "x"),
        ("RUNE_PERF", "1"),
        ("rune_ready_dir", "x"),
        ("OTEL_EXPORTER_OTLP_ENDPOINT", "x"),
        ("RUNE_INSTANCE_HANDED", "4242"),
        ("TEMP", "x"),
    ]);
    assert!(env.clear());
    assert_eq!(env.names(), ["PATH", "RUNE_INSTANCE_HANDED", "TEMP"]);
    assert_eq!(
        env.removed,
        ["RUNE_PERF", "rune_ready_dir", "OTEL_EXPORTER_OTLP_ENDPOINT"]
    );
}

#[test]
fn clearing_an_environment_with_nothing_to_remove_removes_nothing() {
    let mut env = Fake::new(&[("PATH", "x")]);
    assert!(env.clear());
    assert!(env.removed.is_empty());
}

#[test]
fn two_spellings_of_one_name_are_both_removed() {
    // Only a parent that built the block itself can give a process two entries Windows takes as one name; each
    // removal takes one of them, so the environment is read again until none is left.
    let mut env = Fake::new(&[
        ("RUNE_READY_DIR", "a"),
        ("rune_ready_dir", "b"),
        ("Rune_Ready_Dir", "c"),
    ]);
    assert!(env.clear());
    assert!(env.names().is_empty());
}

#[test]
fn a_refused_removal_fails_the_clearing() {
    let mut env = Fake::new(&[("RUNE_PERF", "1"), ("RUNE_READY_DIR", "x")]);
    env.refuse = Some("RUNE_PERF");
    assert!(!env.clear());
}

#[test]
fn a_removal_that_removes_nothing_fails_after_the_passes() {
    let mut env = Fake::new(&[("RUNE_PERF", "1")]);
    env.deaf = true;
    assert!(!env.clear());
    assert_eq!(env.removed.len(), CLEARING_PASSES);
}

#[test]
fn a_bad_spelling_of_the_hand_over_takes_the_good_one_with_it() {
    // Windows may remove the kept entry when asked to remove the other spelling; what is left is read again, so no
    // value but a process id can remain.
    let mut env = Fake::new(&[
        ("RUNE_INSTANCE_HANDED", "4242"),
        ("rune_instance_handed", "C:\\x"),
    ]);
    assert!(env.clear());
    assert!(env.names().is_empty());
}
