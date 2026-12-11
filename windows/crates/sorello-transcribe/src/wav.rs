//! Reading the samples of a WAV file in one of the two formats the tool takes: 16 kHz mono, 32-bit IEEE float or
//! 16-bit PCM, plain or as WAVE_FORMAT_EXTENSIBLE. Anything else is refused with the reason, never converted: the
//! tool checks the engine, so what goes in must be exactly what the file holds.

use std::fmt;

/// The rate the engine takes.
pub(crate) const SAMPLE_RATE: u32 = 16_000;

const PCM: u16 = 1;
const FLOAT: u16 = 3;
const EXTENSIBLE: u16 = 0xfffe;
/// What follows the format tag in every subformat GUID that stands for one (`KSDATAFORMAT_SUBTYPE_PCM`,
/// `_IEEE_FLOAT`, ...): the tag is the GUID's first field, and the rest is fixed.
const TAG_GUID_TAIL: [u8; 14] = [
    0x00, 0x00, 0x00, 0x00, 0x10, 0x00, 0x80, 0x00, 0x00, 0xaa, 0x00, 0x38, 0x9b, 0x71,
];

/// Why a file's samples cannot be used.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Refusal {
    /// It does not start as a RIFF WAVE file.
    NotWav,
    /// A chunk's stated size runs past the end of the file.
    Cut,
    /// The format chunk is too short for the kind of format it states.
    ShortFormat,
    /// The data chunk comes before any format chunk, or there is no format chunk.
    NoFormat,
    /// There is no data chunk.
    NoData,
    /// A format other than the two the tool takes.
    Format {
        /// The encoding: the format tag, or for an extensible file its subformat's.
        encoding: u16,
        /// Channels.
        channels: u16,
        /// Samples per second.
        rate: u32,
        /// Bits per sample.
        bits: u16,
    },
    /// The data's length is not a whole number of samples.
    PartialSample,
    /// A float sample is a NaN or an infinity.
    NotFinite,
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Refusal::NotWav => f.write_str("is not a WAV file"),
            Refusal::Cut => f.write_str("is cut short: a chunk runs past the end of the file"),
            Refusal::ShortFormat => f.write_str("has a format chunk too short for its kind"),
            Refusal::NoFormat => f.write_str("has no format chunk before its data"),
            Refusal::NoData => f.write_str("has no data chunk"),
            Refusal::Format {
                encoding,
                channels,
                rate,
                bits,
            } => {
                let encoding = match encoding {
                    PCM => "PCM".to_owned(),
                    FLOAT => "float".to_owned(),
                    other => format!("encoding {other:#06x}"),
                };
                write!(
                    f,
                    "is {rate} Hz, {channels} channel(s), {bits}-bit {encoding}; the tool takes 16 kHz mono, \
                     32-bit float or 16-bit PCM"
                )
            }
            Refusal::PartialSample => f.write_str("ends with part of a sample"),
            Refusal::NotFinite => f.write_str("holds a sample that is not a finite number"),
        }
    }
}

/// The samples `bytes` hold, as the engine takes them: float as they are, 16-bit PCM as `value / 32768` (exact,
/// and the capture adapter's rule). Chunks other than `fmt ` and `data` are skipped; the first data chunk is read.
pub(crate) fn samples(bytes: &[u8]) -> Result<Vec<f32>, Refusal> {
    if bytes.len() < 12 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return Err(Refusal::NotWav);
    }
    let mut format = None;
    let mut rest = &bytes[12..];
    while !rest.is_empty() {
        let (header, after) = rest.split_at_checked(8).ok_or(Refusal::Cut)?;
        let size = usize::try_from(u32::from_le_bytes([
            header[4], header[5], header[6], header[7],
        ]))
        .map_err(|_| Refusal::Cut)?;
        let body = after.get(..size).ok_or(Refusal::Cut)?;
        match &header[..4] {
            b"fmt " => format = Some(read_format(body)?),
            b"data" => return decode(format.ok_or(Refusal::NoFormat)?, body),
            _ => {}
        }
        // A chunk of odd size is followed by a pad byte; a file may end without it.
        rest = after.get(size + (size & 1)..).unwrap_or_default();
    }
    Err(if format.is_some() {
        Refusal::NoData
    } else {
        Refusal::NoFormat
    })
}

