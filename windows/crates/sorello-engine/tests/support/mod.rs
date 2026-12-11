//! What the engine's contract tests share: the golden data and the model (from the environment, skipped loudly
//! when absent), a probe that records everything, and exact comparison. Each test file uses a subset.
#![allow(dead_code)]

pub mod fake;
pub mod golden;
pub mod recorder;

use std::io::Write;
use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError, Weak};

use sorello_engine::{ExportSource, Model, ModelOptions, Precision, Tier};

/// The threads the tests' models use. Results never depend on it; the thread-count tests vary it themselves.
pub const THREADS: usize = 4;

/// A directory named by `variable`, or `None` after saying loudly that `test` is skipped. With
/// `SORELLO_REQUIRE_GOLDEN` set, a missing variable fails the test instead, so a full check cannot pass by skipping.
fn directory(variable: &str, test: &str) -> Option<PathBuf> {
    match std::env::var_os(variable) {
        Some(directory) => Some(PathBuf::from(directory)),
        None if std::env::var_os("SORELLO_REQUIRE_GOLDEN").is_some() => {
            panic!("{test}: SORELLO_REQUIRE_GOLDEN is set but {variable} is not")
        }
        None => {
            // Written to the stderr handle itself, not through `eprintln!`, which the test harness captures and
            // hides for a passing test.
            let _ = writeln!(
                std::io::stderr(),
                "\n*** SKIPPED {test}: {variable} is not set ***\n"
            );
            None
        }
    }
}

/// The golden data, `SORELLO_GOLDEN_DIR` (`docs/engine/README.md` says what it holds).
pub fn golden_dir(test: &str) -> Option<PathBuf> {
    directory("SORELLO_GOLDEN_DIR", test)
}

/// The pinned export's `compat/` directory, `SORELLO_MODEL_DIR` (ruling M2).
pub fn model_dir(test: &str) -> Option<PathBuf> {
    directory("SORELLO_MODEL_DIR", test)
}

/// The verified export in `dir`, through `sorello-model` and the engine's own adapter for it, exactly as the app
/// loads the model: every file checked against the app's bundled pin.
fn export(dir: &Path) -> Box<dyn ExportSource> {
    let export = sorello_model::Export::open(dir, &sorello_model::Pin::bundled())
        .unwrap_or_else(|error| panic!("the export in SORELLO_MODEL_DIR does not open: {error:?}"));
    Box::new(export)
}

/// The model at `tier` and `precision` with [`THREADS`] threads, loaded once per test binary and kept for its
/// life, or `None` (skipped loudly) without `SORELLO_MODEL_DIR`. At most one per tier and precision is kept, four in
/// all where NEON runs (two tiers, two precisions), about 130 MB each.
pub fn model(test: &str, tier: Tier, precision: Precision) -> Option<&'static Model> {
    type Kept = Vec<((Tier, Precision), &'static Model)>;
    static KEPT: Mutex<Kept> = Mutex::new(Vec::new());
    let dir = model_dir(test)?;
    let mut kept = KEPT.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some((_, model)) = kept.iter().find(|(key, _)| *key == (tier, precision)) {
        return Some(model);
    }
    let model: &'static Model = Box::leak(Box::new(load(test, &dir, tier, precision, THREADS)));
    kept.push(((tier, precision), model));
    Some(model)
}

/// As [`model`], with `threads` threads. Not kept: the model is freed once the last test holding it lets it go, so
/// the thread-count tests do not hold a model per count for the rest of the run. Tests running at the same time
/// share one load of each.
pub fn model_with(
    test: &str,
    tier: Tier,
    precision: Precision,
    threads: usize,
) -> Option<Arc<Model>> {
    type Shared = Vec<((Tier, Precision, usize), Weak<Model>)>;
    static SHARED: Mutex<Shared> = Mutex::new(Vec::new());
    let dir = model_dir(test)?;
    let mut shared = SHARED.lock().unwrap_or_else(PoisonError::into_inner);
    shared.retain(|(_, model)| model.strong_count() > 0);
    let key = (tier, precision, threads);
    if let Some(model) = shared
        .iter()
        .find(|(k, _)| *k == key)
        .and_then(|(_, model)| model.upgrade())
    {
        return Some(model);
    }
    let model = Arc::new(load(test, &dir, tier, precision, threads));
    shared.push((key, Arc::downgrade(&model)));
    Some(model)
}

