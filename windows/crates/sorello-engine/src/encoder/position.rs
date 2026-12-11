//! The relative position embedding (part 2, 3.2 and 6.4).

use std::array;

use sorello_kernels::ShapeError;

use crate::dims::{D_MODEL, HOP};
use crate::error::Failure;
use crate::model::MAX_CHUNK_SAMPLES;

/// The most encoder frames one recognition has: `T = L(L(L(1500)))` = 188 for the longest chunk (ruling E5; part 2,
/// 1.2). The encoder refuses more, and the table is built for exactly this many.
pub(super) const MAX_FRAMES: usize = (MAX_CHUNK_SAMPLES / HOP)
    .div_ceil(2)
    .div_ceil(2)
    .div_ceil(2);

/// `neg_log = -(ln(10000) / 1024)` as the specification fixes it (part 2, 6.4 item 1), so no `logf` is involved.
const NEG_LOG: f32 = f32::from_bits(0xbc13_5d8e);

/// The embedding for the longest input, `T = 188` (15 s): `[375][1024]` `f32`, row `r` for relative position
/// `187 - r`. Every shorter input's embedding is its centre `2T - 1` rows (part 2, 3.2), so one table serves every
/// chunk. Built once per model; its SHA-256 is fixed by the specification (part 2, 6.4), which proves the
/// platform's `f64` sine and cosine.
#[derive(Debug)]
pub(crate) struct PositionTable {
    rows: Vec<f32>,
}

impl PositionTable {
    /// Builds the table: `div[i]` correctly rounded through `f64` `exp`, then `f32(sin/cos(f64(pos * div[i])))`.
    pub(crate) fn new() -> PositionTable {
        PositionTable { rows: table() }
    }

    /// The `[2T - 1][1024]` embedding for `frames = T` encoder frames, `1 <= T <= 188`, frame-major: rows `188 - T`
    /// to `186 + T` of the table. `AudioTooLong` past 188 frames, `Internal` for none.
    pub(crate) fn for_frames(&self, frames: usize) -> Result<&[f32], Failure> {
        if frames > MAX_FRAMES {
            return Err(Failure::AudioTooLong);
        }
        let none = Failure::Internal(ShapeError {
            what: "the position embedding is for one frame or more",
        });
        if frames == 0 {
            return Err(none);
        }
        let (first, end) = (MAX_FRAMES - frames, MAX_FRAMES - 1 + frames);
        self.rows.get(first * D_MODEL..end * D_MODEL).ok_or(none)
    }
}

/// `div[i] = e^(f32(2i) * neg_log)` for the 512 pairs of columns, each the correctly rounded `f32` of the true value:
/// one `f32` multiply, then `f64` `exp`, then one rounding (part 2, 6.4 item 2). The platform's `f32` `exp` is not
/// used because macOS's misrounds two entries.
fn divisors() -> [f32; D_MODEL / 2] {
    array::from_fn(|i| f64::from((2 * i) as f32 * NEG_LOG).exp() as f32)
}

/// The table's values: `PE[r][2i] = f32(sin(f64(arg)))` and `PE[r][2i + 1] = f32(cos(f64(arg)))` with `arg =
/// f32(187 - r) * div[i]`, one `f32` multiply (part 2, 3.2 and 6.4 item 3).
fn table() -> Vec<f32> {
    let divisors = divisors();
    let mut rows = Vec::with_capacity((2 * MAX_FRAMES - 1) * D_MODEL);
    // Row 0 is the furthest position ahead, `T - 1`; the last row is `-(T - 1)`.
    let farthest = (MAX_FRAMES - 1) as i32;
    for position in (-farthest..=farthest).rev() {
        for divisor in divisors {
            // `position` is at most 187 in magnitude, so its `f32` is exact.
            let arg = f64::from(position as f32 * divisor);
            rows.push(arg.sin() as f32);
            rows.push(arg.cos() as f32);
        }
    }
    rows
}

#[cfg(test)]
mod tests {
    //! The table's values are fixed by the specification alone, so these run without golden data, and must pass on each
    //! Windows target (part 2, 6.4 item 3; `VERIFICATION.md`, the engine's tables built with the C runtime): the `f64`
    //! `exp`, `sin` and `cos` are the C runtime's there.

