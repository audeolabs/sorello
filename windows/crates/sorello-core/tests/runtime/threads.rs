//! 4i across real threads: a capture's audio comes from its own thread while the stop comes from another, and the
//! real loop runs on a third. Every chunk the capture thread handed over, the tail after the stop included, reaches
//! the stream before the stream is finished. Threads are needed here because the ordering being checked is between
//! threads; every wait is bounded.

use std::thread;
use std::time::{Duration, Instant};

use sorello_core::testkit::Rig;
use sorello_core::{AudioChunk, Trigger};

fn eventually(limit: Duration, condition: impl Fn() -> bool) -> bool {
    let deadline = Instant::now() + limit;
    while Instant::now() < deadline {
        if condition() {
            return true;
        }
        thread::yield_now();
    }
    condition()
}

const CHUNK: usize = 160;

#[test]
fn r4i_every_chunk_from_the_capture_thread_reaches_the_stream_before_it_is_finished() {
    let Rig {
        runtime,
        capture,
        speech,
        ..
    } = Rig::new();
    let session_handle = runtime.handle();
    let session = thread::spawn(move || runtime.run());

    session_handle.trigger(Trigger::TogglePressed, Instant::now());
    assert!(eventually(Duration::from_secs(2), || capture.starts() == 1));
    let start = capture.take_start().expect("a start");
    let stops = start.handle.clone();
    let adapter = thread::spawn(move || {
        let feed = start.feed.started();
        let mut sent = 0;
        // Audio until the session asks the capture to stop (bounded, in case it never does).
        while stops.stops() == 0 && sent < 20_000 {
            feed.audio(AudioChunk {
                samples: vec![0.5; CHUNK],
                time: Instant::now(),
            });
            sent += 1;
        }
        // The converter's tail, after the stop, then the end.
        for _ in 0..64 {
            feed.audio(AudioChunk {
                samples: vec![0.5; CHUNK],
                time: Instant::now(),
            });
            sent += 1;
        }
        feed.end();
        sent
    });

    let stream = speech.stream(0).expect("the stream");
    assert!(eventually(Duration::from_secs(2), || stream
        .appended()
        .len()
        >= 100 * CHUNK));
    session_handle.trigger(Trigger::TogglePressed, Instant::now());
    let sent = adapter.join().expect("the capture thread did not panic");
    assert!(eventually(Duration::from_secs(2), || stream.finishes() == 1));
    assert_eq!(
        stream.appended().len(),
        sent * CHUNK,
        "every chunk, the tail included, before the finish"
    );

    session_handle.shutdown();
    session.join().expect("the session thread did not panic");
}
