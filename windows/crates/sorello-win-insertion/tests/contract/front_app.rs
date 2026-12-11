//! The app in front: identified by its executable's file name, folded (ruling W7).

use sorello_win_insertion::front_app::{
    FrontApp, NameCache, ProcessFacts, file_name, front_app, hosted_content_pid, is_frame_host,
};

const OWN: u32 = 1;

fn facts<'a>(
    file: Option<&'a str>,
    description: Option<&'a str>,
    product: Option<&'a str>,
) -> ProcessFacts<'a> {
    ProcessFacts {
        pid: 50,
        image_file_name: file,
        file_description: description,
        product_name: product,
    }
}

fn app(executable: &str, name: &str) -> Option<FrontApp> {
    Some(FrontApp {
        executable: executable.into(),
        name: name.into(),
    })
}

#[test]
fn the_id_is_the_file_name_folded() {
    assert_eq!(
        front_app(
            &facts(Some("Code.exe"), Some("Visual Studio Code"), None),
            OWN
        ),
        app("code.exe", "Visual Studio Code")
    );
    assert_eq!(
        front_app(&facts(Some("WINWORD.EXE"), None, None), OWN),
        app("winword.exe", "WINWORD")
    );
    assert_eq!(
        front_app(&facts(Some("Ünïcode.exe"), None, None), OWN),
        app("ünïcode.exe", "Ünïcode")
    );
    assert_eq!(
        front_app(&facts(Some("İx.exe"), None, None), OWN)
            .unwrap()
            .executable,
        "i\u{307}x.exe"
    );
}

#[test]
fn the_name_falls_back_from_description_to_product_to_the_stem() {
    assert_eq!(
        front_app(&facts(Some("a.exe"), Some("  Desc  "), Some("Prod")), OWN),
        app("a.exe", "Desc")
    );
    assert_eq!(
        front_app(&facts(Some("a.exe"), Some("   "), Some("Prod")), OWN),
        app("a.exe", "Prod")
    );
    assert_eq!(
        front_app(&facts(Some("a.exe"), Some(""), Some(" ")), OWN),
        app("a.exe", "a")
    );
    assert_eq!(
        front_app(&facts(Some("tool"), None, None), OWN),
        app("tool", "tool")
    );
    assert_eq!(
        front_app(&facts(Some("Code - Insiders.Exe"), None, None), OWN),
        app("code - insiders.exe", "Code - Insiders")
    );
}

#[test]
fn sorello_itself_and_an_unreadable_process_are_not_reported() {
    let own = ProcessFacts {
        pid: OWN,
        ..facts(Some("Sorello.exe"), None, None)
    };
    assert_eq!(front_app(&own, OWN), None);
    assert_eq!(front_app(&facts(None, Some("Something"), None), OWN), None);
    assert_eq!(front_app(&facts(Some("  "), None, None), OWN), None);
}

#[test]
fn the_frame_host_itself_is_never_the_app() {
    assert_eq!(
        front_app(
            &facts(
                Some("ApplicationFrameHost.exe"),
                Some("Application Frame Host"),
                None
            ),
            OWN
        ),
        None
    );
    assert!(is_frame_host("APPLICATIONFRAMEHOST.EXE"));
    assert!(!is_frame_host("notepad.exe"));
}

#[test]
fn a_frame_hosts_content_is_the_first_child_of_another_process() {
    assert_eq!(
        hosted_content_pid("ApplicationFrameHost.exe", 10, &[10, 0, 33, 44]),
        Some(33)
    );
    assert_eq!(
        hosted_content_pid("applicationframehost.exe", 10, &[10, 10]),
        None
    );
    assert_eq!(hosted_content_pid("explorer.exe", 10, &[33]), None);
}

#[test]
fn the_file_name_is_what_follows_the_last_separator() {
    assert_eq!(file_name(r"C:\Program Files\App\App.exe"), "App.exe");
    assert_eq!(file_name("C:/x/y.exe"), "y.exe");
    assert_eq!(file_name("bare.exe"), "bare.exe");
}

#[test]
fn the_name_cache_keeps_64_and_drops_the_least_recently_used() {
    let mut cache = NameCache::new();
    assert!(cache.is_empty());
    for index in 0..64 {
        cache.insert(&format!("p{index}"), &format!("n{index}"));
    }
    assert_eq!(cache.get("p0").as_deref(), Some("n0"));
    cache.insert("p64", "n64");
    assert_eq!(cache.len(), NameCache::CAPACITY);
    assert_eq!(cache.get("p1"), None, "the least recently used went");
    assert_eq!(cache.get("p0").as_deref(), Some("n0"));
    cache.insert("p0", "renamed");
    assert_eq!(cache.get("p0").as_deref(), Some("renamed"));
    assert_eq!(cache.len(), NameCache::CAPACITY);
}