/// Loads the pinned export in `dir` with the options given, or fails `test`.
fn load(test: &str, dir: &Path, tier: Tier, precision: Precision, threads: usize) -> Model {
    let options = ModelOptions {
        tier,
        precision,
        threads: NonZeroUsize::new(threads).unwrap_or(NonZeroUsize::MIN),
    };
    Model::load(export(dir).as_ref(), options)
        .unwrap_or_else(|error| panic!("{test}: the pinned model does not load: {error}"))
}

/// Both precisions, the app's default first (ruling E13).
pub fn precisions() -> [Precision; 2] {
    [Precision::I8x1, Precision::I8x2]
}

/// Asserts `got` has exactly `expected`'s bits. `shape` is `expected`'s, to name the first difference by its
/// coordinates; the message also counts the differences.
pub fn assert_bits_f32(what: &str, shape: &[usize], expected: &[f32], got: &[f32]) {
    assert_eq!(
        expected.len(),
        got.len(),
        "{what}: lengths differ (shape {shape:?})"
    );
    let differing: Vec<usize> = (0..expected.len())
        .filter(|&i| expected[i].to_bits() != got[i].to_bits())
        .collect();
    if let Some(&first) = differing.first() {
        panic!(
            "{what}: {} of {} values differ; the first at {:?}: expected {:#010x} ({}), got {:#010x} ({})",
            differing.len(),
            expected.len(),
            coordinates(shape, first),
            expected[first].to_bits(),
            expected[first],
            got[first].to_bits(),
            got[first],
        );
    }
}

/// As [`assert_bits_f32`], for `f64`.
pub fn assert_bits_f64(what: &str, shape: &[usize], expected: &[f64], got: &[f64]) {
    assert_eq!(
        expected.len(),
        got.len(),
        "{what}: lengths differ (shape {shape:?})"
    );
    if let Some(first) = (0..expected.len()).find(|&i| expected[i].to_bits() != got[i].to_bits()) {
        panic!(
            "{what}: the first difference at {:?}: expected {:#018x} ({}), got {:#018x} ({})",
            coordinates(shape, first),
            expected[first].to_bits(),
            expected[first],
            got[first].to_bits(),
            got[first],
        );
    }
}

/// Asserts two integer arrays are equal, naming the first difference by its coordinates in `shape`.
pub fn assert_same<T: PartialEq + std::fmt::Debug>(
    what: &str,
    shape: &[usize],
    expected: &[T],
    got: &[T],
) {
    assert_eq!(
        expected.len(),
        got.len(),
        "{what}: lengths differ (shape {shape:?})"
    );
    if let Some(first) = (0..expected.len()).find(|&i| expected[i] != got[i]) {
        panic!(
            "{what}: the first difference at {:?}: expected {:?}, got {:?}",
            coordinates(shape, first),
            expected[first],
            got[first],
        );
    }
}

/// The coordinates of flat index `index` in a row-major `shape`.
fn coordinates(shape: &[usize], mut index: usize) -> Vec<usize> {
    let mut coordinates = vec![0; shape.len()];
    for (axis, &size) in shape.iter().enumerate().rev() {
        if size > 0 {
            coordinates[axis] = index % size;
            index /= size;
        }
    }
    coordinates
}

/// The synthetic encoder output `synth(frames, seed)` of part 3, 10.6: one xorshift64 state, and for each value in
/// row-major order `((f32(s >> 40) / 16777216) * 3) + (-1.5)`.
pub fn synth(frames: usize, seed: u64) -> Vec<f32> {
    let mut state = seed;
    (0..frames * 1024)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (((state >> 40) as f32 / 16_777_216.0) * 3.0) + (-1.5)
        })
        .collect()
}
