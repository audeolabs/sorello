//! What the contract tests share: scratch directories, pins, small synthetic exports, and a server of the tests' own
//! behind the `Transport` trait. Every byte is invented.
#![allow(dead_code)]

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use sorello_model::{Download, DownloadSetup, DownloadState, FORMAT, ModelStore, Pin};

// ---------------------------------------------------------------------------------------------------------------
// Scratch directories

/// A new empty directory, removed when dropped.
pub struct Scratch(PathBuf);

impl Scratch {
    pub fn new(name: &str) -> Scratch {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!(
            "sorello-model-{name}-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::SeqCst)
        ));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).expect("scratch directory");
        Scratch(path)
    }

    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub fn sha256(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// Deterministic bytes that are not all alike.
pub fn noise(length: usize, seed: u32) -> Vec<u8> {
    let mut state = seed.wrapping_mul(2_654_435_761).wrapping_add(1);
    (0..length)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            (state >> 24) as u8
        })
        .collect()
}

// ---------------------------------------------------------------------------------------------------------------
// Pins, and the server: the crate's testkit (also offered to other crates' tests)

#[allow(unused_imports, reason = "each test file uses part of this")]
pub use sorello_model::testkit::{Behaviour, ENDLESS_CAP, SOURCE, Server, pin_json};

pub fn pin_for(files: &BTreeMap<String, Vec<u8>>) -> Pin {
    sorello_model::testkit::pin_for(files).expect("test pin")
}

