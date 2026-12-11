//! The engine dictation uses: one model thread, streams that never wait for it, and preparation that callers share.
//!
//! # Threads
//!
//! [`Engine::start`] starts the model thread. Loading the model and every recognition run there, one at a time.
//! Every handle ([`Engine`] clones and [`Stream`]s) talks to it through one channel; no call on a handle waits for
//! model work. The thread owns each open stream's `sorello_chunk::Transcription` outright and drives it with
//! `append` and `finish`, recognising each chunk as it completes. The thread ends by itself once every handle is
//! gone, after the step it is on.
//!
//! # Turns (rulings E20 and E26)
//!
//! A stream's audio waits on the model thread, in the order appended, until the stream's turn. Streams with work
//! (audio waiting, or `finish` called and not yet answered) take turns one at a time, round robin:
//!
//! - A turn gives its stream's waiting audio to the transcription at most one second at a time, and stops as soon
//!   as a chunk has been recognised or the waiting audio has run out.
//! - Once `finish` has been called and no audio waits, the turn ends the transcription, which recognises nothing,
//!   and then, if it has recognised no chunk yet, recognises the next chunk that remains. The turn that recognises
//!   the last chunk answers. A stream with audio still waiting, or a chunk still to recognise, goes to the back of
//!   the line.
//! - Before each turn the thread reads every message already sent, so a stream that becomes ready while a chunk is
//!   being recognised goes ahead of the rest of that chunk's stream.
//!
//! So every turn recognises at most one chunk, a finishing turn included, whatever the recording: one in which
//! compaction heard no speech, which it holds whole until `finish` (ARCHITECTURE.md, section 5, "Chunking"), is
//! recognised a chunk per turn like any other.
//!
//! What another stream waits for: a recognition that has started is never interrupted, so a stream that becomes
//! ready waits for the chunk being recognised, and then for at most one turn of each other stream with work ahead
//! of it in the line. With one other stream, as with a dictation behind a Run Log retry, that is at most the chunk
//! running and nothing more.
//!
//! # Preparation (ARCHITECTURE.md, section 5, "The engine")
//!
//! - [`Engine::prepare`] asks for an attempt: it starts one unless one is waiting to run or running, in which case
//!   the caller shares it. When the engine is ready it does nothing. After a failure it starts a new attempt.
//! - An attempt calls the loader the engine was started with, which looks for the model afresh, so a model that
//!   was missing becomes ready without a relaunch once it has arrived.
//! - A stream that needs the model when no attempt has ever been made starts the first one: its first turn, which
//!   comes with its first audio or its `finish`. A stream never starts a new attempt after a failed one.
//! - When an attempt fails, every open stream answers at once with [`TranscribeError::Unavailable`], and
//!   anything sent to it afterwards is ignored. A stream opened after the failure is answered so at once.
//!
//! # Panics (ruling E21)
//!
//! A panic in the recogniser is a bug, caught where the recogniser is called. The stream being recognised answers
//! [`TranscribeError::Failed`] with [`Failure::RecogniserPanicked`](crate::Failure::RecogniserPanicked). The model
//! is dropped, since its state can no longer be trusted, and the engine is as after a failed attempt with
//! [`PrepareFailure::RecogniserPanicked`] (ruling E27: the model loaded, then stopped): readiness becomes
//! `Failed(RecogniserPanicked)`, every other open stream answers `Unavailable(RecogniserPanicked)`, and the next
//! [`Engine::prepare`] loads the model afresh. The `recogniser_panicked`
//! callback given to [`Engine::start`] is told, with nothing about the panic or the audio. The default panic hook
//! still prints the panic's message to standard error. This needs panics to unwind, as every Sorello build does.
//!
//! A panic in the loader, or in a caller's callback (`readiness`, `recogniser_panicked` or a reply), is the
//! caller's bug and is not caught: the thread ends, and every reply it held is dropped without being called, which
//! the session's reply handle records as an adapter fault (ruling S4). From then on a stream's messages, and its
//! reply, are dropped at once on the caller's thread; nothing ever waits.
//!
//! # What the thread holds
//!
//! The thread holds no sender of its channel, so nothing it owns keeps it alive: it ends when every [`Engine`] and
//! every [`Stream`] is gone (a stream keeps it alive, so a stream outlives the engine it came from). It owns the
//! loaded recogniser, the loader and the callbacks, and for each open stream its waiting audio, transcription,
//! prepared dictionary, cancellation flag and reply. A stream's entry goes the moment its reply is called, and
//! every stream sends a last message when dropped, so entries do not accumulate. The channel and the waiting audio
//! are unbounded, so appending never waits; what they hold is bounded by the audio the session lets a dictation
//! record. A reply that owned its own stream would keep both alive for ever, since a stream is answered at the
//! latest when it is dropped; and the loader, `readiness` and `recogniser_panicked` must not own an [`Engine`], nor
//! the loader return a recogniser that owns one, since the thread owns all of them.
//!
//! [`TranscribeError::Unavailable`]: crate::TranscribeError::Unavailable
//! [`TranscribeError::Failed`]: crate::TranscribeError::Failed

