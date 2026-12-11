//! The Run Log's audio format, and only that: 16 kHz mono 16-bit PCM in a RIFF WAVE file. Every recording crosses
//! the ports as 16 kHz mono `f32`, so nothing else is written, and reading accepts only what this writes, plus
//! chunks it does not use, which it skips.

/// Samples per second.
pub(crate) const SAMPLE_RATE: u32 = 16_000;

/// The length of the header [`encode`] writes before the samples.
pub(crate) const HEADER_BYTES: u64 = 44;

/// The bytes of a WAV file holding `samples`. Each is clamped to −1…1 (NaN is 0) and rounded to the nearest of the
/// 16-bit steps, so a file read back differs from the input by at most half a step.
pub(crate) fn encode(samples: &[f32]) -> Vec<u8> {
    let data_size = u32::try_from(samples.len().saturating_mul(2)).unwrap_or(u32::MAX);
    let mut bytes = Vec::with_capacity(HEADER_BYTES as usize + samples.len() * 2);
    bytes.extend_from_slice(b"RIFF");
    bytes.extend_from_slice(&data_size.saturating_add(36).to_le_bytes());
    bytes.extend_from_slice(b"WAVEfmt ");
    bytes.extend_from_slice(&16u32.to_le_bytes());
    bytes.extend_from_slice(&1u16.to_le_bytes()); // PCM
    bytes.extend_from_slice(&1u16.to_le_bytes()); // mono
    bytes.extend_from_slice(&SAMPLE_RATE.to_le_bytes());
    bytes.extend_from_slice(&(SAMPLE_RATE * 2).to_le_bytes()); // bytes per second
    bytes.extend_from_slice(&2u16.to_le_bytes()); // bytes per frame
    bytes.extend_from_slice(&16u16.to_le_bytes()); // bits per sample
    bytes.extend_from_slice(b"data");
    bytes.extend_from_slice(&data_size.to_le_bytes());
    for &sample in samples {
        let clamped = if sample.is_nan() {
            0.0
        } else {
            sample.clamp(-1.0, 1.0)
        };
        // Within ±32767 after clamping, so the conversion is exact.
        let value = (clamped * 32_767.0).round() as i16;
        bytes.extend_from_slice(&value.to_le_bytes());
    }
    bytes
}

/// The samples of a WAV file in exactly the format [`encode`] writes, in −1…1; `None` for anything else, or a
/// file that ends before its audio does.
pub(crate) fn decode(bytes: &[u8]) -> Option<Vec<f32>> {
    if bytes.len() < 12 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return None;
    }
    let mut offset = 12usize;
    let mut saw_format = false;
    while let Some(header) = bytes.get(offset..offset.checked_add(8)?) {
        let id = &header[0..4];
        let size = usize::try_from(u32_at(header, 4)?).ok()?;
        let body_start = offset + 8;
        let body = bytes.get(body_start..body_start.checked_add(size)?)?;
        if id == b"fmt " {
            let format_is_ours = size >= 16
                && u16_at(body, 0)? == 1
                && u16_at(body, 2)? == 1
                && u32_at(body, 4)? == SAMPLE_RATE
                && u16_at(body, 12)? == 2
                && u16_at(body, 14)? == 16;
            if !format_is_ours {
                return None;
            }
            saw_format = true;
        } else if id == b"data" {
            if !saw_format || size % 2 != 0 {
                return None;
            }
            return Some(
                body.as_chunks::<2>()
                    .0
                    .iter()
                    .map(|pair| (f32::from(i16::from_le_bytes(*pair)) / 32_767.0).max(-1.0))
                    .collect(),
            );
        }
        // Chunks are padded to an even length.
        offset = body_start.checked_add(size)?.checked_add(size & 1)?;
    }
    None
}

fn u16_at(bytes: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(bytes.get(at..at + 2)?.try_into().ok()?))
}

fn u32_at(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
}
