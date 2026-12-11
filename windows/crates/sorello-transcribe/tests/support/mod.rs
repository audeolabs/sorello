//! What the tool's tests share: running the built executable, a temporary directory, WAV files made from invented
//! values, and the model and golden data from the environment (skipped loudly when absent).
#![allow(dead_code)]

use std::ffi::OsStr;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};

/// What one run of the tool gave.
pub struct Run {
    /// The exit code; `None` if a signal ended it.
    pub code: Option<i32>,
    /// Standard output, as text.
    pub stdout: String,
    /// Standard error, as text.
    pub stderr: String,
}

/// Runs the tool with `arguments` and waits for it.
pub fn run<I, S>(arguments: I) -> Run
where
    I: IntoIterator<Item = S>,
    S: AsRef<OsStr>,
{
    let Output {
        status,
        stdout,
        stderr,
    } = Command::new(env!("CARGO_BIN_EXE_sorello-transcribe"))
        .args(arguments)
        .output()
        .unwrap_or_else(|error| panic!("the tool did not start: {error}"));
    Run {
        code: status.code(),
        stdout: String::from_utf8(stdout).unwrap_or_else(|_| panic!("stdout is not UTF-8")),
        stderr: String::from_utf8(stderr).unwrap_or_else(|_| panic!("stderr is not UTF-8")),
    }
}

/// A directory of the test's own, removed when dropped.
pub struct Scratch {
    pub path: PathBuf,
}