/// Writes `files` under `directory`.
pub fn write_files(directory: &Path, files: &BTreeMap<String, Vec<u8>>) {
    for (path, bytes) in files {
        let path = directory.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, bytes).unwrap();
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Tensor files

/// A safetensors file from a header given as text and a data section.
pub fn safetensors_raw(header: &str, data: &[u8]) -> Vec<u8> {
    let mut bytes = (header.len() as u64).to_le_bytes().to_vec();
    bytes.extend_from_slice(header.as_bytes());
    bytes.extend_from_slice(data);
    bytes
}

/// A safetensors file holding `tensors` one after another, with `format` in its metadata.
pub fn safetensors(tensors: &[(&str, &str, &[usize], Vec<u8>)], format: &str) -> Vec<u8> {
    let mut header = serde_json::Map::new();
    header.insert("__metadata__".into(), json!({ "format": format }));
    let mut data = Vec::new();
    for (name, dtype, shape, bytes) in tensors {
        let start = data.len();
        data.extend_from_slice(bytes);
        header.insert(
            (*name).into(),
            json!({ "dtype": dtype, "shape": shape, "data_offsets": [start, data.len()] }),
        );
    }
    safetensors_raw(&Value::Object(header).to_string(), &data)
}

// ---------------------------------------------------------------------------------------------------------------
// Exports

/// The config kea-b's architecture requires (part 1, 1.4), with `vocabulary` as `/joint/vocabulary`.
pub fn config(vocabulary: &[String]) -> Value {
    json!({
        "preprocessor": {
            "sample_rate": 16000, "normalize": "per_feature", "window_size": 0.025, "window_stride": 0.01,
            "window": "hann", "features": 128, "n_fft": 512, "log": true, "frame_splicing": 1, "pad_to": 0,
            "dither": 1e-5, "pad_value": 0.0
        },
        "encoder": {
            "feat_in": 128, "n_layers": 24, "d_model": 1024, "use_bias": false, "subsampling": "dw_striding",
            "subsampling_factor": 8, "subsampling_conv_channels": 256, "causal_downsampling": false,
            "ff_expansion_factor": 4, "self_attention_model": "rel_pos", "n_heads": 8, "att_context_size": [-1, -1],
            "xscaling": false, "untie_biases": true, "conv_kernel_size": 9, "conv_norm_type": "batch_norm",
            "conv_context_size": null, "reduction": null
        },
        "decoder": { "blank_as_pad": true, "vocab_size": 1024, "prednet": { "pred_hidden": 640, "pred_rnn_layers": 2 } },
        "joint": {
            "jointnet": { "joint_hidden": 640, "activation": "relu" }, "num_extra_outputs": 5, "num_classes": 1024,
            "vocabulary": vocabulary
        },
        "decoding": { "strategy": "greedy_batch", "durations": [0, 1, 2, 3, 4], "model_type": "tdt",
                      "greedy": { "max_symbols": 10 } }
    })
}

/// 1024 invented pieces, `<unk>` first.
pub fn pieces() -> Vec<String> {
    std::iter::once("<unk>".to_owned())
        .chain((1..1024).map(|i| format!("\u{2581}w{i}")))
        .collect()
}

/// `tokenizer.vocab` for `pieces`: scores 0, -0, then falling.
pub fn vocab_file(pieces: &[String]) -> Vec<u8> {
    pieces
        .iter()
        .enumerate()
        .map(|(i, piece)| match i {
            0 => format!("{piece}\t0\n"),
            1 => format!("{piece}\t-0\n"),
            _ => format!("{piece}\t-{i}.5\n"),
        })
        .collect::<String>()
        .into_bytes()
}

/// A small export that passes every check, as files, whose parts a test may change before it builds the pin.
pub struct ExportFiles {
    pub tensors: Vec<u8>,
    pub vocab: Vec<u8>,
    pub config: Value,
    pub format: Value,
    /// Extra entries for the manifest's `files`, or replacements.
    pub manifest_files: Option<Value>,
}

impl ExportFiles {
    pub fn valid() -> ExportFiles {
        let pieces = pieces();
        ExportFiles {
            tensors: tiny_tensors(FORMAT),
            vocab: vocab_file(&pieces),
            config: config(&pieces),
            format: json!(FORMAT),
            manifest_files: None,
        }
    }

    /// The export's files, the manifest computed from the others.
    pub fn files(&self) -> BTreeMap<String, Vec<u8>> {
        let mut files = BTreeMap::new();
        files.insert("export.safetensors".to_owned(), self.tensors.clone());
        files.insert("tokenizer/tokenizer.vocab".to_owned(), self.vocab.clone());
        files.insert(
            "tokenizer/tokenizer.model".to_owned(),
            b"an invented model".to_vec(),
        );
        files.insert(
            "tokenizer/vocab.txt".to_owned(),
            b"an\ninvented\nlist\n".to_vec(),
        );
        let listed = self.manifest_files.clone().unwrap_or_else(|| {
            Value::Object(
                files
                    .iter()
                    .map(|(path, bytes)| (path.clone(), json!(sha256(bytes))))
                    .collect(),
            )
        });
        let manifest = json!({
            "format": self.format, "file": "export.safetensors", "files": listed, "config": self.config,
        });
        files.insert(
            "manifest.json".to_owned(),
            serde_json::to_vec_pretty(&manifest).unwrap(),
        );
        files
    }

    /// Writes the export into `directory` and returns the pin that matches it.
    pub fn write(&self, directory: &Path) -> Pin {
        let files = self.files();
        write_files(directory, &files);
        pin_for(&files)
    }
}

/// Four tensors, one of each dtype, at 4-aligned offsets.
pub fn tiny_tensors(format: &str) -> Vec<u8> {
    let floats: Vec<u8> = [1.5f32, -2.0, 0.25]
        .iter()
        .flat_map(|f| f.to_le_bytes())
        .collect();
    let halves: Vec<u8> = [0x3c00u16, 0xc000, 0x0001, 0x7bff]
        .iter()
        .flat_map(|h| h.to_le_bytes())
        .collect();
    safetensors(
        &[
            ("front.window", "F32", &[3], floats),
            ("layer.codes", "U8", &[2, 2], vec![0b1001, 0xff, 0x00, 0x80]),
            ("layer.norm", "F16", &[4], halves),
            ("layer.counter", "I64", &[], (-7i64).to_le_bytes().to_vec()),
        ],
        format,
    )
}

// ---------------------------------------------------------------------------------------------------------------
// A download wired to a server

pub struct Harness {
    pub store: Arc<ModelStore>,
    pub download: Download,
    pub states: mpsc::Receiver<DownloadState>,
    pub server: Server,
}

/// A download of `files` (pinned as they are) from `server` into a store under `root`, with a silence limit of
/// `silence` and `free` bytes free.
pub fn harness(
    root: &Path,
    files: &BTreeMap<String, Vec<u8>>,
    server: Server,
    silence: Duration,
    free: Option<u64>,
) -> Harness {
    let store = Arc::new(ModelStore::new(root, pin_for(files)));
    let (sender, states) = mpsc::channel();
    let sender = Mutex::new(sender);
    let download = Download::new(
        store.clone(),
        DownloadSetup {
            app_version: "0.0.1".to_owned(),
            transport: server.factory(),
            free_space: Box::new(move |_| free),
            on_change: Box::new(move |state| {
                let _ = sender.lock().unwrap().send(state);
            }),
            silence,
        },
    );
    Harness {
        store,
        download,
        states,
        server,
    }
}

/// A model of five invented files, the tensor file large enough to arrive in many pieces.
pub fn model_files() -> BTreeMap<String, Vec<u8>> {
    let mut files = BTreeMap::new();
    files.insert(
        "manifest.json".to_owned(),
        b"{\"an\": \"invented manifest\"}".to_vec(),
    );
    files.insert("export.safetensors".to_owned(), noise(300_000, 1));
    files.insert("tokenizer/tokenizer.model".to_owned(), noise(5_000, 2));
    files.insert("tokenizer/tokenizer.vocab".to_owned(), noise(3_000, 3));
    files.insert("tokenizer/vocab.txt".to_owned(), noise(1_000, 4));
    files
}
