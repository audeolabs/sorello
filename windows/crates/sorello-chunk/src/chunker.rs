use std::fmt;
use std::ops::Range;

/// How audio is cut into chunks: windows of `size` samples that start `size - overlap` apart. Valid by
/// construction: `size >= 1` and `2 * overlap <= size`, so each overlap ends before the next begins and a seam
/// only ever involves two chunks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChunkLayout {
    size: usize,
    overlap: usize,
}

/// Why a chunk layout was refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LayoutError {
    /// A chunk must hold at least one sample.
    EmptyChunk,
    /// The overlap is more than half the chunk.
    OverlapOverHalf,
}

impl ChunkLayout {
    /// Every recording's layout: 15 s chunks overlapping by 2 s.
    pub const RECORDING: ChunkLayout = ChunkLayout {
        size: crate::CHUNK_SAMPLES,
        overlap: crate::CHUNK_OVERLAP_SAMPLES,
    };

    /// Chunks of `size` samples sharing `overlap` samples with the next.
    pub fn new(size: usize, overlap: usize) -> Result<ChunkLayout, LayoutError> {
        if size == 0 {
            Err(LayoutError::EmptyChunk)
        } else if overlap > size / 2 {
            Err(LayoutError::OverlapOverHalf)
        } else {
            Ok(ChunkLayout { size, overlap })
        }
    }

    /// Samples in every chunk but the last.
    pub fn size(&self) -> usize {
        self.size
    }

    /// Samples each chunk shares with the next.
    pub fn overlap(&self) -> usize {
        self.overlap
    }
}

impl fmt::Display for LayoutError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            LayoutError::EmptyChunk => "a chunk must hold at least one sample",
            LayoutError::OverlapOverHalf => "chunks may share at most half their samples",
        })
    }
}

impl std::error::Error for LayoutError {}

/// A window of the model input, ready to be recognised.
pub struct Chunk {
    start: usize,
    samples: Vec<f32>,
}

impl Chunk {
    /// The position of its first sample in the model input.
    pub fn start(&self) -> usize {
        self.start
    }

    /// Its samples, exactly as they reached the chunker: never empty, and never longer than the layout's size.
    pub fn samples(&self) -> &[f32] {
        &self.samples
    }

    /// The positions it covers in the model input.
    pub fn range(&self) -> Range<usize> {
        // A chunk's samples are already in memory, so their end position cannot overflow.
        self.start..self.start + self.samples.len()
    }
}

impl fmt::Debug for Chunk {
    /// Positions only: never the samples.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Chunk")
            .field("range", &self.range())
            .finish()
    }
}

/// Cuts audio into the chunks of a [`ChunkLayout`] as it arrives. A chunk is handed on as soon as its last sample
/// arrives; however the audio is split across appends, the chunks are the same.
pub struct Chunker {
    layout: ChunkLayout,
    /// The next chunk's samples so far: the overlap carried from the previous chunk, then new audio.
    pending: Vec<f32>,
    /// How many of `pending`'s samples an earlier chunk already covered.
    carried: usize,
    next_start: usize,
}

impl Chunker {
    /// A chunker that has seen no audio.
    pub fn new(layout: ChunkLayout) -> Chunker {
        Chunker {
            layout,
            pending: Vec::new(),
            carried: 0,
            next_start: 0,
        }
    }

    /// Takes the next samples and hands `emit` every chunk they complete, in order.
    pub fn append(&mut self, samples: &[f32], mut emit: impl FnMut(Chunk)) {
        let ChunkLayout { size, overlap } = self.layout;
        let mut rest = samples;
        while self.pending.len() + rest.len() >= size {
            let take = size - self.pending.len();
            let mut chunk = std::mem::replace(&mut self.pending, Vec::with_capacity(size));
            chunk.extend_from_slice(&rest[..take]);
            rest = &rest[take..];
            self.pending.extend_from_slice(&chunk[size - overlap..]);
            self.carried = overlap;
            emit(self.emit(chunk));
        }
        self.pending.extend_from_slice(rest);
    }

    /// Ends the audio: hands `emit` the last, shorter chunk if it holds audio no earlier chunk covered.
    pub fn finish(mut self, mut emit: impl FnMut(Chunk)) {
        if let Some(last) = self.take_last() {
            emit(last);
        }
    }

    /// Takes from the front of `samples` at most what completes the next chunk, and that chunk if it completed.
    /// Returns how many samples it took: at least one unless `samples` is empty, since a chunk always lacks one.
    pub(crate) fn cut(&mut self, samples: &[f32]) -> (Option<Chunk>, usize) {
        let take = (self.layout.size - self.pending.len()).min(samples.len());
        let mut cut = None;
        self.append(&samples[..take], |chunk| cut = Some(chunk));
        (cut, take)
    }

    /// The last, shorter chunk if it holds audio no earlier chunk covered, as [`finish`](Self::finish) gives it;
    /// after it, nothing.
    pub(crate) fn take_last(&mut self) -> Option<Chunk> {
        if self.pending.len() > self.carried {
            // Taken whole, so nothing is left for a second call to give.
            let last = std::mem::take(&mut self.pending);
            Some(self.emit(last))
        } else {
            None
        }
    }

    /// Makes the next chunk from `samples` and moves on to the one after it, which starts `size - overlap` later.
    fn emit(&mut self, samples: Vec<f32>) -> Chunk {
        let chunk = Chunk {
            start: self.next_start,
            samples,
        };
        self.next_start += self.layout.size - self.layout.overlap;
        chunk
    }
}

impl fmt::Debug for Chunker {
    /// The layout, where the next chunk starts and how much of it has arrived: never the samples.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Chunker")
            .field("layout", &self.layout)
            .field("next_start", &self.next_start)
            .field("pending", &self.pending.len())
            .finish()
    }
}
