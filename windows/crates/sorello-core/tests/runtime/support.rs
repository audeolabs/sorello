//! Short ways to play the adapters' parts.

use sorello_core::testkit::{CaptureProbe, Rig, StreamProbe};
use sorello_core::{AudioChunk, InsertionTicket, RecordingFeed, Trigger};

/// `seconds` of 16 kHz audio at a constant level, its last sample heard at `at`.
pub fn chunk(rig: &Rig, seconds: f64, at: f64) -> AudioChunk {
    AudioChunk {
        samples: vec![0.1; (seconds * 16_000.0).round() as usize],
        time: rig.at(at),
    }
}

/// The probes of one dictation's capture handle and stream.
pub struct Probes {
    pub handle: CaptureProbe,
    pub stream: StreamProbe,
}

impl Probes {
    /// Whether the runtime let go of both.
    pub fn released(&self) -> bool {
        self.handle.dropped() && self.stream.dropped()
    }
}

/// `trigger` at `seconds` begins a dictation, whose capture then starts; pumped 0.05 s later. Returns its feed and
/// probes.
pub fn begin_recording(rig: &mut Rig, trigger: Trigger, seconds: f64) -> (RecordingFeed, Probes) {
    rig.trigger(trigger, seconds);
    let start = rig
        .capture
        .take_start()
        .expect("the trigger began a dictation");
    let stream = rig
        .speech
        .stream(rig.speech.opened() - 1)
        .expect("its stream was opened");
    let feed = start.feed.started();
    rig.pump(seconds + 0.05);
    (
        feed,
        Probes {
            handle: start.handle,
            stream,
        },
    )
}

/// A toggle dictation of `audio` seconds, begun at `seconds`, stopped, and its capture ended: it is transcribing.
pub fn record_toggle(rig: &mut Rig, seconds: f64, audio: f64) -> Probes {
    let (feed, probes) = begin_recording(rig, Trigger::TogglePressed, seconds);
    feed.audio(chunk(rig, audio, seconds + audio));
    rig.trigger(Trigger::TogglePressed, seconds + audio);
    feed.end();
    rig.pump(seconds + audio + 0.1);
    probes
}

/// The transcript arrives for the dictation, pumped at `seconds`.
pub fn transcript(rig: &mut Rig, probes: &Probes, text: &str, seconds: f64) {
    probes
        .stream
        .take_reply()
        .expect("an unanswered reply")
        .send(Ok(text.to_owned()));
    rig.pump(seconds);
}

/// The ticket the inserter was handed next.
pub fn ticket(rig: &Rig) -> InsertionTicket {
    rig.inserter.take().expect("a ticket")
}

/// Whether a diagnostic line containing every part was recorded.
pub fn recorded(rig: &Rig, parts: &[&str]) -> bool {
    rig.diagnostics
        .lines()
        .iter()
        .any(|line| parts.iter().all(|part| line.contains(part)))
}
