use std::fmt;

use crate::{
    Chunk, ChunkLayout, Chunker, Compaction, HeardWord, SilenceCompactor, TranscriptAssembler,
};

/// One recording on its way to text, owned by the thread that recognises it.
///
/// Audio is appended in any split; it is compacted (unless the transcription was made without compaction) and cut
/// into chunks, and each chunk is handed to the caller's recognise function as soon as it is complete, in order,
/// exactly once. The words it returns are joined at once. [`end`](Self::end) ends the audio and recognises
/// nothing; the [`Finishing`] it may give recognises what is left a chunk per [`step`](Finishing::step), so a caller
/// that shares one recogniser between recordings can take turns between chunks. [`finish`](Self::finish) is `end`
/// and every step at once. The chunks, the seams and the text are the same however the samples were split, and
/// however the end was stepped.
///
/// `append`, `end`, `finish` and `step` take their value by value. When the recognise function fails, what it
/// worked on is dropped and its error returned, so a half-joined transcription cannot be used again; after `end`
/// or `finish` there is nothing left to append to.
///
/// ```
/// use sorello_chunk::{Chunk, HeardWord, Transcription};
///
/// #[derive(Debug)]
/// struct Cancelled;
///
/// fn recognise(chunk: &Chunk) -> Result<Vec<HeardWord>, Cancelled> {
///     Ok(vec![HeardWord { text: "hello".to_owned(), start: chunk.start() }])
/// }
///
/// let mut transcription = Transcription::recording();
/// for samples in [vec![0.1; 16_000], vec![-0.1; 16_000]] {
///     transcription = transcription.append(&samples, recognise)?;
/// }
/// assert_eq!(transcription.finish(recognise)?, "hello");
/// # Ok::<(), Cancelled>(())
/// ```
///
/// After a failure there is no transcription to go on with:
///
/// ```compile_fail,E0382
/// # use sorello_chunk::{Chunk, HeardWord, Transcription};
/// let transcription = Transcription::recording();
/// let failed = |_: &Chunk| Err::<Vec<HeardWord>, ()>(());
/// if transcription.append(&[0.1; 240_000], failed).is_err() {
///     let _ = transcription.finish(failed);
/// }
/// ```
///
/// and after `finish` none to append to:
///
/// ```compile_fail,E0382
/// # use sorello_chunk::{Chunk, HeardWord, Transcription};
/// let transcription = Transcription::recording();
/// let none = |_: &Chunk| Ok::<Vec<HeardWord>, ()>(vec![]);
/// let _ = transcription.finish(none);
/// let _ = transcription.append(&[0.1; 160], none);
/// ```
///
/// nor after `end`:
///
/// ```compile_fail,E0382
/// # use sorello_chunk::{Chunk, HeardWord, Transcription};
/// let transcription = Transcription::recording();
/// let none = |_: &Chunk| Ok::<Vec<HeardWord>, ()>(vec![]);
/// let _ = transcription.end();
/// let _ = transcription.append(&[0.1; 160], none);
/// ```
pub struct Transcription {
    compactor: Option<SilenceCompactor>,
    chunker: Chunker,
    transcript: TranscriptAssembler,
}

impl Transcription {
    /// How every dictation is transcribed: silence compacted with [`Compaction::DEFAULT`], then cut by
    /// [`ChunkLayout::RECORDING`].
    pub fn recording() -> Transcription {
        Transcription::new(ChunkLayout::RECORDING, Some(Compaction::DEFAULT))
    }

    /// A transcription cut by `layout`, with silence compacted first when `compaction` is given.
    pub fn new(layout: ChunkLayout, compaction: Option<Compaction>) -> Transcription {
        Transcription {
            compactor: compaction.map(SilenceCompactor::new),
            chunker: Chunker::new(layout),
            transcript: TranscriptAssembler::new(),
        }
    }

