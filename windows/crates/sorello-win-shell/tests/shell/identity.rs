use sorello_win_shell::{Channel, DataFolderError, INJECTED_TAG, Identity};

#[test]
fn only_exactly_release_builds_the_release_channel() {
    assert_eq!(
        Channel::from_build_setting(Some("release")),
        Channel::Release
    );
    for other in [
        None,
        Some(""),
        Some("Release"),
        Some("release "),
        Some("releases"),
        Some("dev"),
        Some("nightly"),
    ] {
        assert_eq!(
            Channel::from_build_setting(other),
            Channel::Development,
            "{other:?}"
        );
    }
}

#[test]
fn a_plain_build_is_development() {
    // The test build is a plain cargo build unless SORELLO_CHANNEL was set for it.
    let expected = Channel::from_build_setting(option_env!("SORELLO_CHANNEL"));
    assert_eq!(Channel::BUILT, expected);
}

#[test]
fn the_two_identities_are_the_contracts() {
    let dev = Identity::of(Channel::Development);
    assert_eq!(dev.display_name(), "Sorello Dev");
    assert_eq!(dev.executable_name(), "Sorello Dev.exe");
    assert_eq!(dev.app_user_model_id(), "AudeoLabs.Sorello.Dev");
    assert_eq!(dev.machine_name(), "com.audeolabs.sorello.dev");

    let release = Identity::of(Channel::Release);
    assert_eq!(release.display_name(), "Sorello");
    assert_eq!(release.executable_name(), "Sorello.exe");
    assert_eq!(release.app_user_model_id(), "AudeoLabs.Sorello");
    assert_eq!(release.machine_name(), "com.audeolabs.sorello");
}

#[test]
fn no_field_is_shared_between_identities() {
    let (dev, release) = (
        Identity::of(Channel::Development),
        Identity::of(Channel::Release),
    );
    assert_ne!(dev.display_name(), release.display_name());
    assert_ne!(dev.executable_name(), release.executable_name());
    assert_ne!(dev.app_user_model_id(), release.app_user_model_id());
    assert_ne!(dev.machine_name(), release.machine_name());
    assert_ne!(dev.data_folder(r"C:\L"), release.data_folder(r"C:\L"));
}

#[test]
fn app_user_model_ids_follow_microsofts_rules() {
    for channel in [Channel::Development, Channel::Release] {
        let id = Identity::of(channel).app_user_model_id();
        assert!(!id.contains(' '), "{id}");
        assert!(id.chars().count() <= 128, "{id}");
        assert!(id.is_ascii() && Identity::of(channel).machine_name().is_ascii());
    }
}

#[test]
fn the_data_folder_is_named_for_the_identity_under_local_app_data() {
    let base = r"C:\Users\someone\AppData\Local";
    let dev = Identity::of(Channel::Development)
        .data_folder(base)
        .unwrap();
    let release = Identity::of(Channel::Release).data_folder(base).unwrap();
    assert_eq!(
        dev.to_str(),
        Some(r"C:\Users\someone\AppData\Local\Sorello Dev")
    );
    assert_eq!(
        release.to_str(),
        Some(r"C:\Users\someone\AppData\Local\Sorello")
    );
}

#[test]
fn a_trailing_separator_is_not_doubled() {
    let folder = Identity::of(Channel::Release)
        .data_folder(r"D:\Profiles\x\")
        .unwrap();
    assert_eq!(folder.to_str(), Some(r"D:\Profiles\x\Sorello"));
    let root = Identity::of(Channel::Release).data_folder(r"D:\").unwrap();
    assert_eq!(root.to_str(), Some(r"D:\Sorello"));
}

#[test]
fn unc_and_verbatim_folders_are_absolute() {
    let id = Identity::of(Channel::Release);
    assert_eq!(
        id.data_folder(r"\\server\share\x").unwrap().to_str(),
        Some(r"\\server\share\x\Sorello")
    );
    assert_eq!(
        id.data_folder(r"\\?\C:\x").unwrap().to_str(),
        Some(r"\\?\C:\x\Sorello")
    );
}

#[test]
fn a_relative_folder_is_refused() {
    let id = Identity::of(Channel::Release);
    for relative in [
        "",
        "Local",
        r"C:Local",
        r"\Users\x",
        "/Users/x",
        "1:\\x",
        r"\",
    ] {
        assert_eq!(
            id.data_folder(relative),
            Err(DataFolderError::NotAbsolute),
            "{relative:?}"
        );
    }
}

#[test]
fn the_injected_tag_spells_sorello() {
    assert_eq!(&INJECTED_TAG.to_be_bytes()[1..], b"SORELLO");
    assert_eq!(INJECTED_TAG.to_be_bytes()[0], 0);
}