    use super::*;

    /// The longest chunk gives 188 frames (part 2, 8.1: `1500 -> 750 -> 375 -> 188`).
    #[test]
    fn the_longest_chunk_has_188_frames() {
        assert_eq!(MAX_FRAMES, 188);
    }

    /// Part 2, 6.4 item 2's check values and the hash of all 512 divisors (which is also the reference engine's
    /// `pos_div`'s).
    #[test]
    fn the_divisors_are_the_specified_ones() {
        let divisors = divisors();
        for (i, bits) in [
            (0, 0x3f80_0000),
            (1, 0x3f7b_6f9e),
            (27, 0x3f1d_8208),
            (176, 0x3d2c_ba15),
            (255, 0x3c26_d062),
            (511, 0x38d5_859c),
        ] {
            assert_eq!(divisors[i].to_bits(), bits, "div[{i}]");
        }
        assert_eq!(
            hex(&sha256(&le_bytes(&divisors))),
            "534a9cf8f597c106fa2ba0c93c36feb31c4d6356a6b12425f92d80d87f6a092a"
        );
    }

    /// Part 2, 8.11's values and 6.4 item 3's hash of the whole `T = 188` table.
    #[test]
    fn the_table_is_the_specified_one() {
        let table = PositionTable::new();
        assert_eq!(table.rows.len(), 375 * 1024);
        let value = |row: usize, column: usize| table.rows[row * 1024 + column].to_bits();
        for (row, pair, sin, cos) in [
            (0, 0, 0xbf7f_469a, 0x3d99_f0b6),
            (0, 1, 0x3f7e_3fb4, 0x3def_22c9),
            (0, 511, 0x3c9b_f62f, 0x3f7f_f41f),
            (186, 0, 0x3f57_6aa4, 0x3f0a_5140),
        ] {
            assert_eq!(value(row, 2 * pair), sin, "row {row}, sin of pair {pair}");
            assert_eq!(
                value(row, 2 * pair + 1),
                cos,
                "row {row}, cos of pair {pair}"
            );
        }
        for pair in 0..512 {
            assert_eq!(value(187, 2 * pair), 0, "position 0's sines are +0");
            assert_eq!(
                value(187, 2 * pair + 1),
                0x3f80_0000,
                "position 0's cosines are 1"
            );
        }
        assert_eq!(
            hex(&sha256(&le_bytes(&table.rows))),
            "7d15615e726345b5d07e8facfaeb2d27b44a65ee4d1066eeb39499d52665931a"
        );
    }

    /// Each length's embedding is the centre `2T - 1` rows; none for no frames, and nothing past 188.
    #[test]
    fn each_length_gets_the_centre_of_the_table() {
        let table = PositionTable::new();
        for frames in [1, 2, 23, 187, 188] {
            let rows = table.for_frames(frames).unwrap_or_default();
            assert_eq!(rows.len(), (2 * frames - 1) * 1024, "{frames} frames");
            let first = 188 - frames;
            assert!(
                rows.iter()
                    .zip(&table.rows[first * 1024..])
                    .all(|(a, b)| a.to_bits() == b.to_bits()),
                "{frames} frames: rows from {first}"
            );
        }
        assert_eq!(table.for_frames(189), Err(Failure::AudioTooLong));
        assert!(matches!(table.for_frames(0), Err(Failure::Internal(_))));
    }

    /// The values as little-endian bytes, the layout the specification hashes.
    fn le_bytes(values: &[f32]) -> Vec<u8> {
        values
            .iter()
            .flat_map(|value| value.to_le_bytes())
            .collect()
    }

    /// Lower-case hexadecimal.
    fn hex(bytes: &[u8]) -> String {
        bytes.iter().map(|byte| format!("{byte:02x}")).collect()
    }

    /// SHA-256 (FIPS 180-4), from `sha2`, the crate that checks the model.
    fn sha256(message: &[u8]) -> [u8; 32] {
        use sha2::Digest;
        sha2::Sha256::digest(message).into()
    }
}