    /// Takes the next samples of the recording, and calls `recognise` once for each chunk they complete, in order,
    /// joining the words it returns. Returns the transcription to go on with; if `recognise` fails, it is not
    /// called again and its error is returned in place of the transcription.
    pub fn append<E>(
        mut self,
        samples: &[f32],
        recognise: impl FnMut(&Chunk) -> Result<Vec<HeardWord>, E>,
    ) -> Result<Transcription, E> {
        let mut joiner = Joiner::new(&mut self.transcript, recognise);
        let chunker = &mut self.chunker;
        match &mut self.compactor {
            Some(compactor) => compactor.append(samples, |piece| joiner.cut(chunker, piece)),
            None => joiner.cut(chunker, samples),
        }
        joiner.outcome()?;
        Ok(self)
    }

    /// Ends the audio. Recognises nothing: what remains to be recognised is the chunks that what compaction still
    /// held completes, then the last, shorter chunk if it holds audio no earlier chunk covered. Gives
    /// [`Step::More`] with the first of them cut, or [`Step::Done`] with the text when none remains.
    ///
    /// Its cost is bounded by one chunk, apart from the compactor's hand-over: the compactor decides its last part
    /// frame and gives up what it held, which it moves (a recording in which it heard no speech, held whole) or
    /// copies (at most the trailing margin); then at most one chunk's samples are copied into the first chunk.
    pub fn end(self) -> Step {
        let Transcription {
            compactor,
            chunker,
            transcript,
        } = self;
        let held = compactor.map_or_else(Vec::new, SilenceCompactor::end);
        Finishing::after(
            Remaining {
                held,
                taken: 0,
                chunker,
            },
            transcript,
        )
    }

    /// [`end`](Self::end), then [`step`](Finishing::step) until done: calls `recognise` once for each chunk that
    /// remains, in order, and returns the text of the whole recording, its words joined by single spaces. If
    /// `recognise` fails, it is not called again and its error is returned.
    pub fn finish<E>(
        self,
        mut recognise: impl FnMut(&Chunk) -> Result<Vec<HeardWord>, E>,
    ) -> Result<String, E> {
        let mut step = self.end();
        loop {
            match step {
                Step::Done(text) => return Ok(text),
                Step::More(finishing) => step = finishing.step(&mut recognise)?,
            }
        }
    }
}

/// Hands each complete chunk to the caller's recogniser and joins what it heard, until the recogniser first fails;
/// after that it recognises nothing more, and cuts no more chunks.
struct Joiner<'t, F, E> {
    transcript: &'t mut TranscriptAssembler,
    recognise: F,
    failure: Option<E>,
}

impl<'t, F, E> Joiner<'t, F, E>
where
    F: FnMut(&Chunk) -> Result<Vec<HeardWord>, E>,
{
    fn new(transcript: &'t mut TranscriptAssembler, recognise: F) -> Self {
        Joiner {
            transcript,
            recognise,
            failure: None,
        }
    }

    /// Cuts `samples` into chunks and recognises each one they complete.
    fn cut(&mut self, chunker: &mut Chunker, samples: &[f32]) {
        if self.failure.is_none() {
            chunker.append(samples, |chunk| self.join(chunk));
        }
    }

    /// Recognises `chunk` and joins its words. The chunk is dropped afterwards: its samples were moved into it when
    /// it was cut, and are never copied again.
    fn join(&mut self, chunk: Chunk) {
        if self.failure.is_some() {
            return;
        }
        match (self.recognise)(&chunk) {
            Ok(words) => self.transcript.append(words, chunk.range()),
            Err(error) => self.failure = Some(error),
        }
    }

    /// The recogniser's first error, if it failed.
    fn outcome(self) -> Result<(), E> {
        self.failure.map_or(Ok(()), Err)
    }
}

/// What is left of a recording whose audio has ended.
pub enum Step {
    /// A chunk remains to be recognised.
    More(Finishing),
    /// Nothing remains: the text of the whole recording, its words joined by single spaces.
    Done(String),
}

