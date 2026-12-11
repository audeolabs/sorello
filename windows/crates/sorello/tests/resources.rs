//! The resources a Windows build embeds (ruling W6, ARCHITECTURE.md, section 12, "The executable's resources"), read
//! from the same code `build.rs` runs. That the compiled executable carries them is checked by `make app`, which reads
//! them back with `llvm-readobj`.

#[path = "../buildscript/resources.rs"]
mod resources;

use resources::{ResourceError, Resources, Version};

const TEMPLATE: &str = include_str!("../../../resources/sorello.exe.manifest");

fn development() -> Resources<'static> {
    Resources {
        display_name: "Sorello Dev",
        executable_name: "Sorello Dev.exe",
        app_user_model_id: "AudeoLabs.Sorello.Dev",
        version: Version::parse("0.0.2").unwrap(),
    }
}

#[test]
fn the_version_has_four_parts_with_a_zero_last() {
    let version = Version::parse("1.20.300").unwrap();
    assert_eq!(version.dotted(), "1.20.300.0");
    assert_eq!(version.commas(), "1,20,300,0");
}

#[test]
fn a_version_windows_cannot_hold_is_refused() {
    for text in [
        "0.1",
        "0.1.2.3",
        "0.0.2-nightly",
        "1.2.65536",
        "1.2.x",
        "1..2",
        "",
        "+1.2.3",
        "1.2. 3",
    ] {
        assert_eq!(
            Version::parse(text),
            Err(ResourceError::Version(text.to_owned())),
            "{text:?}"
        );
    }
    assert!(Version::parse("65535.0.0").is_ok());
}

#[test]
fn the_manifest_names_the_identity_and_version_and_asks_for_what_the_contract_lists() {
    let manifest = resources::manifest(TEMPLATE, &development()).unwrap();
    assert!(manifest.contains(r#"name="AudeoLabs.Sorello.Dev" version="0.0.2.0""#));
    assert!(
        !manifest.contains('@'),
        "a placeholder was left: {manifest}"
    );
    for needed in [
        r#"<requestedExecutionLevel level="asInvoker" uiAccess="false"/>"#,
        r#"<supportedOS Id="{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}"/>"#,
        ">PerMonitorV2</dpiAwareness>",
        ">true</longPathAware>",
        r#"name="Microsoft.Windows.Common-Controls" version="6.0.0.0""#,
    ] {
        assert!(manifest.contains(needed), "missing {needed}");
    }
    // `dpiAware` is ignored beside `dpiAwareness` on every target, so it is left out.
    assert!(!manifest.contains("<dpiAware>"));
}

#[test]
fn the_release_manifest_differs_only_in_its_name() {
    let release = Resources {
        app_user_model_id: "AudeoLabs.Sorello",
        ..development()
    };
    let dev = resources::manifest(TEMPLATE, &development()).unwrap();
    let rel = resources::manifest(TEMPLATE, &release).unwrap();
    assert_eq!(
        dev.replace("AudeoLabs.Sorello.Dev", "AudeoLabs.Sorello"),
        rel
    );
}

#[test]
fn a_template_without_each_placeholder_once_is_refused() {
    let resources = development();
    assert_eq!(
        resources::manifest("<x/>", &resources),
        Err(ResourceError::Template("@NAME@"))
    );
    assert_eq!(
        resources::manifest("@NAME@ @NAME@ @VERSION@", &resources),
        Err(ResourceError::Template("@NAME@"))
    );
    assert_eq!(
        resources::manifest("@NAME@", &resources),
        Err(ResourceError::Template("@VERSION@"))
    );
}

#[test]
fn the_script_holds_the_manifest_the_icon_and_the_version_and_nothing_else() {
    let script = resources::script(
        &development(),
        "/out/sorello.exe.manifest",
        "/res/sorello.ico",
    )
    .unwrap();
    let statements: Vec<&str> = script
        .lines()
        .filter(|line| !line.starts_with(' ') && !line.starts_with('#'))
        .collect();
    assert_eq!(
        statements,
        [
            r#"1 24 "/out/sorello.exe.manifest""#,
            r#"1 ICON "/res/sorello.ico""#,
            "1 VERSIONINFO",
            "FILEVERSION 0,0,2,0",
            "PRODUCTVERSION 0,0,2,0",
            "FILEOS 0x40004",
            "FILETYPE 0x1",
            "BEGIN",
            "END",
        ]
    );
    for value in [
        r#"VALUE "CompanyName", "Audeo Labs""#,
        r#"VALUE "FileDescription", "Sorello Dev""#,
        r#"VALUE "FileVersion", "0.0.2.0""#,
        r#"VALUE "OriginalFilename", "Sorello Dev.exe""#,
        r#"VALUE "ProductName", "Sorello Dev""#,
        r#"VALUE "ProductVersion", "0.0.2.0""#,
        r#"VALUE "Translation", 0x409, 1200"#,
    ] {
        assert!(script.contains(value), "missing {value}");
    }
}

#[test]
fn a_value_the_script_cannot_hold_is_refused() {
    let resources = development();
    for path in [r#"/a"b.ico"#, r"C:\res\sorello.ico", "/a\nb.ico"] {
        assert_eq!(
            resources::script(&resources, "/m", path),
            Err(ResourceError::Unwritable(path.to_owned())),
            "{path:?}"
        );
    }
    let quoted = Resources {
        display_name: "Sorello \"Dev\"",
        ..development()
    };
    assert!(matches!(
        resources::script(&quoted, "/m", "/i"),
        Err(ResourceError::Unwritable(_))
    ));
}
