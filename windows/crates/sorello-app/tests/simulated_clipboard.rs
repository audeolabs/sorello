//! The simulated platform's clipboard keeps the real one's order (ruling A35): a copy runs on the simulated
//! inserter's line, after whatever is under way there, and is answered on that line's thread; one still waiting
//! when the inserter stops is answered as not copied. So a composition test of a copy during a paste or at quit sees
//! what `sorello-win-insertion` does.

use std::sync::mpsc::{Receiver, channel};
use std::thread;
use std::time::Duration;

use sorello_app::simulated::simulated;
use sorello_win_insertion::{CopyDone, NotCopied};

const PATIENCE: Duration = Duration::from_secs(5);

/// A copy's answer, and the name of the thread it came on.
type Answer = (Option<String>, Result<(), NotCopied>);

/// A copy's `done` that reports the result and the thread it was answered on.
fn answer() -> (CopyDone, Receiver<Answer>) {
    let (sender, answers) = channel();
    (
        Box::new(move |result| {
            let _ = sender.send((thread::current().name().map(str::to_owned), result));
        }),
        answers,
    )
}

#[test]
fn a_copy_waits_its_turn_on_the_inserters_line_and_one_left_when_it_stops_is_not_copied() {
    let (platform, simulation) = simulated(None);
    // The first copy holds the line until the test lets it go, as a paste and its restore would: its `done` waits,
    // which a real caller's must not, so that the second copy has something to wait behind.
    let (holding, held) = channel::<()>();
    let (first_answer, first_answers) = channel();
    let first: CopyDone = Box::new(move |result| {
        let _ = first_answer.send((thread::current().name().map(str::to_owned), result));
        let _ = held.recv_timeout(PATIENCE);
    });
    let (second, second_answers) = answer();
    platform.clipboard.copy("First words".to_owned(), first);
    platform.clipboard.copy("Second words".to_owned(), second);

    let (thread_name, result) = first_answers
        .recv_timeout(PATIENCE)
        .expect("the first copy was not answered");
    assert_eq!(result, Ok(()));
    assert_eq!(
        thread_name.as_deref(),
        Some("simulated-insertion"),
        "answered on the caller's thread, not the inserter's"
    );
    assert!(
        second_answers
            .recv_timeout(Duration::from_millis(200))
            .is_err(),
        "the second copy did not wait behind the first"
    );

    // The platform goes, and the inserter with it, while the second copy still waits: it is not copied.
    let release = thread::spawn(move || {
        thread::sleep(Duration::from_millis(200));
        let _ = holding.send(());
    });
    drop(platform);
    let _ = release.join();
    let (_, result) = second_answers
        .recv_timeout(PATIENCE)
        .expect("the second copy was not answered");
    assert_eq!(result, Err(NotCopied));
    assert!(second_answers.try_recv().is_err(), "answered twice");
    assert_eq!(simulation.copied(), ["First words"]);
}
