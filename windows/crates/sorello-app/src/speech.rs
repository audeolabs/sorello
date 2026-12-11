//! The speech engine, joined: the model found through `sorello-model` and loaded by `sorello-engine`, the
//! dictionary given the model's vocabulary, readiness forwarded, and the session's speech port over `Engine`.

use std::io;
use std::sync::Arc;

use sorello_core::{
    Diagnostics, EngineFailure, EngineReadiness, Speech, SpeechFailure, SpeechStream,
    TranscriptReply,
};
use sorello_dictionary::{App, AppId, DictionaryStore};
use sorello_engine::{
    Engine, Model, ModelOptions, PrepareFailure, Readiness, Recognise, TranscribeError,
};
use sorello_model::{ModelStore, OpenError};

use crate::diagnostics::AppDiagnostic;
use crate::platform::FrontApps;

/// What the engine runs for each loaded model. The app runs the model itself ([`run_model`]); a test wraps it,
/// through `simulated::start_with_recogniser`, to make a recogniser panic on demand (ruling E27).
pub(crate) type MakeRecogniser = Box<dyn Fn(Model) -> Box<dyn Recognise> + Send>;

/// The app's recogniser: the model itself.
pub(crate) fn run_model(model: Model) -> Box<dyn Recognise> {
    Box::new(model)
}

/// Starts the engine's model thread. Each preparation opens the installed model afresh (so a download that has just
/// finished is found), loads it with `options`, gives the dictionary the model's vocabulary, and runs what
/// `recogniser` makes of it. `readiness` hears every change, on the model thread, and must not wait.
pub(crate) fn start_engine(
    models: Arc<ModelStore>,
    dictionary: Arc<DictionaryStore>,
    options: ModelOptions,
    recogniser: MakeRecogniser,
    mut readiness: impl FnMut(EngineReadiness) + Send + 'static,
    diagnostics: Diagnostics,
) -> io::Result<Engine> {
    let loader_diagnostics = diagnostics.clone();
    Engine::start(
        move || {
            let export = models.open().map_err(|error| match error {
                OpenError::Missing => PrepareFailure::ModelMissing,
                OpenError::Damaged => PrepareFailure::ModelCorrupt,
                OpenError::Invalid(_) | OpenError::Unreadable(_) => PrepareFailure::LoadFailed,
            })?;
            let model = Model::load(&export, options).map_err(|_| {
                loader_diagnostics.record(AppDiagnostic::ModelRefused);
                PrepareFailure::LoadFailed
            })?;
            dictionary.adopt_tokenizer(Arc::clone(model.tokenizer()));
            Ok(recogniser(model))
        },
        move |state| {
            readiness(match state {
                Readiness::Preparing => EngineReadiness::Preparing,
                Readiness::Ready => EngineReadiness::Ready,
                Readiness::Failed(failure) => EngineReadiness::Failed(engine_failure(failure)),
            })
        },
        move || diagnostics.record(AppDiagnostic::RecogniserPanicked),
    )
}

/// The session's word for why the engine is not ready. One to one.
pub(crate) const fn engine_failure(failure: PrepareFailure) -> EngineFailure {
    match failure {
        PrepareFailure::ModelMissing => EngineFailure::ModelMissing,
        PrepareFailure::ModelCorrupt => EngineFailure::ModelCorrupt,
        PrepareFailure::LoadFailed => EngineFailure::LoadFailed,
        PrepareFailure::RecogniserPanicked => EngineFailure::RecogniserPanicked,
    }
}

/// The session's word for why a stream gave no text. One to one.
const fn speech_failure(error: TranscribeError) -> SpeechFailure {
    match error {
        TranscribeError::Unavailable(failure) => {
            SpeechFailure::EngineUnavailable(engine_failure(failure))
        }
        TranscribeError::Cancelled => SpeechFailure::Cancelled,
        TranscribeError::Failed(_) => SpeechFailure::Failed,
    }
}

/// The session's speech port: one engine stream per dictation, biased by the dictionary's words for the app in
/// front when the stream opens.
pub(crate) struct SpeechPort {
    pub(crate) engine: Engine,
    pub(crate) dictionary: Arc<DictionaryStore>,
    pub(crate) front_app: Box<dyn FrontApps>,
    /// Hears each app read in front (ruling A15), on the session's thread; it must not wait.
    pub(crate) seen: Box<dyn FnMut(App) + Send>,
}

impl Speech for SpeechPort {
    fn open(&mut self, reply: TranscriptReply) -> Box<dyn SpeechStream> {
        // Read once, here (ruling S7). An executable name the dictionary cannot use is no app.
        let app = self
            .front_app
            .read()
            .and_then(|front| AppId::new(&front.executable).map(|id| App::new(id, &front.name)));
        if let Some(app) = &app {
            (self.seen)(app.clone());
        }
        let snapshot = self.dictionary.snapshot(app.as_ref().map(App::id));
        Box::new(StreamPort(self.engine.open(snapshot, move |result| {
            reply.send(result.map_err(speech_failure));
        })))
    }
}

/// One dictation's engine stream. Dropping it drops the engine's stream, which cancels it and answers the reply.
struct StreamPort(sorello_engine::Stream);

impl SpeechStream for StreamPort {
    fn append(&mut self, samples: &[f32]) {
        self.0.append(samples);
    }

    fn finish(&mut self) {
        self.0.finish();
    }
}