/// The two formats the tool takes.
#[derive(Clone, Copy)]
enum Encoding {
    Float32,
    Pcm16,
}

fn read_format(body: &[u8]) -> Result<Encoding, Refusal> {
    let half = |at: usize| {
        body.get(at..at + 2)
            .map(|b| u16::from_le_bytes([b[0], b[1]]))
    };
    let word = |at: usize| {
        body.get(at..at + 4)
            .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    };
    let (Some(tag), Some(channels), Some(rate), Some(bits)) = (half(0), half(2), word(4), half(14))
    else {
        return Err(Refusal::ShortFormat);
    };
    // An extensible format's encoding is its subformat GUID, at 24, when that GUID stands for a format tag; any other
    // subformat is refused as the extensible tag itself.
    let encoding = if tag == EXTENSIBLE {
        let guid = body.get(24..40).ok_or(Refusal::ShortFormat)?;
        if guid[2..] == TAG_GUID_TAIL {
            u16::from_le_bytes([guid[0], guid[1]])
        } else {
            EXTENSIBLE
        }
    } else {
        tag
    };
    match (encoding, channels, rate, bits) {
        (FLOAT, 1, SAMPLE_RATE, 32) => Ok(Encoding::Float32),
        (PCM, 1, SAMPLE_RATE, 16) => Ok(Encoding::Pcm16),
        _ => Err(Refusal::Format {
            encoding,
            channels,
            rate,
            bits,
        }),
    }
}

fn decode(encoding: Encoding, data: &[u8]) -> Result<Vec<f32>, Refusal> {
    match encoding {
        Encoding::Float32 => {
            let (samples, []) = data.as_chunks::<4>() else {
                return Err(Refusal::PartialSample);
            };
            let samples: Vec<f32> = samples.iter().map(|b| f32::from_le_bytes(*b)).collect();
            if samples.iter().all(|sample| sample.is_finite()) {
                Ok(samples)
            } else {
                Err(Refusal::NotFinite)
            }
        }
        Encoding::Pcm16 => {
            let (samples, []) = data.as_chunks::<2>() else {
                return Err(Refusal::PartialSample);
            };
            Ok(samples
                .iter()
                .map(|b| f32::from(i16::from_le_bytes(*b)) / 32_768.0)
                .collect())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::samples;

    /// A 16 kHz mono 16-bit PCM file holding `values`.
    fn pcm16(values: &[i16]) -> Vec<u8> {
        let data: Vec<u8> = values
            .iter()
            .flat_map(|value| value.to_le_bytes())
            .collect();
        let mut file = b"RIFF".to_vec();
        file.extend(((4 + 24 + 8 + data.len()) as u32).to_le_bytes());
        file.extend(b"WAVEfmt ");
        file.extend(16u32.to_le_bytes());
        file.extend([1, 0, 1, 0, 0x80, 0x3e, 0, 0, 0, 0x7d, 0, 0, 2, 0, 16, 0]);
        file.extend(b"data");
        file.extend((data.len() as u32).to_le_bytes());
        file.extend(data);
        file
    }

    /// A 16-bit sample is its value over 32,768, exactly (ruling T1): the most negative is -1, the most positive
    /// falls short of 1 by one step, and one step is 2^-15.
    #[test]
    fn a_pcm16_sample_is_its_value_over_32768() {
        let read = samples(&pcm16(&[-32_768, -1, 0, 1, 32_767])).expect("a plain PCM file is read");
        let step = 2f32.powi(-15);
        let expected = [-1.0, -step, 0.0, step, 1.0 - step];
        assert_eq!(
            read.iter().map(|value| value.to_bits()).collect::<Vec<_>>(),
            expected
                .iter()
                .map(|value| value.to_bits())
                .collect::<Vec<_>>(),
            "{read:?}"
        );
    }
}