/// A recording whose audio has ended and which still has a chunk to recognise. Made by [`Transcription::end`] and
/// [`Finishing::step`].
///
/// It holds that next chunk already cut, so there is always one to recognise. After a failed step there is
/// nothing to step:
///
/// ```compile_fail,E0382
/// # use sorello_chunk::{Chunk, HeardWord, Step, Transcription};
/// # use std::convert::Infallible;
/// let Ok(transcription) = Transcription::recording()
///     .append(&[0.0; 480_000], |_: &Chunk| Ok::<Vec<HeardWord>, Infallible>(vec![]));
/// if let Step::More(finishing) = transcription.end() {
///     let failed = |_: &Chunk| Err::<Vec<HeardWord>, ()>(());
///     if finishing.step(failed).is_err() {
///         let _ = finishing.step(failed);
///     }
/// }
/// ```
pub struct Finishing {
    /// The chunk the next step recognises.
    next: Chunk,
    rest: Remaining,
    transcript: TranscriptAssembler,
}

/// The model input not yet cut into chunks once the audio has ended.
struct Remaining {
    /// What the compactor held at the end, or nothing without compaction.
    held: Vec<f32>,
    /// How much of `held` the chunker has been given.
    taken: usize,
    chunker: Chunker,
}

impl Remaining {
    /// Cuts the next chunk: from what is held, or else the chunker's last, shorter one; `None` when none remains.
    /// Copies at most one chunk's samples.
    fn next_chunk(&mut self) -> Option<Chunk> {
        while self.taken < self.held.len() {
            // `cut` takes at least one sample, so this ends.
            let (chunk, took) = self.chunker.cut(&self.held[self.taken..]);
            self.taken += took;
            if self.taken == self.held.len() {
                // Everything held is in the chunker now; a recording held whole is freed before its last chunk.
                self.held = Vec::new();
                self.taken = 0;
            }
            if chunk.is_some() {
                return chunk;
            }
        }
        self.chunker.take_last()
    }
}

impl Finishing {
    /// Recognises the next chunk: calls `recognise` exactly once, joins the words it returns, and cuts the chunk
    /// after it, if one remains. Gives [`Step::More`] with that chunk, or [`Step::Done`] with the text of the whole
    /// recording. If `recognise` fails, its error is returned and there is nothing to go on with.
    ///
    /// Besides the recognition, its cost is joining one chunk's words and copying at most one chunk's samples.
    pub fn step<E>(
        self,
        recognise: impl FnOnce(&Chunk) -> Result<Vec<HeardWord>, E>,
    ) -> Result<Step, E> {
        let Finishing {
            next,
            rest,
            mut transcript,
        } = self;
        let words = recognise(&next)?;
        transcript.append(words, next.range());
        // Its samples go before the next chunk's are cut, so at most one chunk's are held at a time.
        drop(next);
        Ok(Finishing::after(rest, transcript))
    }

    /// What is left once `transcript` has joined every chunk before what `rest` holds.
    fn after(mut rest: Remaining, transcript: TranscriptAssembler) -> Step {
        match rest.next_chunk() {
            Some(next) => Step::More(Finishing {
                next,
                rest,
                transcript,
            }),
            None => Step::Done(transcript.text()),
        }
    }
}

impl fmt::Debug for Finishing {
    /// Positions and counts only: never the audio or the words.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Finishing")
            .field("next", &self.next)
            .field("held", &(self.rest.held.len() - self.rest.taken))
            .field("chunker", &self.rest.chunker)
            .field("words", &self.transcript.len())
            .finish()
    }
}

impl fmt::Debug for Step {
    /// What [`Finishing`] shows, or the text's length in bytes: never the words.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Step::More(finishing) => f.debug_tuple("More").field(finishing).finish(),
            Step::Done(text) => f.debug_struct("Done").field("bytes", &text.len()).finish(),
        }
    }
}

impl fmt::Debug for Transcription {
    /// Positions and counts only: never the audio or the words.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Transcription")
            .field("compactor", &self.compactor)
            .field("chunker", &self.chunker)
            .field("words", &self.transcript.len())
            .finish()
    }
}
