//! What can go wrong, as values. No error carries audio, text or a path: only which rule failed.

use std::fmt;

use sorello_chunk::WordsError;
use sorello_kernels::ShapeError;
use sorello_kernels::binary::QuantiseError;

/// Why a recognition produced nothing.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum RecogniseError {
    /// The [`Cancel`](crate::Cancel) flag was set; whatever had been computed is discarded (ruling E11).
    Cancelled,
    /// The recognition failed; the dictation fails with it.
    Failed(Failure),
}

/// Why a recognition failed, other than being cancelled.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Failure {
    /// A sample is NaN or infinite (part 1, 6.1 step 1, and 4.7), or the samples are so large that the features
    /// computed from them are not finite (from about 3e18; ruling E25). No capture produces such samples.
    NonFiniteAudio,
    /// Fewer than 160 samples were given to [`Model::features`](crate::Model::features), which makes no frame
    /// (part 1, 4.7). [`Model::recognise`](crate::Model::recognise) pads short audio, so it never reports this.
    AudioTooShort,
    /// More than [`MAX_CHUNK_SAMPLES`](crate::MAX_CHUNK_SAMPLES) samples in one call (ruling E5).
    AudioTooLong,
    /// A value reaching a 1-bit projection is NaN or infinite (part 2, 1.2).
    NonFiniteActivation,
    /// The encoder's output holds a NaN or an infinity (part 2, 1.2 and 3.4).
    NonFiniteEncoderOutput,
    /// The decoder's tokens could not become words (`sorello_chunk::words`; part 1, 6.3).
    Words(WordsError),
    /// A kernel was given sizes that do not fit: a broken invariant of the engine itself, never expected.
    Internal(ShapeError),
    /// The recogniser panicked on this stream's chunk (ruling E21): a bug, never expected. Only an
    /// [`Engine`](crate::Engine)'s stream reports it; [`Model::recognise`](crate::Model::recognise) never does.
    RecogniserPanicked,
}

impl From<Failure> for RecogniseError {
    fn from(failure: Failure) -> RecogniseError {
        RecogniseError::Failed(failure)
    }
}

impl From<ShapeError> for Failure {
    fn from(error: ShapeError) -> Failure {
        Failure::Internal(error)
    }
}

impl From<QuantiseError> for Failure {
    fn from(error: QuantiseError) -> Failure {
        match error {
            QuantiseError::NonFinite => Failure::NonFiniteActivation,
            QuantiseError::Shape(error) => Failure::Internal(error),
        }
    }
}

impl fmt::Display for RecogniseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RecogniseError::Cancelled => f.write_str("the recognition was cancelled"),
            RecogniseError::Failed(failure) => failure.fmt(f),
        }
    }
}

impl std::error::Error for RecogniseError {}

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Failure::NonFiniteAudio => f.write_str(
                "a sample is not finite, or the samples are so large that their features are not",
            ),
            Failure::AudioTooShort => f.write_str("the audio is shorter than one 10 ms frame"),
            Failure::AudioTooLong => f.write_str("the audio is longer than 15 s"),
            Failure::NonFiniteActivation => f.write_str("encoder: non-finite activation"),
            Failure::NonFiniteEncoderOutput => f.write_str("encoder produced non-finite output"),
            Failure::Words(error) => error.fmt(f),
            Failure::Internal(error) => write!(f, "internal error: {error}"),
            Failure::RecogniserPanicked => f.write_str("the recogniser panicked"),
        }
    }
}

impl std::error::Error for Failure {}

/// Why [`Model::load`](crate::Model::load) refused an export. The export's files are already verified against
/// their pin by then, so any of these means the pinned model is not the one this engine is built for.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum LoadError {
    /// A configuration value is missing or differs from the architecture (part 1, 1.4). `pointer` is the JSON
    /// pointer that failed.
    Config {
        /// The JSON pointer that is missing or differs, such as `/encoder/n_layers`.
        pointer: &'static str,
    },
    /// The vocabulary is not 1024 pieces with `<unk>` first, or differs from the configuration's
    /// `/joint/vocabulary` (part 1, 3.1).
    Vocabulary,
    /// A tensor is missing or is not what the architecture needs (part 1, 2.3 and 2.4; part 3, 2.1).
    Tensor {
        /// The tensor's name in the export.
        name: String,
        /// What is wrong with it.
        problem: TensorProblem,
    },
}

/// What is wrong with a tensor ([`LoadError::Tensor`]).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TensorProblem {
    /// The export has no tensor of that name.
    Missing,
    /// Its dtype is not one the engine reads there (part 1, 2.3: floats F16 or F32, scales F32, codes U8).
    Dtype,
    /// Its shape is not the architecture's, or its bytes do not match its shape.
    Shape,
    /// It must not exist: a bias beside a 1-bit projection's codes (part 1, 2.4).
    Unexpected,
    /// The decoder's blank embedding row is not all zero (part 3, 2.1).
    BlankRowNotZero,
}

impl fmt::Display for LoadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LoadError::Config { pointer } => {
                write!(f, "the model's configuration differs at {pointer}")
            }
            LoadError::Vocabulary => f.write_str("the model's vocabulary is not the one expected"),
            LoadError::Tensor { name, problem } => write!(f, "tensor {name}: {problem:?}"),
        }
    }
}

impl std::error::Error for LoadError {}

/// Why preparing the engine failed. One-to-one with the session's `EngineFailure`; the composition maps it.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum PrepareFailure {
    /// No model is on this computer. Preparing again looks again, so the engine becomes ready without a relaunch
    /// once a download has put the model in place.
    ModelMissing,
    /// A model file does not match its pin.
    ModelCorrupt,
    /// The model is there and matches its pin, but could not be loaded ([`LoadError`]).
    LoadFailed,
    /// The model loaded, but the recogniser panicked on a chunk and the engine dropped it (rulings E21, E27). Only
    /// the engine reports it; a loader has no reason to. Preparing again loads the model afresh.
    RecogniserPanicked,
}

/// Why a [`Stream`](crate::Stream) produced no text. One-to-one with the session's `SpeechFailure`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TranscribeError {
    /// The preparation this stream waited for failed, so nothing could be transcribed.
    Unavailable(PrepareFailure),
    /// The stream was dropped before its text was delivered.
    Cancelled,
    /// A chunk failed, and with it the dictation.
    Failed(Failure),
}

impl fmt::Display for TranscribeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            TranscribeError::Unavailable(failure) => {
                write!(f, "the engine is not available: {failure:?}")
            }
            TranscribeError::Cancelled => f.write_str("the dictation was cancelled"),
            TranscribeError::Failed(failure) => failure.fmt(f),
        }
    }
}

impl std::error::Error for TranscribeError {}