use std::cell::Cell;
use std::collections::{HashMap, VecDeque};
use std::fmt;
use std::panic::{self, AssertUnwindSafe};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;

use sorello_chunk::{Chunk, Finishing, HeardWord, SAMPLE_RATE, Step, Transcription};
use sorello_dictionary::{BiasGraph, DictionarySnapshot, PreparedCache, PreparedDictionary};

use crate::cancel::Cancel;
use crate::error::{Failure, PrepareFailure, RecogniseError, TranscribeError};
use crate::model::Recognise;

/// Whether the engine can transcribe. One-to-one with the session's `EngineReadiness`.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Readiness {
    /// An attempt is loading a model it has found.
    Preparing,
    /// The model is loaded.
    Ready,
    /// The last attempt failed, or the recogniser panicked and the model was dropped (`RecogniserPanicked`,
    /// rulings E21 and E27).
    Failed(PrepareFailure),
}

/// The speech engine: a handle to its model thread. Clones share the thread.
///
/// The composition makes one at launch, calls [`Engine::prepare`] then, on Retry and after a download, and gives a
/// clone to the session's speech adapter, which calls [`Engine::open`] for each dictation.
#[derive(Clone)]
pub struct Engine {
    to_thread: Sender<Message>,
    shared: Arc<Shared>,
}

/// What every handle and the model thread share, besides the channel.
#[derive(Default)]
struct Shared {
    /// Set by the [`Engine::prepare`] call that sends a `Prepare` message, cleared by the model thread when an
    /// attempt ends. While it is set, an attempt is waiting to run or running, and further calls share it.
    attempt_requested: AtomicBool,
    /// The next stream's identity.
    next_stream: AtomicU64,
}

/// A stream's reply.
type Reply = Box<dyn FnOnce(Result<String, TranscribeError>) + Send>;

/// The loader the engine was started with.
type Load = Box<dyn FnMut() -> Result<Box<dyn Recognise>, PrepareFailure> + Send>;

/// The readiness callback the engine was started with.
type Publish = Box<dyn FnMut(Readiness) + Send>;

/// The callback told that the recogniser panicked.
type Report = Box<dyn FnMut() + Send>;

/// The most audio a turn gives a transcription at once: one second. A chunk's stride is 13 s and compaction holds
/// back under 0.9 s once it has heard speech, so one piece completes at most one chunk, and a turn can stop after it.
const PIECE_SAMPLES: usize = SAMPLE_RATE;

/// Which stream a message is about: unique among the streams of one engine.
type StreamId = u64;

/// What the handles ask of the model thread, in the order they asked.
enum Message {
    /// A stream was opened.
    Open {
        id: StreamId,
        dictionary: DictionarySnapshot,
        reply: Reply,
        cancel: Cancel,
    },
    /// The stream's next samples, never empty.
    Audio { id: StreamId, samples: Vec<f32> },
    /// The stream's audio is complete.
    Finish { id: StreamId },
    /// The stream was dropped. Its cancellation flag was set before this was sent.
    Dropped { id: StreamId },
    /// [`Engine::prepare`] asked for an attempt.
    Prepare,
}

