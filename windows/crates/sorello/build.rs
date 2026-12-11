//! Embeds the executable's resources in every Windows build (ruling W6): the manifest, the icon and the version
//! information, compiled by llvm-mingw's `windres` from a script written here. Without them Windows would run the app
//! DPI-unaware and as a program of the Vista era, so a Windows build that cannot make them fails. Other targets get
//! nothing: the executable is a Windows app, and on the Mac it only says so.
//!
//! Reads `LLVM_MINGW`, the llvm-mingw folder the Makefile passes (ruling B6), and `SORELLO_CHANNEL`, which picks the
//! identity exactly as `sorello-win-shell` does when it is compiled (ruling W3).

use std::env;
use std::path::{Path, PathBuf};
use std::process::Command;

#[path = "buildscript/resources.rs"]
mod resources;

use resources::{Resources, Version};

fn main() {
    let manifest_dir =
        PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").expect("Cargo sets CARGO_MANIFEST_DIR"));
    let shared = manifest_dir.join("../../resources");
    println!("cargo:rerun-if-changed=buildscript/resources.rs");
    println!(
        "cargo:rerun-if-changed={}",
        shared.join("sorello.exe.manifest").display()
    );
    println!(
        "cargo:rerun-if-changed={}",
        shared.join("sorello.ico").display()
    );
    println!("cargo:rerun-if-env-changed=LLVM_MINGW");
    println!("cargo:rerun-if-env-changed=SORELLO_CHANNEL");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    if let Err(problem) = embed(&shared) {
        panic!(
            "the Windows resources could not be built, and a build without them is refused: {problem}"
        );
    }
}

fn embed(shared: &Path) -> Result<(), String> {
    let triple = match env::var("CARGO_CFG_TARGET_ARCH").as_deref() {
        Ok("aarch64") => "aarch64-w64-mingw32",
        Ok("x86_64") => "x86_64-w64-mingw32",
        other => {
            return Err(format!(
                "no windres is known for the architecture {other:?}"
            ));
        }
    };
    let mingw = env::var_os("LLVM_MINGW")
        .filter(|value| !value.is_empty())
        .ok_or("LLVM_MINGW is not set; it names the llvm-mingw folder (windows/README.md, \"Setting up\")")?;
    let windres = Path::new(&mingw)
        .join("bin")
        .join(format!("{triple}-windres"));
    if !windres.is_file() {
        return Err(format!(
            "{} does not exist; is LLVM_MINGW the llvm-mingw folder?",
            windres.display()
        ));
    }

    let channel =
        sorello_win_shell::Channel::from_build_setting(env::var("SORELLO_CHANNEL").ok().as_deref());
    let identity = sorello_win_shell::Identity::of(channel);
    let version = env::var("CARGO_PKG_VERSION").map_err(|error| error.to_string())?;
    let resources = Resources {
        display_name: identity.display_name(),
        executable_name: identity.executable_name(),
        app_user_model_id: identity.app_user_model_id(),
        version: Version::parse(&version).map_err(|error| error.to_string())?,
    };

    let out = PathBuf::from(env::var_os("OUT_DIR").ok_or("Cargo did not set OUT_DIR")?);
    let template = std::fs::read_to_string(shared.join("sorello.exe.manifest"))
        .map_err(|error| format!("the manifest template: {error}"))?;
    let manifest_path = out.join("sorello.exe.manifest");
    let manifest = resources::manifest(&template, &resources).map_err(|error| error.to_string())?;
    std::fs::write(&manifest_path, manifest)
        .map_err(|error| format!("writing the manifest: {error}"))?;
    let icon = shared.join("sorello.ico");
    if !icon.is_file() {
        return Err(format!(
            "{} is missing; windows/scripts/make-icon.py makes it",
            icon.display()
        ));
    }
    let script = resources::script(&resources, &forward(&manifest_path), &forward(&icon))
        .map_err(|error| error.to_string())?;
    let script_path = out.join("sorello.rc");
    std::fs::write(&script_path, script)
        .map_err(|error| format!("writing the resource script: {error}"))?;

    let object = out.join("sorello-resources.o");
    let status = Command::new(&windres)
        .arg("--input")
        .arg(&script_path)
        .arg("--output")
        .arg(&object)
        .args(["--output-format", "coff"])
        .status()
        .map_err(|error| format!("running {}: {error}", windres.display()))?;
    if !status.success() {
        return Err(format!("{} failed ({status})", windres.display()));
    }
    // Linked into the executable as an object, so the resources are part of it whatever else the linker drops.
    println!("cargo:rustc-link-arg-bins={}", object.display());
    Ok(())
}

/// The path with forward slashes, which a resource script reads without escapes on every build machine.
fn forward(path: &Path) -> String {
    path.display().to_string().replace('\\', "/")
}
