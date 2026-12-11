//! What the shared engine's mix format says, and whether the converter can read it.

/// `WAVE_FORMAT_PCM` (mmreg.h).
pub const WAVE_FORMAT_PCM: u16 = 0x0001;
/// `WAVE_FORMAT_IEEE_FLOAT` (mmreg.h).
pub const WAVE_FORMAT_IEEE_FLOAT: u16 = 0x0003;
/// `WAVE_FORMAT_EXTENSIBLE` (mmreg.h).
pub const WAVE_FORMAT_EXTENSIBLE: u16 = 0xFFFE;

/// A GUID as Windows' `GUID` holds it: `Data1`, `Data2`, `Data3`, `Data4`.
pub type GuidFields = (u32, u16, u16, [u8; 8]);

/// `KSDATAFORMAT_SUBTYPE_PCM`, `{00000001-0000-0010-8000-00aa00389b71}` (ksmedia.h).
pub const SUBTYPE_PCM: GuidFields = (
    0x0000_0001,
    0x0000,
    0x0010,
    [0x80, 0x00, 0x00, 0xaa, 0x00, 0x38, 0x9b, 0x71],
);
/// `KSDATAFORMAT_SUBTYPE_IEEE_FLOAT`, `{00000003-0000-0010-8000-00aa00389b71}` (ksmedia.h).
pub const SUBTYPE_IEEE_FLOAT: GuidFields = (
    0x0000_0003,
    0x0000,
    0x0010,
    [0x80, 0x00, 0x00, 0xaa, 0x00, 0x38, 0x9b, 0x71],
);

/// The lowest input rate the converter accepts, in frames per second.
pub const MIN_RATE: u32 = 8_000;
/// The highest input rate the converter accepts, in frames per second.
pub const MAX_RATE: u32 = 384_000;

/// A `WAVEFORMATEX`'s fields, plus `WAVEFORMATEXTENSIBLE`'s when `tag` is [`WAVE_FORMAT_EXTENSIBLE`]. The Win32
/// shell copies them out of the structure `GetMixFormat` returns, then frees it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct WaveFormatFields {
    /// `wFormatTag`.
    pub tag: u16,
    /// `nChannels`.
    pub channels: u16,
    /// `nSamplesPerSec`: frames per second.
    pub samples_per_sec: u32,
    /// `nBlockAlign`: bytes per frame.
    pub block_align: u16,
    /// `wBitsPerSample`: the container size of one sample.
    pub bits_per_sample: u16,
    /// The extensible part, present exactly when the tag is [`WAVE_FORMAT_EXTENSIBLE`] and `cbSize` covers it.
    pub extensible: Option<ExtensibleFields>,
}

/// The part of `WAVEFORMATEXTENSIBLE` the converter reads. The channel mask is not read: every channel is averaged.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct ExtensibleFields {
    /// `Samples.wValidBitsPerSample`: how many of the container's bits carry the sample, from the top.
    pub valid_bits_per_sample: u16,
    /// `SubFormat`.
    pub sub_format: GuidFields,
}

/// How one sample is stored. Integer samples are signed and little-endian, and fill their container from the top,
/// so each is read whole and scaled by its container's range: padding bits below the valid ones do not matter.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum SampleEncoding {
    /// 32-bit IEEE float.
    F32,
    /// 64-bit IEEE float.
    F64,
    /// 16-bit integer.
    I16,
    /// 24-bit integer in 3 bytes.
    I24,
    /// 32-bit integer, which also carries 24-in-32 and 20-in-32.
    I32,
}

impl SampleEncoding {
    /// Bytes one sample occupies.
    pub const fn bytes(self) -> usize {
        match self {
            Self::I16 => 2,
            Self::I24 => 3,
            Self::F32 | Self::I32 => 4,
            Self::F64 => 8,
        }
    }
}

/// Why a mix format cannot be read. A capture whose mix format is refused fails to start.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum FormatError {
    /// The format tag is not PCM, IEEE float or extensible (or extensible without its extension).
    UnsupportedTag(u16),
    /// An extensible format whose sub-format is neither PCM nor IEEE float.
    UnsupportedSubFormat,
    /// The container or valid bit count is not one the converter reads.
    UnsupportedBits {
        /// `wBitsPerSample`.
        container: u16,
        /// `wValidBitsPerSample`, or the container size for a non-extensible format.
        valid: u16,
    },
    /// No channels.
    NoChannels,
    /// The rate is outside [`MIN_RATE`]`..=`[`MAX_RATE`].
    RateOutOfRange(u32),
    /// `block_align` is not `channels` times the container's bytes.
    BlockAlignMismatch,
}

/// A mix format the converter can read. Every value of this type is one it accepts.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct MixFormat {
    rate: u32,
    channels: u16,
    encoding: SampleEncoding,
}

impl MixFormat {
    /// Reads `WAVE_FORMAT_PCM` (16, 24 and 32 bits), `WAVE_FORMAT_IEEE_FLOAT` (32 and 64 bits), and
    /// `WAVE_FORMAT_EXTENSIBLE` whose sub-format is PCM (containers of 16, 24 and 32 bits, with between 1 and that
    /// many valid bits) or IEEE float (32 or 64 bits, all valid). Everything else is refused.
    pub fn from_fields(fields: &WaveFormatFields) -> Result<Self, FormatError> {
        let container = fields.bits_per_sample;
        let (float, valid) = match (fields.tag, fields.extensible) {
            (WAVE_FORMAT_PCM, _) => (false, container),
            (WAVE_FORMAT_IEEE_FLOAT, _) => (true, container),
            (WAVE_FORMAT_EXTENSIBLE, Some(extension)) => {
                let float = if extension.sub_format == SUBTYPE_PCM {
                    false
                } else if extension.sub_format == SUBTYPE_IEEE_FLOAT {
                    true
                } else {
                    return Err(FormatError::UnsupportedSubFormat);
                };
                (float, extension.valid_bits_per_sample)
            }
            (tag, _) => return Err(FormatError::UnsupportedTag(tag)),
        };
        let encoding = match (float, container) {
            (true, 32) if valid == 32 => SampleEncoding::F32,
            (true, 64) if valid == 64 => SampleEncoding::F64,
            (false, 16) if (1..=16).contains(&valid) => SampleEncoding::I16,
            (false, 24) if (1..=24).contains(&valid) => SampleEncoding::I24,
            (false, 32) if (1..=32).contains(&valid) => SampleEncoding::I32,
            _ => return Err(FormatError::UnsupportedBits { container, valid }),
        };
        if fields.channels == 0 {
            return Err(FormatError::NoChannels);
        }
        if !(MIN_RATE..=MAX_RATE).contains(&fields.samples_per_sec) {
            return Err(FormatError::RateOutOfRange(fields.samples_per_sec));
        }
        if usize::from(fields.block_align) != usize::from(fields.channels) * encoding.bytes() {
            return Err(FormatError::BlockAlignMismatch);
        }
        Ok(Self {
            rate: fields.samples_per_sec,
            channels: fields.channels,
            encoding,
        })
    }

    /// Frames per second.
    pub const fn rate(&self) -> u32 {
        self.rate
    }

    /// Channels per frame.
    pub const fn channels(&self) -> u16 {
        self.channels
    }

    /// How each sample is stored.
    pub const fn encoding(&self) -> SampleEncoding {
        self.encoding
    }

    /// Bytes per frame (`block_align`).
    pub const fn frame_bytes(&self) -> usize {
        self.channels as usize * self.encoding.bytes()
    }
}
