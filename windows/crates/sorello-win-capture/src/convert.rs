//! Packets in the mix format in, 16 kHz mono `f32` out.

use std::fmt;

use crate::format::{MixFormat, SampleEncoding};
use crate::resample::Resampler;

/// One packet as `IAudioCaptureClient::GetBuffer` gave it. Its `Debug` shows the packet's size, never its bytes.
#[derive(Clone, Copy, PartialEq)]
pub enum Packet<'a> {
    /// The packet's bytes: a whole number of frames in the mix format.
    Audio(&'a [u8]),
    /// `AUDCLNT_BUFFERFLAGS_SILENT`: this many frames of silence. Whatever the buffer held is never read.
    Silent {
        /// Frames of silence.
        frames: u32,
    },
}

impl fmt::Debug for Packet<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Audio(bytes) => write!(f, "Audio({} bytes)", bytes.len()),
            Self::Silent { frames } => f.debug_struct("Silent").field("frames", frames).finish(),
        }
    }
}

/// Why a packet was refused.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum PacketError {
    /// The byte count is not a whole number of frames. Nothing of the packet was used.
    PartialFrame {
        /// The packet's length in bytes.
        len: usize,
        /// Bytes per frame.
        frame_bytes: usize,
    },
}

/// Decodes packets, averages each frame's channels (as the Mac downmixes), and resamples to 16 kHz. Keeps its state
/// between packets: the output depends only on the frames pushed, never on how they were split into packets. Its
/// `Debug` shows its format, never the audio it holds.
#[derive(Clone)]
pub struct Converter {
    format: MixFormat,
    resampler: Resampler,
    mono: Vec<f32>,
}

impl fmt::Debug for Converter {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Converter")
            .field("format", &self.format)
            .field("resampler", &self.resampler)
            .finish_non_exhaustive()
    }
}

impl Converter {
    /// A converter for one stream in `format`.
    pub fn new(format: MixFormat) -> Self {
        Self {
            format,
            resampler: Resampler::in_range(format.rate()),
            mono: Vec::new(),
        }
    }

    /// The format it reads.
    pub const fn format(&self) -> &MixFormat {
        &self.format
    }

    /// Appends to `out` what this packet adds to the 16 kHz stream.
    pub fn push(&mut self, packet: Packet<'_>, out: &mut Vec<f32>) -> Result<(), PacketError> {
        self.mono.clear();
        match packet {
            Packet::Silent { frames } => self.mono.resize(frames as usize, 0.0),
            Packet::Audio(bytes) => {
                let frame_bytes = self.format.frame_bytes();
                if bytes.len() % frame_bytes != 0 {
                    return Err(PacketError::PartialFrame {
                        len: bytes.len(),
                        frame_bytes,
                    });
                }
                let channels = usize::from(self.format.channels());
                let encoding = self.format.encoding();
                let sample_bytes = encoding.bytes();
                self.mono
                    .extend(bytes.chunks_exact(frame_bytes).map(|frame| {
                        let sum: f64 = frame
                            .chunks_exact(sample_bytes)
                            .map(|sample| decode(encoding, sample))
                            .sum();
                        (sum / channels as f64) as f32
                    }));
            }
        }
        self.resampler.process(&self.mono, out);
        Ok(())
    }

    /// Appends the resampler's tail. After it, everything this converter appended is exactly
    /// `ceil(frames · 16000 / rate)` samples, for all the frames pushed.
    pub fn finish(self, out: &mut Vec<f32>) {
        self.resampler.finish(out);
    }
}

/// One sample as a value in [-1, 1] (floats as they are).
fn decode(encoding: SampleEncoding, bytes: &[u8]) -> f64 {
    match encoding {
        SampleEncoding::F32 => {
            f64::from(f32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
        }
        SampleEncoding::F64 => f64::from_le_bytes([
            bytes[0], bytes[1], bytes[2], bytes[3], bytes[4], bytes[5], bytes[6], bytes[7],
        ]),
        SampleEncoding::I16 => f64::from(i16::from_le_bytes([bytes[0], bytes[1]])) / 32_768.0,
        // The three bytes in the top of an i32, so the sign comes along; then scaled by 2^31.
        SampleEncoding::I24 => {
            f64::from(i32::from_le_bytes([0, bytes[0], bytes[1], bytes[2]])) / 2_147_483_648.0
        }
        SampleEncoding::I32 => {
            f64::from(i32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
                / 2_147_483_648.0
        }
    }
}
