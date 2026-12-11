//! Dividing one step's output among threads, so that the result never depends on how many there are.
//!
//! Every parallel step of the engine goes through [`Pool::split`]: the output is cut into contiguous parts by the
//! rule of part 1, 6.5, and each part is computed whole by one thread with the same kernel call a single thread
//! would make. A kernel computes each output element within one call, never across parts, so the bits are the same
//! for any thread count and any assignment of parts to threads (part 1, 6.5; part 2, 5; part 3, 8.4).
//!
//! The threads are scoped to the step (`std::thread::scope`): there is no unsafe code, no thread outlives the data
//! it borrows, and the pool holds nothing between steps. There are more parts than threads, taken from a shared
//! queue, so a slower core (an efficiency core) holds up the step by one part at most.

use std::num::NonZeroUsize;
use std::ops::Range;
use std::sync::Mutex;
use std::thread;

use sorello_kernels::Split;

/// How many parts each thread's share is cut into, so threads that finish early take more.
const PARTS_PER_THREAD: usize = 4;

/// The engine's threads for one model: a count, and the way work is divided among them.
#[derive(Debug)]
pub(crate) struct Pool {
    threads: NonZeroUsize,
}

impl Pool {
    /// A pool of `threads` threads, the calling thread among them.
    pub(crate) fn new(threads: NonZeroUsize) -> Pool {
        Pool { threads }
    }

    /// Computes `output` in parts: `work(range, part)` is called once for each contiguous part, where `range` is
    /// the part's units (rows) within the whole output, and every unit is in exactly one part. Parts run on up to
    /// the pool's thread count at once, the calling thread included. Returns the error of the earliest part that
    /// failed, if any; all parts run either way.
    ///
    /// If the system refuses a thread, its share is taken by the others: the result is the same.
    pub(crate) fn split<S, E>(
        &self,
        output: S,
        work: impl Fn(Range<usize>, S) -> Result<(), E> + Sync,
    ) -> Result<(), E>
    where
        S: Split,
        E: Send,
    {
        let units = output.units();
        let threads = self.threads.get().min(units);
        if threads <= 1 {
            return work(0..units, output);
        }
        let mut parts = Vec::new();
        let mut rest = output;
        for range in ranges(units, threads * PARTS_PER_THREAD) {
            let (part, tail) = rest.split_at(range.len());
            parts.push((range, part));
            rest = tail;
        }
        let queue = Mutex::new(parts.into_iter());
        let failure: Mutex<Option<(usize, E)>> = Mutex::new(None);
        let run = || {
            loop {
                let next = match queue.lock() {
                    Ok(mut queue) => queue.next(),
                    Err(_) => None,
                };
                let Some((range, part)) = next else {
                    break;
                };
                let start = range.start;
                if let Err(error) = work(range, part)
                    && let Ok(mut failure) = failure.lock()
                    && failure.as_ref().is_none_or(|(first, _)| start < *first)
                {
                    *failure = Some((start, error));
                }
            }
        };
        thread::scope(|scope| {
            for _ in 1..threads {
                // A thread the system refuses leaves its parts in the queue for the others.
                let _ = thread::Builder::new().spawn_scoped(scope, run);
            }
            run();
        });
        match failure.into_inner() {
            Ok(Some((_, error))) => Err(error),
            _ => Ok(()),
        }
    }
}

/// `units` cut into `parts` contiguous ranges by the rule of part 1, 6.5: range `i` holds `units / parts` units,
/// plus one more when `i < units % parts`, and they follow each other from 0. Empty ranges are left out.
pub(crate) fn ranges(units: usize, parts: usize) -> Vec<Range<usize>> {
    let parts = parts.max(1);
    let (size, extra) = (units / parts, units % parts);
    let mut start = 0;
    let mut ranges = Vec::with_capacity(parts);
    for i in 0..parts {
        let length = size + usize::from(i < extra);
        if length > 0 {
            ranges.push(start..start + length);
        }
        start += length;
    }
    ranges
}

#[cfg(test)]
mod tests {
    use super::*;
    use sorello_kernels::MatrixMut;

    /// The rule of part 1, 6.5, on the cases its text gives.
    #[test]
    fn ranges_follow_the_specification() {
        assert_eq!(ranges(10, 3), vec![0..4, 4..7, 7..10]);
        assert_eq!(ranges(2, 4), vec![0..1, 1..2]);
        assert_eq!(ranges(0, 4), Vec::<Range<usize>>::new());
        assert_eq!(ranges(188, 1), vec![0..188]);
    }

    /// Every row is computed exactly once, whatever the thread count.
    #[test]
    fn every_row_is_computed_once_at_any_thread_count() {
        for threads in 1..=9 {
            for rows in [0, 1, 2, 7, 64, 188] {
                let mut data = vec![0.0f32; rows * 3];
                let output = MatrixMut::new(&mut data, rows, 3).unwrap_or_else(|e| panic!("{e}"));
                let pool = Pool::new(NonZeroUsize::new(threads).unwrap_or(NonZeroUsize::MIN));
                let result: Result<(), ()> = pool.split(output, |range, mut part| {
                    for (offset, row) in range.enumerate() {
                        if let Some(values) = part.row_mut(offset) {
                            for value in values {
                                *value += row as f32 + 1.0;
                            }
                        }
                    }
                    Ok(())
                });
                assert_eq!(result, Ok(()));
                let expected: Vec<f32> = (0..rows).flat_map(|row| [row as f32 + 1.0; 3]).collect();
                assert_eq!(data, expected, "{threads} threads, {rows} rows");
            }
        }
    }

    /// The earliest failing part's error is the one returned.
    #[test]
    fn the_earliest_failure_is_reported() {
        let mut data = vec![0.0f32; 100];
        let output = MatrixMut::new(&mut data, 100, 1).unwrap_or_else(|e| panic!("{e}"));
        let pool = Pool::new(NonZeroUsize::new(4).unwrap_or(NonZeroUsize::MIN));
        let result = pool.split(output, |range, _| {
            if range.end > 50 {
                Err(range.start)
            } else {
                Ok(())
            }
        });
        let first = ranges(100, 16)
            .into_iter()
            .find(|range| range.end > 50)
            .map(|range| range.start);
        assert_eq!(result.err(), first);
    }
}