impl Scratch {
    /// A new, empty directory whose name holds `test`.
    pub fn new(test: &str) -> Scratch {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!(
            "sorello-transcribe-test-{}-{}-{test}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path)
            .unwrap_or_else(|error| panic!("cannot make {}: {error}", path.display()));
        Scratch { path }
    }

    /// Writes `bytes` to `name` in the directory and returns its path.
    pub fn file(&self, name: &str, bytes: &[u8]) -> PathBuf {
        let path = self.path.join(name);
        fs::write(&path, bytes)
            .unwrap_or_else(|error| panic!("cannot write {}: {error}", path.display()));
        path
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

/// WAVE_FORMAT_PCM.
pub const PCM: u16 = 1;
/// WAVE_FORMAT_IEEE_FLOAT.
pub const FLOAT: u16 = 3;

/// How a WAV file states its format.
#[derive(Clone, Copy)]
pub struct Format {
    /// `PCM` or `FLOAT` (or anything else, to be refused).
    pub encoding: u16,
    /// Channels.
    pub channels: u16,
    /// Samples per second.
    pub rate: u32,
    /// Bits per sample.
    pub bits: u16,
    /// Written as WAVE_FORMAT_EXTENSIBLE, with `encoding` as its subformat.
    pub extensible: bool,
}

impl Format {
    /// 16 kHz mono 32-bit float.
    pub const FLOAT32: Format = Format {
        encoding: FLOAT,
        channels: 1,
        rate: 16_000,
        bits: 32,
        extensible: false,
    };
    /// 16 kHz mono 16-bit PCM.
    pub const PCM16: Format = Format {
        encoding: PCM,
        channels: 1,
        rate: 16_000,
        bits: 16,
        extensible: false,
    };
}

/// A WAV file of `format` whose data chunk holds `data`, with an unrelated chunk before the format chunk, as some
/// writers put one there.
pub fn wav(format: Format, data: &[u8]) -> Vec<u8> {
    let block = format.channels * (format.bits / 8);
    let mut fmt = Vec::new();
    fmt.extend(
        (if format.extensible {
            0xfffe
        } else {
            format.encoding
        })
        .to_le_bytes(),
    );
    fmt.extend(format.channels.to_le_bytes());
    fmt.extend(format.rate.to_le_bytes());
    fmt.extend((format.rate * u32::from(block)).to_le_bytes());
    fmt.extend(block.to_le_bytes());
    fmt.extend(format.bits.to_le_bytes());
    if format.extensible {
        fmt.extend(22u16.to_le_bytes());
        fmt.extend(format.bits.to_le_bytes());
        fmt.extend(4u32.to_le_bytes());
        // KSDATAFORMAT_SUBTYPE_PCM / _IEEE_FLOAT: the encoding, then the fixed GUID tail.
        fmt.extend(u32::from(format.encoding).to_le_bytes());
        fmt.extend([
            0x00, 0x00, 0x10, 0x00, 0x80, 0x00, 0x00, 0xaa, 0x00, 0x38, 0x9b, 0x71,
        ]);
    }
    let mut body = b"WAVE".to_vec();
    chunk(&mut body, b"LIST", b"INFOjunk");
    chunk(&mut body, b"fmt ", &fmt);
    chunk(&mut body, b"data", data);
    let mut file = b"RIFF".to_vec();
    file.extend((body.len() as u32).to_le_bytes());
    file.extend(body);
    file
}

fn chunk(into: &mut Vec<u8>, id: &[u8; 4], body: &[u8]) {
    into.extend(id);
    into.extend((body.len() as u32).to_le_bytes());
    into.extend(body);
    if body.len() % 2 == 1 {
        into.push(0);
    }
}

/// `samples` as 32-bit float data.
pub fn float_data(samples: &[f32]) -> Vec<u8> {
    samples.iter().flat_map(|s| s.to_le_bytes()).collect()
}

/// `samples` as 16-bit PCM data.
pub fn pcm_data(samples: &[i16]) -> Vec<u8> {
    samples.iter().flat_map(|s| s.to_le_bytes()).collect()
}

/// Half a second of an invented tone, as 16-bit values.
pub fn tone() -> Vec<i16> {
    (0..8000)
        .map(|n| ((n as f32 * 0.07).sin() * 6000.0) as i16)
        .collect()
}

/// A directory named by `variable`, or `None` after saying loudly that `test` is skipped. With
/// `SORELLO_REQUIRE_GOLDEN` set, a missing variable fails the test instead, as in the engine's tests.
fn directory(variable: &str, test: &str) -> Option<PathBuf> {
    match std::env::var_os(variable) {
        Some(directory) => Some(PathBuf::from(directory)),
        None if std::env::var_os("SORELLO_REQUIRE_GOLDEN").is_some() => {
            panic!("{test}: SORELLO_REQUIRE_GOLDEN is set but {variable} is not")
        }
        None => {
            // Straight to the stderr handle: the harness hides `eprintln!` of a passing test.
            let _ = writeln!(std::io::stderr(), "SKIPPED {test}: {variable} is not set");
            None
        }
    }
}

/// The model (`SORELLO_MODEL_DIR`) and the golden data (`SORELLO_GOLDEN_DIR`), or `None` after saying so.
pub fn model_and_golden(test: &str) -> Option<(PathBuf, Golden)> {
    let model = directory("SORELLO_MODEL_DIR", test)?;
    let golden = directory("SORELLO_GOLDEN_DIR", test)?;
    Some((model, Golden { root: golden }))
}

/// The golden data (its `README.md` describes the layout).
pub struct Golden {
    root: PathBuf,
}

impl Golden {
    /// Every clip's name, in the audio manifest's order.
    pub fn clips(&self) -> Vec<String> {
        self.json(&self.root.join("audio/manifest.json"))["clips"]
            .as_array()
            .unwrap_or_else(|| panic!("the audio manifest has no clips"))
            .iter()
            .map(|clip| {
                clip["name"]
                    .as_str()
                    .unwrap_or_else(|| panic!("a clip has no name"))
                    .to_owned()
            })
            .collect()
    }

    /// A clip's WAV file.
    pub fn wav(&self, clip: &str) -> PathBuf {
        self.root.join("audio").join(format!("{clip}.wav"))
    }

    /// A clip's samples (its WAV is mono 16 kHz 32-bit float, data chunk last).
    pub fn samples(&self, clip: &str) -> Vec<f32> {
        let bytes = fs::read(self.wav(clip)).unwrap_or_else(|error| panic!("{clip}: {error}"));
        let at = bytes
            .windows(4)
            .position(|window| window == b"data")
            .unwrap_or_else(|| panic!("{clip}: no data chunk"));
        let (samples, _) = bytes[at + 8..].as_chunks::<4>();
        samples.iter().map(|b| f32::from_le_bytes(*b)).collect()
    }

    /// The reference engine's index for `clip` at `precision` (`i8x1` or `i8x2`).
    pub fn index(&self, precision: &str, clip: &str) -> serde_json::Value {
        self.json(
            &self
                .root
                .join("oracle-a")
                .join(precision)
                .join("clips")
                .join(clip)
                .join("index.json"),
        )
    }

    /// The text a dictation of `clip` gives at `precision`: the reference engine's text before its tidy (ruling E3).
    pub fn text(&self, precision: &str, clip: &str) -> String {
        self.index(precision, clip)["chunked_text_before_tidy"]
            .as_str()
            .unwrap_or_else(|| panic!("{clip}: no chunked_text_before_tidy"))
            .to_owned()
    }

    fn json(&self, path: &Path) -> serde_json::Value {
        let bytes = fs::read(path).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
        serde_json::from_slice(&bytes).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
    }
}