impl Engine {
    /// Starts the model thread and returns at once; nothing is loaded until [`Engine::prepare`] or a stream needs
    /// the model. Fails only if the system refuses the thread.
    ///
    /// - `load` runs on the model thread for each preparation attempt. It finds the model afresh and loads it, or
    ///   says why it cannot. The composition's loader opens the verified export through `sorello-model` (missing:
    ///   [`PrepareFailure::ModelMissing`]; not matching its pin: [`PrepareFailure::ModelCorrupt`]), calls
    ///   [`Model::load`](crate::Model::load) ([`PrepareFailure::LoadFailed`]), and gives the loaded model's
    ///   tokenizer to the dictionary store before returning it. Neither it nor the recogniser it returns may own an
    ///   [`Engine`], or the thread never ends.
    /// - `readiness` runs on the model thread with every change, in order: [`Readiness::Preparing`] when an attempt
    ///   starts (unless the last attempt found no model: then the next readiness is the attempt's outcome), then
    ///   [`Readiness::Ready`] or [`Readiness::Failed`]. It must not wait, and must not own an [`Engine`], or the
    ///   thread never ends.
    /// - `recogniser_panicked` runs on the model thread each time the recogniser panics (ruling E21), before the
    ///   readiness that follows. It is given nothing, so the diagnostic the composition records carries no content.
    ///   The same rules apply to it as to `readiness`.
    ///
    /// A panic in `load`, `readiness`, `recogniser_panicked` or a stream's reply is not caught (module
    /// documentation, "Panics").
    pub fn start(
        load: impl FnMut() -> Result<Box<dyn Recognise>, PrepareFailure> + Send + 'static,
        readiness: impl FnMut(Readiness) + Send + 'static,
        recogniser_panicked: impl FnMut() + Send + 'static,
    ) -> std::io::Result<Engine> {
        let (to_thread, inbox) = mpsc::channel();
        let shared = Arc::new(Shared::default());
        let thread_shared = shared.clone();
        thread::Builder::new()
            .name("sorello-engine".to_owned())
            .spawn(move || {
                // Made on the thread: the recogniser it comes to hold need not be `Send`.
                ModelThread {
                    load: Box::new(load),
                    publish: Box::new(readiness),
                    report: Box::new(recogniser_panicked),
                    shared: thread_shared,
                    model: Preparation::NeverTried,
                    published: None,
                    streams: HashMap::new(),
                    turns: VecDeque::new(),
                }
                .run(inbox)
            })?;
        Ok(Engine { to_thread, shared })
    }

    /// Asks the model thread to prepare, as the module documentation says. Returns at once.
    pub fn prepare(&self) {
        // Only the call that sets the flag sends; the thread clears it when an attempt ends, so a call made while
        // one waits or runs shares it, and the first call after it ends asks for another.
        if !self.shared.attempt_requested.swap(true, Ordering::AcqRel) {
            let _ = self.to_thread.send(Message::Prepare);
        }
    }

    /// Opens a stream for one dictation and returns at once. `dictionary` is the snapshot for the app in front (or
    /// for no app, for a Run Log retry): it biases the decoder and restores the dictionary's casing in the text.
    ///
    /// `reply` is called exactly once, on the model thread: with the text when the stream has been finished and
    /// every chunk recognised (the dictionary's casing applied, no text rule); with
    /// [`TranscribeError::Unavailable`] as soon as the preparation the stream waits for fails; with
    /// [`TranscribeError::Failed`] after `finish` when a chunk failed; or with [`TranscribeError::Cancelled`] when
    /// the stream is dropped before its text was delivered.
    pub fn open(
        &self,
        dictionary: DictionarySnapshot,
        reply: impl FnOnce(Result<String, TranscribeError>) + Send + 'static,
    ) -> Stream {
        let id = self.shared.next_stream.fetch_add(1, Ordering::Relaxed);
        let cancel = Cancel::new();
        // Should the thread have ended (it panicked), the message and the reply in it are dropped here.
        let _ = self.to_thread.send(Message::Open {
            id,
            dictionary,
            reply: Box::new(reply),
            cancel: cancel.clone(),
        });
        Stream {
            id,
            to_thread: self.to_thread.clone(),
            cancel,
            finished: false,
        }
    }
}

impl fmt::Debug for Engine {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Engine").finish_non_exhaustive()
    }
}

