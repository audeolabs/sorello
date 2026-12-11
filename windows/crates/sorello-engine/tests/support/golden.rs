//! Reading the golden data (`SORELLO_GOLDEN_DIR`; ruling E15). The layout is in `docs/engine/README.md`:
//! every set of tensors is a directory with an `index.json` whose `tensors` list gives each tensor's `name`,
//! `file`, `dtype` and `shape` (row-major, little-endian, no header).

use std::fs;
use std::path::{Path, PathBuf};

use sorello_engine::Precision;

use super::golden_dir;

/// The golden-data directory.
pub struct Golden {
    root: PathBuf,
}

impl Golden {
    /// The directory from `SORELLO_GOLDEN_DIR`, or `None` after saying loudly that `test` is skipped.
    pub fn open(test: &str) -> Option<Golden> {
        Some(Golden {
            root: golden_dir(test)?,
        })
    }

    /// The reference engine's run at `precision`: `oracle-a/i8x1` or `oracle-a/i8x2` (canonical; tier `avx2`).
    pub fn run(&self, precision: Precision) -> PathBuf {
        let name = match precision {
            Precision::I8x1 => "i8x1",
            Precision::I8x2 => "i8x2",
        };
        self.root.join("oracle-a").join(name)
    }

    /// The names of the clips in the run at `precision`, sorted.
    pub fn clips(&self, precision: Precision) -> Vec<String> {
        let directory = self.run(precision).join("clips");
        let mut names: Vec<String> = fs::read_dir(&directory)
            .unwrap_or_else(|error| panic!("cannot list {}: {error}", directory.display()))
            .filter_map(|entry| entry.ok())
            .filter(|entry| entry.path().join("index.json").is_file())
            .filter_map(|entry| entry.file_name().into_string().ok())
            .collect();
        names.sort();
        names
    }

    /// A whole-clip run: `clips/<clip>`. At `I8x1` it has only the encoder output, the decoder's values and the
    /// tokens; at `I8x2` every stage (less what its index lists as `trimmed`).
    pub fn clip(&self, precision: Precision, clip: &str) -> Set {
        Set::open(&self.run(precision).join("clips").join(clip))
    }

    /// One 15 s window of a clip's dictation path: `clips/<clip>/chunk<index>` (`samples_in`, `features`,
    /// `encoder_out`, the decoder's values). The clip's index lists the windows under `chunks`.
    pub fn chunk(&self, precision: Precision, clip: &str, index: usize) -> Set {
        Set::open(
            &self
                .run(precision)
                .join("clips")
                .join(clip)
                .join(format!("chunk{index}")),
        )
    }

    /// The biased decode of clip `bias_names` (part 3, 13C): its index lists the dictionary's `entries`, the
    /// `phrases` given to the graph, and the result.
    pub fn biased(&self) -> Set {
        Set::open(&self.run(Precision::I8x2).join("clips/bias_names/biased"))
    }

    /// The load-time tables: `dft_basis`, `pos_div`, `pos_emb_188`, `bn_fold.w`, `bn_fold.b` (layer 0),
    /// `logf_sweep.in` and `.out`, and the punctuation set in the index.
    pub fn tables(&self) -> Set {
        Set::open(&self.run(Precision::I8x2).join("model"))
    }

    /// The decoder alone on synthetic encoder frames `synth(frames, seed)` (part 3, 10.6 and 13A): `enc`, `proj`,
    /// `trace`, `trace.logits`, `pred`, `h0`, `c0`, `h1`, `c1`, `emitted`. The sets are 13.1, 40.2, 40.7, 40.23 and
    /// 188.3.
    pub fn decoder_synth(&self, frames: usize, seed: u64) -> Set {
        Set::open(
            &self
                .run(Precision::I8x2)
                .join("decoder_synth")
                .join(format!("{frames}.{seed}")),
        )
    }

    /// The tokenizer vectors' index (part 1, section 9).
    pub fn tokenizer(&self) -> Set {
        Set::open(&self.run(Precision::I8x2).join("tokenizer"))
    }

    /// The samples of clip `clip`'s WAV file (`audio/<clip>.wav`: mono, 16 kHz, 32-bit IEEE float), exactly as
    /// stored.
    pub fn audio(&self, clip: &str) -> Vec<f32> {
        read_wav(&self.root.join("audio").join(format!("{clip}.wav")))
    }
}

/// One directory of tensors and its index.
pub struct Set {
    dir: PathBuf,
    index: serde_json::Value,
}

/// A tensor read from a [`Set`].
#[derive(Debug)]
pub struct Tensor<T> {
    /// Its name in the index.
    pub name: String,
    /// Its shape, outermost first.
    pub shape: Vec<usize>,
    /// Its values, row-major.
    pub data: Vec<T>,
}

impl<T> Tensor<T> {
    /// Row `r` of a tensor of two or more dimensions: the values under its first index.
    pub fn row(&self, r: usize) -> &[T] {
        let width: usize = self.shape.iter().skip(1).product();
        &self.data[r * width..(r + 1) * width]
    }

    /// The number of rows: its first dimension.
    pub fn rows(&self) -> usize {
        self.shape.first().copied().unwrap_or(1)
    }
}

impl Set {
    /// The set in `dir`.
    fn open(dir: &Path) -> Set {
        let path = dir.join("index.json");
        let text = fs::read_to_string(&path)
            .unwrap_or_else(|error| panic!("cannot read {}: {error}", path.display()));
        let index = serde_json::from_str(&text)
            .unwrap_or_else(|error| panic!("{} is not JSON: {error}", path.display()));
        Set {
            dir: dir.to_path_buf(),
            index,
        }
    }

