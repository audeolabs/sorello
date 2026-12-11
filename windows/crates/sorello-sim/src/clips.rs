//! The synthetic clips the simulated microphone can play: the golden data's `audio/*.wav` (mono, 16 kHz, 32-bit IEEE
//! float, made with `say`), listed by name and read when one is played.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// The clips in one folder, by name.
#[derive(Clone, Debug)]
pub struct Clips {
    folder: PathBuf,
    names: Vec<String>,
}

impl Clips {
    /// The clips in `golden/audio`, sorted by name; none when there is no such folder.
    pub fn in_golden(golden: Option<&Path>) -> Clips {
        let folder = golden.map(|g| g.join("audio")).unwrap_or_default();
        let mut names: Vec<String> = fs::read_dir(&folder)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|entry| {
                let name = entry.file_name().into_string().ok()?;
                name.strip_suffix(".wav").map(str::to_owned)
            })
            .collect();
        names.sort();
        Clips { folder, names }
    }

    /// The clips' names, in order.
    pub fn names(&self) -> &[String] {
        &self.names
    }

    /// The samples of the clip called `name`, exactly as stored.
    pub fn samples(&self, name: &str) -> io::Result<Vec<f32>> {
        samples(&fs::read(self.folder.join(format!("{name}.wav")))?)
    }
}

/// The samples of a RIFF file whose `data` chunk holds little-endian 32-bit floats.
fn samples(bytes: &[u8]) -> io::Result<Vec<f32>> {
    let refused = || {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "not a WAV file with a data chunk",
        )
    };
    if bytes.get(..4) != Some(b"RIFF") || bytes.get(8..12) != Some(b"WAVE") {
        return Err(refused());
    }
    // After the header, chunks of a four-byte id and a little-endian length, each padded to an even length.
    let mut at = 12;
    while let Some(header) = bytes.get(at..at + 8) {
        let length = u32::from_le_bytes([header[4], header[5], header[6], header[7]]) as usize;
        let body = at + 8;
        if &header[..4] == b"data" {
            let data = bytes.get(body..body + length).ok_or_else(refused)?;
            return Ok(data
                .as_chunks::<4>()
                .0
                .iter()
                .map(|b| f32::from_le_bytes(*b))
                .collect());
        }
        at = body + length + (length & 1);
    }
    Err(refused())
}

#[cfg(test)]
mod tests {
    use super::samples;

    fn wav(chunks: &[(&[u8; 4], Vec<u8>)]) -> Vec<u8> {
        let mut out = b"RIFF\0\0\0\0WAVE".to_vec();
        for (id, body) in chunks {
            out.extend_from_slice(*id);
            out.extend_from_slice(&(body.len() as u32).to_le_bytes());
            out.extend_from_slice(body);
            if body.len() % 2 == 1 {
                out.push(0);
            }
        }
        out
    }

    #[test]
    fn reads_the_data_chunk_after_others() {
        let data: Vec<u8> = [0.5_f32, -1.0]
            .iter()
            .flat_map(|s| s.to_le_bytes())
            .collect();
        let file = wav(&[
            (b"fmt ", vec![0; 16]),
            (b"odd ", vec![1, 2, 3]),
            (b"data", data),
        ]);
        assert_eq!(samples(&file).unwrap(), vec![0.5, -1.0]);
    }

    #[test]
    fn refuses_what_is_not_such_a_file() {
        assert!(samples(b"not a wav").is_err());
        assert!(samples(&wav(&[(b"fmt ", vec![0; 16])])).is_err());
        let mut cut = wav(&[(b"data", vec![0; 8])]);
        cut.truncate(cut.len() - 1);
        assert!(samples(&cut).is_err());
    }
}