/// One dictation's audio on its way to text. Made by [`Engine::open`].
///
/// Dropping it cancels the dictation: its audio and any partial result are dropped, a recognition running for it
/// stops at its next check (ruling E7), and its reply, if not yet called, is called with
/// [`TranscribeError::Cancelled`]. So a caller keeps the stream until its reply has come, even after `finish`.
pub struct Stream {
    id: StreamId,
    to_thread: Sender<Message>,
    cancel: Cancel,
    finished: bool,
}

impl Stream {
    /// Adds 16 kHz mono samples, transcribed in the order appended. Never waits for model work: the samples are
    /// copied into the channel to the model thread. Ignored after [`Stream::finish`].
    pub fn append(&mut self, samples: &[f32]) {
        if self.finished || samples.is_empty() {
            return;
        }
        let _ = self.to_thread.send(Message::Audio {
            id: self.id,
            samples: samples.to_vec(),
        });
    }

    /// The audio is complete: the rest is recognised, after preparation if it must wait for it, and the reply is
    /// called. Returns at once; a second call does nothing.
    pub fn finish(&mut self) {
        if !self.finished {
            self.finished = true;
            let _ = self.to_thread.send(Message::Finish { id: self.id });
        }
    }
}

impl Drop for Stream {
    fn drop(&mut self) {
        // The flag first, so that a recognition running for this stream stops at its next check rather than when
        // the thread reads the message.
        self.cancel.cancel();
        let _ = self.to_thread.send(Message::Dropped { id: self.id });
    }
}

impl fmt::Debug for Stream {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Stream").finish_non_exhaustive()
    }
}

/// Where preparation stands, on the model thread.
enum Preparation {
    /// No attempt has been made.
    NeverTried,
    /// The last attempt loaded the model. Nothing prepares again unless the recogniser panics (ruling E21).
    Ready {
        recogniser: Box<dyn Recognise>,
        /// Serves the one tokenizer `recogniser` has.
        dictionaries: PreparedCache,
    },
    /// The last attempt failed, or the model was lost.
    Failed(PrepareFailure),
}

/// One open stream in the thread's table. It goes when its reply is called.
struct Entry {
    open: Open,
    /// In the line for a turn, or taking one: so a stream is in the line at most once. Kept here, beside what a turn
    /// is given, so that only the thread's line decides it.
    scheduled: bool,
}

/// One open stream: what a turn works on.
struct Open {
    cancel: Cancel,
    reply: Reply,
    work: Work,
    /// Audio appended and not yet given to the transcription.
    waiting: Waiting,
    /// `finish` was called.
    finished: bool,
}

/// How far a stream's transcription has come.
enum Work {
    /// Nothing has needed the model yet.
    Waiting(DictionarySnapshot),
    /// Transcribing: the chunks so far are recognised and joined.
    Transcribing {
        stage: Stage,
        dictionary: Arc<PreparedDictionary>,
    },
    /// A chunk failed; the transcription is gone, later audio is dropped, and this is the answer at `finish`.
    Broken(TranscribeError),
}

/// Where a transcription stands.
enum Stage {
    /// Its audio is still coming, or has ended and the transcription has not been ended yet.
    Appending(Transcription),
    /// Its audio has ended and a chunk remains: one is recognised each turn.
    Finishing(Finishing),
}

/// What a turn's work on a transcription came to.
enum Turned {
    /// It goes on. Boxed, since a stage is far larger than the text, and this is made once a turn.
    Going(Box<Stage>),
    /// Every chunk has been recognised: the text.
    Done(String),
}

/// A stream's audio waiting for its turns, in the order appended.
#[derive(Default)]
struct Waiting {
    buffers: VecDeque<Vec<f32>>,
    /// How much of the front buffer has been given out already.
    taken: usize,
}

impl Waiting {
    fn push(&mut self, samples: Vec<f32>) {
        self.buffers.push_back(samples);
    }

    fn is_empty(&self) -> bool {
        self.buffers.is_empty()
    }

    fn clear(&mut self) {
        *self = Waiting::default();
    }

