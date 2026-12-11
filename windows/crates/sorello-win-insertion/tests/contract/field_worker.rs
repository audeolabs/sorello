//! The field thread: reads run there, the caller waits only until the deadline, and the thread holds one field.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use sorello_core::InsertionContext;
use sorello_win_insertion::field::{
    CONTROL_TYPE_EDIT, FieldSource, FieldWorker, FocusedFacts, FrontProcesses, ReadOnly, Selection,
    Side,
};
use sorello_win_insertion::limits::THREAD_STOP_LIMIT;
use sorello_win_insertion::{FieldReader, SystemClock};

const FRONT: FrontProcesses = FrontProcesses {
    window_pid: 42,
    content_pid: None,
};

/// A field whose first capture takes `first_capture`; counts the calls it gets.
struct Slow {
    first_capture: Duration,
    captures: Arc<AtomicUsize>,
    texts: Arc<AtomicUsize>,
}

impl FieldSource for Slow {
    type Field = u32;

    fn capture(&mut self) -> Option<(FocusedFacts, u32)> {
        if self.captures.fetch_add(1, Ordering::SeqCst) == 0 {
            thread::sleep(self.first_capture);
        }
        let facts = FocusedFacts {
            pid: 42,
            control_type: CONTROL_TYPE_EDIT,
            is_password: Some(false),
            has_text_pattern: true,
            value_read_only: None,
        };
        Some((facts, 0))
    }

    fn selection(&mut self, _field: &mut u32) -> Selection {
        Selection::One(ReadOnly::No)
    }

    fn still_focused(&mut self, _field: &u32) -> bool {
        true
    }

    fn side(&mut self, _field: &u32, side: Side) -> Option<Vec<u16>> {
        self.texts.fetch_add(1, Ordering::SeqCst);
        Some(match side {
            Side::Before => "ab".encode_utf16().collect(),
            Side::After => vec![],
        })
    }

    fn same_selection(&mut self, _field: &u32) -> bool {
        true
    }
}

fn worker(first_capture: Duration) -> (FieldWorker, Arc<AtomicUsize>, Arc<AtomicUsize>) {
    let captures = Arc::new(AtomicUsize::new(0));
    let texts = Arc::new(AtomicUsize::new(0));
    let source = Slow {
        first_capture,
        captures: Arc::clone(&captures),
        texts: Arc::clone(&texts),
    };
    let worker = FieldWorker::start(move || Some(source), Arc::new(SystemClock)).unwrap();
    (worker, captures, texts)
}

#[test]
fn a_read_gives_the_context_and_a_token_that_confirms_until_released() {
    let (worker, _, _) = worker(Duration::ZERO);
    let read = worker.read(FRONT).unwrap();
    assert_eq!(
        read.context,
        InsertionContext {
            before: Some("ab".into()),
            after: Some(String::new())
        }
    );
    assert!(worker.confirm(&read.token, true));
    let number = read.token.get();
    worker.release(read.token);
    assert!(!worker.confirm(
        &sorello_win_insertion::field::FieldToken::new(number),
        false
    ));
}

#[test]
fn a_new_read_replaces_the_field_held() {
    let (worker, _, _) = worker(Duration::ZERO);
    let first = worker.read(FRONT).unwrap();
    let second = worker.read(FRONT).unwrap();
    assert_ne!(first.token, second.token);
    assert!(!worker.confirm(&first.token, false));
    assert!(worker.confirm(&second.token, false));
}

#[test]
fn a_hung_provider_is_abandoned_at_the_deadline_and_its_work_goes_no_further() {
    let (worker, captures, texts) = worker(Duration::from_millis(600));
    let started = Instant::now();
    assert!(worker.read(FRONT).is_none());
    let waited = started.elapsed();
    assert!(
        waited >= Duration::from_millis(300) && waited < Duration::from_millis(550),
        "{waited:?}"
    );
    thread::sleep(Duration::from_millis(400));
    assert_eq!(
        texts.load(Ordering::SeqCst),
        0,
        "no text was requested after the deadline"
    );
    assert!(
        worker.read(FRONT).is_some(),
        "the next read works once the provider answers"
    );
    assert_eq!(captures.load(Ordering::SeqCst), 2);
}

#[test]
fn without_a_source_nothing_is_read_and_nothing_confirms() {
    let worker = FieldWorker::start(|| None::<Slow>, Arc::new(SystemClock)).unwrap();
    assert!(worker.read(FRONT).is_none());
    assert!(!worker.confirm(&sorello_win_insertion::field::FieldToken::new(1), false));
}

#[test]
fn dropping_the_worker_does_not_wait_for_a_hung_provider_past_the_stop_limit() {
    let (worker, _, _) = worker(Duration::from_secs(4));
    assert!(worker.read(FRONT).is_none());
    let started = Instant::now();
    drop(worker);
    let waited = started.elapsed();
    assert!(
        waited >= THREAD_STOP_LIMIT && waited < THREAD_STOP_LIMIT + Duration::from_millis(500),
        "{waited:?}"
    );
}

#[test]
fn dropping_an_idle_worker_joins_its_thread_at_once() {
    let (worker, _, _) = worker(Duration::ZERO);
    assert!(worker.read(FRONT).is_some());
    let started = Instant::now();
    drop(worker);
    assert!(started.elapsed() < Duration::from_millis(200));
}
