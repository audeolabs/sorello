//! What the engine reads from an export: the seam between `sorello-model`, which finds and verifies the files, and
//! the engine, which knows what the tensors mean.

use std::fmt;

/// An opened export whose files have been checked against their pin: its model configuration, its vocabulary and
/// its tensors by name. `sorello-model`'s verified export implements it; so do the tests' small fakes.
///
/// The engine reads every tensor it needs once, in [`Model::load`](crate::Model::load), and keeps nothing borrowed
/// from the source afterwards, so the source can be dropped then.
pub trait ExportSource {
    /// The manifest's `config` object (part 1, 1.2), which [`Model::load`](crate::Model::load) checks against the
    /// architecture (part 1, 1.4). `Value::Null` when the manifest has none, which fails that check.
    fn config(&self) -> &serde_json::Value;

    /// The tokenizer's pieces in id order, from `tokenizer/tokenizer.vocab`, parsed as part 1, 3.1 says (UTF-8,
    /// every score finite, scores falling). [`Model::load`](crate::Model::load) checks the rest of 3.1: 1024 pieces,
    /// `<unk>` first, and the same list as the configuration's `/joint/vocabulary`.
    fn vocabulary(&self) -> &[String];

    /// The tensor called `name`, or `None` if the export has none. Its bytes are exactly its shape's elements, in
    /// the dtype's size, little-endian, as the tensor file's header was checked to say (part 1, 2.1).
    fn tensor(&self, name: &str) -> Option<TensorView<'_>>;
}

/// The element types a tensor can have (part 1, 2.1).
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Dtype {
    /// Unsigned bytes: the 1-bit codes.
    U8,
    /// IEEE binary16, little-endian.
    F16,
    /// IEEE binary32, little-endian.
    F32,
    /// Signed 64-bit integers, little-endian: only `num_batches_tracked`, which the engine never reads.
    I64,
}

/// One tensor of an export, borrowed from it.
#[derive(Clone, Copy)]
pub struct TensorView<'a> {
    /// Its element type.
    pub dtype: Dtype,
    /// Its shape, outermost first; empty for a scalar.
    pub shape: &'a [usize],
    /// Its elements, little-endian, row-major. Not necessarily aligned: read them by decoding bytes.
    pub bytes: &'a [u8],
}

impl fmt::Debug for TensorView<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TensorView")
            .field("dtype", &self.dtype)
            .field("shape", &self.shape)
            .field("bytes", &self.bytes.len())
            .finish()
    }
}

/// The export as `sorello-model` opens and verifies it, read through its own accessors: the manifest's `config`, the
/// vocabulary, and each tensor's dtype, shape and bytes, borrowed. This is the source the app loads the model from.
impl ExportSource for sorello_model::Export {
    fn config(&self) -> &serde_json::Value {
        sorello_model::Export::config(self)
    }

    fn vocabulary(&self) -> &[String] {
        sorello_model::Export::vocabulary(self)
    }

    fn tensor(&self, name: &str) -> Option<TensorView<'_>> {
        // A lookup fails only for a name the file does not have.
        let tensor = self.tensors().tensor(name).ok()?;
        Some(TensorView {
            dtype: match tensor.dtype() {
                sorello_model::Dtype::U8 => Dtype::U8,
                sorello_model::Dtype::F16 => Dtype::F16,
                sorello_model::Dtype::F32 => Dtype::F32,
                sorello_model::Dtype::I64 => Dtype::I64,
            },
            shape: tensor.shape(),
            bytes: tensor.bytes(),
        })
    }
}