    /// The whole index, for its other keys (`F`, `T`, `n`, `tokens`, `words`, `chunks`, `chunked_text_before_tidy`,
    /// ...).
    pub fn index(&self) -> &serde_json::Value {
        &self.index
    }

    /// Whether the set holds tensor `name` (a trimmed one is absent).
    pub fn has(&self, name: &str) -> bool {
        self.entry(name).is_some()
    }

    /// The index entry of tensor `name`.
    fn entry(&self, name: &str) -> Option<&serde_json::Value> {
        self.index["tensors"]
            .as_array()?
            .iter()
            .find(|entry| entry["name"] == name)
    }

    /// Reads tensor `name`, which must have `dtype`, as raw bytes and its shape.
    fn raw(&self, name: &str, dtype: &str, size: usize) -> (Vec<usize>, Vec<u8>) {
        let entry = self
            .entry(name)
            .unwrap_or_else(|| panic!("{}: no tensor {name}", self.dir.display()));
        assert_eq!(entry["dtype"], dtype, "{name}: dtype");
        let shape: Vec<usize> = entry["shape"]
            .as_array()
            .unwrap_or_else(|| panic!("{name}: no shape"))
            .iter()
            .map(|n| n.as_u64().unwrap_or_else(|| panic!("{name}: bad shape")) as usize)
            .collect();
        let file = entry["file"]
            .as_str()
            .unwrap_or_else(|| panic!("{name}: no file"));
        let bytes = fs::read(self.dir.join(file))
            .unwrap_or_else(|error| panic!("cannot read {name}: {error}"));
        let count: usize = shape.iter().product();
        assert_eq!(bytes.len(), count * size, "{name}: size against shape");
        (shape, bytes)
    }

    /// Tensor `name` of dtype `f32`.
    pub fn f32(&self, name: &str) -> Tensor<f32> {
        let (shape, bytes) = self.raw(name, "f32", 4);
        let data = bytes
            .as_chunks::<4>()
            .0
            .iter()
            .map(|b| f32::from_le_bytes(*b))
            .collect();
        Tensor {
            name: name.to_owned(),
            shape,
            data,
        }
    }

    /// Tensor `name` of dtype `f64`.
    pub fn f64(&self, name: &str) -> Tensor<f64> {
        let (shape, bytes) = self.raw(name, "f64", 8);
        let data = bytes
            .as_chunks::<8>()
            .0
            .iter()
            .map(|b| f64::from_le_bytes(*b))
            .collect();
        Tensor {
            name: name.to_owned(),
            shape,
            data,
        }
    }

    /// Tensor `name` of dtype `i32`.
    pub fn i32(&self, name: &str) -> Tensor<i32> {
        let (shape, bytes) = self.raw(name, "i32", 4);
        let data = bytes
            .as_chunks::<4>()
            .0
            .iter()
            .map(|b| i32::from_le_bytes(*b))
            .collect();
        Tensor {
            name: name.to_owned(),
            shape,
            data,
        }
    }

    /// Tensor `name` of dtype `u32`.
    pub fn u32(&self, name: &str) -> Tensor<u32> {
        let (shape, bytes) = self.raw(name, "u32", 4);
        let data = bytes
            .as_chunks::<4>()
            .0
            .iter()
            .map(|b| u32::from_le_bytes(*b))
            .collect();
        Tensor {
            name: name.to_owned(),
            shape,
            data,
        }
    }

    /// Tensor `name` of dtype `i8`.
    pub fn i8(&self, name: &str) -> Tensor<i8> {
        let (shape, bytes) = self.raw(name, "i8", 1);
        let data = bytes.iter().map(|&b| b as i8).collect();
        Tensor {
            name: name.to_owned(),
            shape,
            data,
        }
    }
}

/// The samples of a mono, 16 kHz, 32-bit IEEE float WAV file (format 3, or the extensible format with the float
/// subtype).
fn read_wav(path: &Path) -> Vec<f32> {
    let bytes =
        fs::read(path).unwrap_or_else(|error| panic!("cannot read {}: {error}", path.display()));
    assert!(
        bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WAVE",
        "{}: not a WAV file",
        path.display()
    );
    let word =
        |at: usize| u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]]);
    let half = |at: usize| u16::from_le_bytes([bytes[at], bytes[at + 1]]);
    let mut at = 12;
    let mut format_seen = false;
    while at + 8 <= bytes.len() {
        let (id, size) = (&bytes[at..at + 4], word(at + 4) as usize);
        let body = at + 8;
        if id == b"fmt " {
            let tag = half(body);
            assert!(
                tag == 3 || tag == 0xfffe,
                "{}: not IEEE float",
                path.display()
            );
            assert_eq!(half(body + 2), 1, "{}: not mono", path.display());
            assert_eq!(word(body + 4), 16_000, "{}: not 16 kHz", path.display());
            assert_eq!(half(body + 14), 32, "{}: not 32-bit", path.display());
            format_seen = true;
        } else if id == b"data" {
            assert!(format_seen, "{}: data before format", path.display());
            return bytes[body..body + size]
                .as_chunks::<4>()
                .0
                .iter()
                .map(|b| f32::from_le_bytes(*b))
                .collect();
        }
        at = body + size + (size & 1);
    }
    panic!("{}: no data", path.display())
}
