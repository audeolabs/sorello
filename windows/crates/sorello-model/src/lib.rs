//! The speech model's files: which model the app wants (the pin), where it is kept (the store), how it gets there
//! (the download) and the proof that what is on disk is what was pinned (opening the export).
//!
//! The crate knows the export as files and bytes: the manifest, the vocabulary, the tensor file's container. What
//! the tensors mean is the engine's.
//!
//! Its callers: setup's download step ([`Download`]: start, state, cancel, start again); the composition at launch
//! ([`ModelStore::is_installed`], [`ModelStore::vocabulary`] for the dictionary); the engine ([`ModelStore::open`],
//! or [`Export::open`] on a plain directory in its tests); and the Windows shell, which implements [`Transport`]
//! over WinHTTP. With the `testkit` feature it also carries the `testkit` module: the download server its own tests use, for
//! other crates' tests and developer tools.
#![forbid(unsafe_code)]

mod address;
mod download;
mod export;
mod files;
mod pin;
mod store;
mod tensors;
#[cfg(feature = "testkit")]
pub mod testkit;
mod transport;

pub use download::{
    Download, DownloadFailure, DownloadSetup, DownloadState, FreeSpace, MakeTransport, SILENCE,
};
pub use export::{Export, FormatError, OpenError, VOCABULARY_SIZE, VocabularyError};
pub use pin::{FORMAT, MANIFEST, Pin, PinError, PinnedFile, TENSOR_FILE, VOCABULARY};
pub use store::ModelStore;
pub use tensors::{Dtype, Tensor, TensorError, TensorFile, TensorFileError};
pub use transport::{Request, Response, Transport};