    /// The next piece of at most `most` samples, in order, or `None` when nothing waits.
    fn piece(&mut self, most: usize) -> Option<Vec<f32>> {
        let front = self.buffers.front()?;
        if self.taken == 0 && front.len() <= most {
            return self.buffers.pop_front();
        }
        let end = front.len().min(self.taken + most);
        let piece = front[self.taken..end].to_vec();
        if end == front.len() {
            self.buffers.pop_front();
            self.taken = 0;
        } else {
            self.taken = end;
        }
        Some(piece)
    }
}

/// How a turn ended with its stream answered. A turn that leaves its stream open gives it back, with whether it
/// goes back in the line.
enum Ended {
    /// The stream has been answered.
    Answered,
    /// The recogniser panicked; the stream has been answered, and the model must be dropped.
    Panicked,
}

/// What a turn gives back.
type TurnEnd = Result<(Open, bool), Ended>;

/// Why a chunk gave no words.
enum ChunkError {
    Recognition(RecogniseError),
    Panicked,
}

/// The model thread's state. Everything here is touched only by that thread.
struct ModelThread {
    load: Load,
    publish: Publish,
    report: Report,
    shared: Arc<Shared>,
    model: Preparation,
    /// The readiness last published, so that none is published twice in a row.
    published: Option<Readiness>,
    streams: HashMap<StreamId, Entry>,
    /// Streams with work, in the order they take turns. An id whose stream has since been answered is skipped.
    turns: VecDeque<StreamId>,
}

impl ModelThread {
    /// Reads messages and takes turns until every sender is gone. Returning drops everything the thread owns.
    fn run(mut self, inbox: Receiver<Message>) {
        let mut again = None;
        loop {
            // Everything already sent is read before the next turn, so a stream it makes ready goes ahead of the
            // stream whose turn just ended.
            while let Ok(message) = inbox.try_recv() {
                self.handle(message);
            }
            if let Some(id) = again.take() {
                self.turns.push_back(id);
            }
            match self.turns.pop_front() {
                Some(id) => again = self.turn(id),
                None => match inbox.recv() {
                    Ok(message) => self.handle(message),
                    Err(_) => return,
                },
            }
        }
    }

    fn handle(&mut self, message: Message) {
        match message {
            Message::Open {
                id,
                dictionary,
                reply,
                cancel,
            } => self.open(id, dictionary, reply, cancel),
            Message::Audio { id, samples } => {
                if let Some(entry) = self.streams.get_mut(&id)
                    && !matches!(entry.open.work, Work::Broken(_))
                {
                    entry.open.waiting.push(samples);
                    self.schedule(id);
                }
            }
            Message::Finish { id } => {
                if let Some(entry) = self.streams.get_mut(&id) {
                    entry.open.finished = true;
                    self.schedule(id);
                }
            }
            Message::Dropped { id } => self.answer(id, Err(TranscribeError::Cancelled)),
            Message::Prepare => self.prepare(),
        }
    }

    fn open(&mut self, id: StreamId, dictionary: DictionarySnapshot, reply: Reply, cancel: Cancel) {
        if let Preparation::Failed(failure) = self.model {
            // A stream never starts an attempt after a failure, so it would wait for nothing.
            reply(Err(TranscribeError::Unavailable(failure)));
            return;
        }
        self.streams.insert(
            id,
            Entry {
                open: Open {
                    cancel,
                    reply,
                    work: Work::Waiting(dictionary),
                    waiting: Waiting::default(),
                    finished: false,
                },
                scheduled: false,
            },
        );
    }

    /// Puts stream `id` in the line for a turn, unless it is there already.
    fn schedule(&mut self, id: StreamId) {
        if let Some(entry) = self.streams.get_mut(&id)
            && !entry.scheduled
        {
            entry.scheduled = true;
            self.turns.push_back(id);
        }
    }

