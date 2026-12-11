//! Playing a Run Log recording. [`Player`] decides everything (one recording at a time, what is reported and in
//! which order); an [`AudioOut`] only plays one buffer to its end or until told to stop. The Win32 one is waveOut.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::{self, JoinHandle};

/// The rate recordings are kept and played at, in samples per second, one channel.
pub const SAMPLE_RATE: u32 = 16_000;

/// The recording as 16-bit PCM: each sample clamped to [-1, 1], scaled by 32767 and rounded half away from zero.
/// NaN becomes 0.
pub fn to_pcm16(samples: &[f32]) -> Vec<i16> {
    samples
        .iter()
        .map(|&s| {
            if s.is_nan() {
                0
            } else {
                // In range after the clamp, so the cast cannot saturate.
                (s.clamp(-1.0, 1.0) * 32767.0).round() as i16
            }
        })
        .collect()
}

/// How a playback that reached the device ended.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PlayEnd {
    /// Every sample was played.
    Finished,
    /// It was stopped first.
    Stopped,
}

/// Why a recording could not be played.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PlaybackFailure {
    /// There is no output device.
    NoDevice,
    /// The recording is longer than one buffer can hold.
    TooLong,
    /// No thread could be started to play it.
    NoThread,
    /// The system refused, with this error number (an `MMSYSERR_*` or `WAVERR_*` for waveOut).
    System(u32),
}

impl PlaybackFailure {
    /// The failure an `MMRESULT` other than `MMSYSERR_NOERROR` means: `MMSYSERR_BADDEVICEID` (2) and
    /// `MMSYSERR_NODRIVER` (6), from `mmsystem.h`, are `NoDevice`; anything else is `System`.
    pub fn from_mmresult(code: u32) -> PlaybackFailure {
        match code {
            2 | 6 => PlaybackFailure::NoDevice,
            other => PlaybackFailure::System(other),
        }
    }
}

/// What a playback reports, in order: `Started` once the device has the samples (never for a playback that failed or
/// was stopped before that), then exactly one of `Finished`, `Stopped` or `Failed`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PlaybackReport {
    /// The device is playing it.
    Started,
    /// It played to its end.
    Finished,
    /// It was stopped: by [`Player::stop`], by another playback, or by dropping the player.
    Stopped,
    /// It could not be played, or the device failed while playing.
    Failed(PlaybackFailure),
}

/// What plays one buffer. Implemented over waveOut on Windows and by fakes in tests.
pub trait AudioOut: Send + Sync + 'static {
    /// Plays `pcm` (mono, [`SAMPLE_RATE`]) on the default output device, blocking until it has played or `stop` has
    /// been seen set. Calls `started` once, when the device has accepted the samples. Takes the samples so that a
    /// device that never gives them back can be left holding them. Checks `stop` often enough that a stop takes
    /// effect within about 50 ms.
    fn play(
        &self,
        pcm: Vec<i16>,
        stop: &AtomicBool,
        started: &mut dyn FnMut(),
    ) -> Result<PlayEnd, PlaybackFailure>;
}

/// Where a playback sends its reports. Called on the playback's own thread.
pub type ReportSink = Box<dyn FnMut(PlaybackReport) + Send>;

struct Current {
    stop: Arc<AtomicBool>,
    thread: JoinHandle<()>,
}

/// Plays recordings one at a time, each on a thread of its own.
pub struct Player {
    out: Arc<dyn AudioOut>,
    current: Mutex<Option<Current>>,
}

impl Player {
    /// A player that plays through `out`.
    pub fn new(out: Arc<dyn AudioOut>) -> Player {
        Player {
            out,
            current: Mutex::new(None),
        }
    }

    /// Plays `samples` (mono, [`SAMPLE_RATE`], as stored), stopping the recording playing now, if any. Returns at
    /// once. The stopped one's last report comes before this one's first, and the device is never open for two at
    /// a time.
    pub fn play(&self, samples: Vec<f32>, report: ReportSink) {
        let mut current = self.current.lock().unwrap_or_else(PoisonError::into_inner);
        let previous = current.take().map(|previous| {
            previous.stop.store(true, Ordering::SeqCst);
            previous.thread
        });
        let stop = Arc::new(AtomicBool::new(false));
        let out = Arc::clone(&self.out);
        let thread_stop = Arc::clone(&stop);
        // The sink is shared with this thread only so that a failure to start the thread can still be reported.
        let sink = Arc::new(Mutex::new(Some(report)));
        let thread_sink = Arc::clone(&sink);
        let spawned = thread::Builder::new()
            .name("sorello-playback".into())
            .spawn(move || {
                if let Some(previous) = previous {
                    // A panic on the previous thread has already ended it; there is nothing to recover.
                    let _ = previous.join();
                }
                let Some(mut report) = thread_sink
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .take()
                else {
                    return;
                };
                let end = play_one(out.as_ref(), &samples, &thread_stop, &mut report);
                report(end);
            });
        match spawned {
            Ok(thread) => *current = Some(Current { stop, thread }),
            // The stopped playback's thread, if any, was handed to the closure that was not run, and so is detached;
            // its stop is already set, so it ends by itself.
            Err(_) => {
                if let Some(mut report) = sink.lock().unwrap_or_else(PoisonError::into_inner).take()
                {
                    report(PlaybackReport::Failed(PlaybackFailure::NoThread));
                }
            }
        }
    }

    /// Stops the recording playing now, if any. Returns at once; its `Stopped` report follows.
    pub fn stop(&self) {
        if let Some(current) = self
            .current
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()
        {
            current.stop.store(true, Ordering::SeqCst);
        }
    }
}

/// One playback, start to end: the report it ends with.
fn play_one(
    out: &dyn AudioOut,
    samples: &[f32],
    stop: &AtomicBool,
    report: &mut ReportSink,
) -> PlaybackReport {
    if stop.load(Ordering::SeqCst) {
        return PlaybackReport::Stopped;
    }
    // waveOut's buffer length is a u32 count of bytes.
    if samples.len() > (u32::MAX / 2) as usize {
        return PlaybackReport::Failed(PlaybackFailure::TooLong);
    }
    let pcm = to_pcm16(samples);
    match out.play(pcm, stop, &mut || report(PlaybackReport::Started)) {
        Ok(PlayEnd::Finished) => PlaybackReport::Finished,
        Ok(PlayEnd::Stopped) => PlaybackReport::Stopped,
        Err(failure) => PlaybackReport::Failed(failure),
    }
}

impl Drop for Player {
    /// Stops the recording playing now and waits for its thread to end, so no sample is played after the player is
    /// gone.
    fn drop(&mut self) {
        let current = self
            .current
            .get_mut()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        if let Some(current) = current {
            current.stop.store(true, Ordering::SeqCst);
            let _ = current.thread.join();
        }
    }
}
