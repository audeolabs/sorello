//! The executable's Windows resources (ruling W6) as text: the application manifest and the resource script that
//! llvm-mingw's `windres` compiles. `build.rs` and this crate's tests both include this file, so what a build embeds
//! is what the tests read.

use std::fmt;

/// What differs between builds: the identity (`sorello-win-shell`'s `Identity`, ruling W3) and the version.
pub struct Resources<'a> {
    /// The name people see. Becomes `FileDescription` and `ProductName`.
    pub display_name: &'a str,
    /// The executable's file name. Becomes `OriginalFilename`.
    pub executable_name: &'a str,
    /// The AppUserModelID. Becomes the manifest's assembly name.
    pub app_user_model_id: &'a str,
    /// The workspace version.
    pub version: Version,
}

/// A version Windows can hold: three numbers of at most 16 bits, which become the first three of `VERSIONINFO`'s
/// four (the fourth is always 0).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Version {
    major: u16,
    minor: u16,
    patch: u16,
}

/// Why the resources cannot be written. Each refuses the build rather than embedding something wrong.
#[derive(PartialEq, Eq, Debug)]
pub enum ResourceError {
    /// The version is not `major.minor.patch` with each part a whole number below 65,536. A pre-release suffix
    /// (`0.1.0-beta`) has no place in `VERSIONINFO`, so it is refused rather than dropped.
    Version(String),
    /// A value cannot be written into the resource script: it holds a double quote, a backslash or a control
    /// character.
    Unwritable(String),
    /// The manifest template does not hold each placeholder exactly once.
    Template(&'static str),
}

impl fmt::Display for ResourceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ResourceError::Version(text) => {
                write!(
                    f,
                    "the version {text:?} is not three whole numbers below 65536, as Windows needs"
                )
            }
            ResourceError::Unwritable(text) => {
                write!(f, "{text:?} cannot be written into a resource script")
            }
            ResourceError::Template(placeholder) => {
                write!(
                    f,
                    "the manifest template must hold {placeholder} exactly once"
                )
            }
        }
    }
}

impl Version {
    /// Reads `major.minor.patch`, as Cargo gives `CARGO_PKG_VERSION`.
    pub fn parse(text: &str) -> Result<Version, ResourceError> {
        let refuse = || ResourceError::Version(text.to_owned());
        let parts: Vec<&str> = text.split('.').collect();
        let [major, minor, patch] = parts.as_slice() else {
            return Err(refuse());
        };
        let number = |part: &str| {
            if part.is_empty() || !part.bytes().all(|b| b.is_ascii_digit()) {
                return Err(refuse());
            }
            part.parse::<u16>().map_err(|_| refuse())
        };
        Ok(Version {
            major: number(major)?,
            minor: number(minor)?,
            patch: number(patch)?,
        })
    }

    /// `major.minor.patch.0`, the form the manifest and the version strings use.
    pub fn dotted(self) -> String {
        format!("{}.{}.{}.0", self.major, self.minor, self.patch)
    }

    /// `major,minor,patch,0`, the form `FILEVERSION` and `PRODUCTVERSION` take.
    pub fn commas(self) -> String {
        format!("{},{},{},0", self.major, self.minor, self.patch)
    }
}

/// The manifest's placeholders, each replaced once.
pub const NAME_PLACEHOLDER: &str = "@NAME@";
/// See [`NAME_PLACEHOLDER`].
pub const VERSION_PLACEHOLDER: &str = "@VERSION@";

/// `template` (`windows/resources/sorello.exe.manifest`) with this build's assembly name and version.
pub fn manifest(template: &str, resources: &Resources<'_>) -> Result<String, ResourceError> {
    for placeholder in [NAME_PLACEHOLDER, VERSION_PLACEHOLDER] {
        if template.matches(placeholder).count() != 1 {
            return Err(ResourceError::Template(placeholder));
        }
    }
    Ok(template
        .replace(NAME_PLACEHOLDER, resources.app_user_model_id)
        .replace(VERSION_PLACEHOLDER, &resources.version.dotted()))
}

/// The resource script: the manifest (type 24, id 1), the icon (group id 1) and the version information (id 1),
/// and nothing else. `manifest_path` and `icon_path` are the files `windres` reads.
pub fn script(
    resources: &Resources<'_>,
    manifest_path: &str,
    icon_path: &str,
) -> Result<String, ResourceError> {
    let quoted = |text: &str| {
        if text
            .chars()
            .any(|c| c == '"' || c == '\\' || c.is_control())
        {
            Err(ResourceError::Unwritable(text.to_owned()))
        } else {
            Ok(format!("\"{text}\""))
        }
    };
    let dotted = resources.version.dotted();
    let commas = resources.version.commas();
    let strings = [
        ("CompanyName", quoted("Audeo Labs")?),
        ("FileDescription", quoted(resources.display_name)?),
        ("FileVersion", quoted(&dotted)?),
        ("InternalName", quoted("sorello")?),
        ("OriginalFilename", quoted(resources.executable_name)?),
        ("ProductName", quoted(resources.display_name)?),
        ("ProductVersion", quoted(&dotted)?),
    ];
    let mut out = String::new();
    out.push_str("#pragma code_page(65001)\n");
    out.push_str(&format!("1 24 {}\n", quoted(manifest_path)?));
    out.push_str(&format!("1 ICON {}\n", quoted(icon_path)?));
    out.push_str("1 VERSIONINFO\n");
    out.push_str(&format!("FILEVERSION {commas}\nPRODUCTVERSION {commas}\n"));
    // VOS_NT_WINDOWS32 and VFT_APP.
    out.push_str("FILEOS 0x40004\nFILETYPE 0x1\nBEGIN\n  BLOCK \"StringFileInfo\"\n  BEGIN\n");
    // US English, Unicode: the one translation the strings are in.
    out.push_str("    BLOCK \"040904B0\"\n    BEGIN\n");
    for (key, value) in strings {
        out.push_str(&format!("      VALUE \"{key}\", {value}\n"));
    }
    out.push_str("    END\n  END\n  BLOCK \"VarFileInfo\"\n  BEGIN\n    VALUE \"Translation\", 0x409, 1200\n");
    out.push_str("  END\nEND\n");
    Ok(out)
}