    /// Stream `id`'s turn, as the module documentation says. Returns the id when the stream goes back in the line.
    /// Nothing runs when the stream is unknown (already answered), when it has been dropped (answered `Cancelled`
    /// now: its drop message is on its way, and no model work is done for a dropped stream), or when the model is
    /// not ready (answered `Unavailable`). The first attempt runs here if none was ever made.
    fn turn(&mut self, id: StreamId) -> Option<StreamId> {
        if self.streams.get(&id)?.open.cancel.is_cancelled() {
            self.answer(id, Err(TranscribeError::Cancelled));
            return None;
        }
        if let Preparation::NeverTried = self.model {
            // The stream stays in the table meanwhile, so a failure answers it with every other open stream.
            self.attempt();
        }
        let open = self.streams.remove(&id)?.open;
        let end = match &mut self.model {
            Preparation::Ready {
                recogniser,
                dictionaries,
            } => take_turn(open, &**recogniser, dictionaries),
            Preparation::Failed(failure) => {
                (open.reply)(Err(TranscribeError::Unavailable(*failure)));
                Err(Ended::Answered)
            }
            Preparation::NeverTried => unreachable!("an attempt ends ready or failed"),
        };
        match end {
            Ok((open, again)) => {
                // Back in the table, in the line exactly when the turn says it goes back.
                self.streams.insert(
                    id,
                    Entry {
                        open,
                        scheduled: again,
                    },
                );
                again.then_some(id)
            }
            Err(Ended::Answered) => None,
            Err(Ended::Panicked) => {
                self.lose_model();
                None
            }
        }
    }

    fn prepare(&mut self) {
        // Clear: an attempt that ended after this message was sent has answered it.
        if !self.shared.attempt_requested.load(Ordering::Acquire) {
            return;
        }
        match self.model {
            Preparation::Ready { .. } => self
                .shared
                .attempt_requested
                .store(false, Ordering::Release),
            Preparation::NeverTried | Preparation::Failed(_) => self.attempt(),
        }
    }

    /// One preparation attempt, as the module documentation says.
    fn attempt(&mut self) {
        if !matches!(
            self.model,
            Preparation::Failed(PrepareFailure::ModelMissing)
        ) {
            self.publish(Readiness::Preparing);
        }
        let outcome = (self.load)();
        // Cleared before the outcome is published, so a caller told of a failure can always start a new attempt.
        self.shared
            .attempt_requested
            .store(false, Ordering::Release);
        match outcome {
            Ok(recogniser) => {
                self.model = Preparation::Ready {
                    recogniser,
                    dictionaries: PreparedCache::new(),
                };
                self.publish(Readiness::Ready);
            }
            Err(failure) => self.fail(failure),
        }
    }

    /// After the recogniser panicked: the model is dropped, since its state can no longer be trusted, the panic is
    /// reported, and the engine is as after a failed attempt that says so (rulings E21, E27).
    fn lose_model(&mut self) {
        self.model = Preparation::NeverTried;
        (self.report)();
        self.fail(PrepareFailure::RecogniserPanicked);
    }

    /// Preparation has failed: published, and every open stream answered.
    fn fail(&mut self, failure: PrepareFailure) {
        self.model = Preparation::Failed(failure);
        self.publish(Readiness::Failed(failure));
        for (_, entry) in self.streams.drain() {
            (entry.open.reply)(Err(TranscribeError::Unavailable(failure)));
        }
        // Every id left in the line names a stream just answered.
        self.turns.clear();
    }

    fn publish(&mut self, readiness: Readiness) {
        if self.published != Some(readiness) {
            self.published = Some(readiness);
            (self.publish)(readiness);
        }
    }

    /// Answers stream `id` and forgets it, if it is open.
    fn answer(&mut self, id: StreamId, result: Result<String, TranscribeError>) {
        if let Some(entry) = self.streams.remove(&id) {
            (entry.open.reply)(result);
        }
    }
}

/// One turn of a stream with the loaded model ([`advance`]); the stream is answered when its transcription is
/// done, or when a chunk failed and `finish` has been called.
fn take_turn(open: Open, recogniser: &dyn Recognise, dictionaries: &mut PreparedCache) -> TurnEnd {
    let Open {
        cancel,
        reply,
        work,
        mut waiting,
        finished,
    } = open;
    let (stage, dictionary) = match work {
        Work::Waiting(snapshot) => (
            Stage::Appending(Transcription::recording()),
            dictionaries.prepare(&snapshot, recogniser.tokenizer()),
        ),
        Work::Transcribing { stage, dictionary } => (stage, dictionary),
        Work::Broken(error) if finished => {
            reply(Err(error));
            return Err(Ended::Answered);
        }
        // Not reached: a broken stream ignores audio, so only `finish` puts it in the line.
        broken @ Work::Broken(_) => {
            let open = Open {
                cancel,
                reply,
                work: broken,
                waiting,
                finished,
            };
            return Ok((open, false));
        }
    };
    let graph = dictionary.graph();
    let turned = advance(stage, &mut waiting, finished, |chunk| {
        recognise_chunk(recogniser, chunk, graph, &cancel)
    });
    let failure = match turned {
        Ok(Turned::Done(text)) => {
            reply(Ok(dictionary.restore_casing(&text)));
            return Err(Ended::Answered);
        }
        Ok(Turned::Going(stage)) => {
            let again = finished || !waiting.is_empty();
            let open = Open {
                cancel,
                reply,
                work: Work::Transcribing {
                    stage: *stage,
                    dictionary,
                },
                waiting,
                finished,
            };
            return Ok((open, again));
        }
        Err(error) => error,
    };
    match failure {
        ChunkError::Panicked => {
            reply(Err(TranscribeError::Failed(Failure::RecogniserPanicked)));
            Err(Ended::Panicked)
        }
        ChunkError::Recognition(error) => {
            let error = transcribe_error(error);
            if finished {
                reply(Err(error));
                return Err(Ended::Answered);
            }
            // The audio after a failed chunk is dropped unread; the answer waits for `finish`.
            waiting.clear();
            let open = Open {
                cancel,
                reply,
                work: Work::Broken(error),
                waiting,
                finished,
            };
            Ok((open, false))
        }
    }
}

/// One turn's work on a transcription, recognising at most one chunk: the waiting audio given a second at a time
/// until a chunk has been recognised or the audio has run out; then, once `finish` has been called and no audio
/// waits, the transcription ended, and if no chunk has been recognised yet, the next chunk that remains.
fn advance(
    stage: Stage,
    waiting: &mut Waiting,
    finished: bool,
    mut recognise: impl FnMut(&Chunk) -> Result<Vec<HeardWord>, ChunkError>,
) -> Result<Turned, ChunkError> {
    let recognised = Cell::new(false);
    let mut recognise = |chunk: &Chunk| {
        recognised.set(true);
        recognise(chunk)
    };
    let finishing = match stage {
        Stage::Appending(mut transcription) => {
            while !recognised.get()
                && let Some(piece) = waiting.piece(PIECE_SAMPLES)
            {
                transcription = transcription.append(&piece, &mut recognise)?;
            }
            if !finished || !waiting.is_empty() {
                return Ok(Turned::Going(Box::new(Stage::Appending(transcription))));
            }
            match transcription.end() {
                Step::Done(text) => return Ok(Turned::Done(text)),
                Step::More(finishing) => finishing,
            }
        }
        Stage::Finishing(finishing) => finishing,
    };
    if recognised.get() {
        return Ok(Turned::Going(Box::new(Stage::Finishing(finishing))));
    }
    Ok(match finishing.step(&mut recognise)? {
        Step::Done(text) => Turned::Done(text),
        Step::More(finishing) => Turned::Going(Box::new(Stage::Finishing(finishing))),
    })
}

/// One chunk's words from the recogniser, with the stream's cancellation checked first and a panic caught.
fn recognise_chunk(
    recogniser: &dyn Recognise,
    chunk: &Chunk,
    graph: Option<&BiasGraph>,
    cancel: &Cancel,
) -> Result<Vec<HeardWord>, ChunkError> {
    // Checked here as well as inside the recogniser, so that no recogniser can do work for a dropped stream.
    cancel.check().map_err(ChunkError::Recognition)?;
    // Asserting unwind safety is sound because a recogniser that panicked is dropped without being called again,
    // so whatever state the panic left it in is never seen.
    match panic::catch_unwind(AssertUnwindSafe(|| {
        recogniser.chunk_words(chunk, graph, cancel)
    })) {
        Ok(words) => words.map_err(ChunkError::Recognition),
        Err(_) => Err(ChunkError::Panicked),
    }
}

/// What a stream answers when a chunk's recognition failed.
fn transcribe_error(error: RecogniseError) -> TranscribeError {
    match error {
        RecogniseError::Cancelled => TranscribeError::Cancelled,
        RecogniseError::Failed(failure) => TranscribeError::Failed(failure),
    }
}
