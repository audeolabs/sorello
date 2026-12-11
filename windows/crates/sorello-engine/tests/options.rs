//! The options the app computes with (ruling A27): `ModelOptions::recommended()` is the fastest tier this CPU runs,
//! the precision of ruling E13, and one thread per core up to eight.

use std::num::NonZeroUsize;

use sorello_engine::{ModelOptions, Precision, Tier};

#[test]
fn the_recommended_tier_is_the_fastest_this_cpu_runs() {
    let tier = ModelOptions::recommended().tier;
    assert_eq!(tier, Tier::best());
    assert_eq!(Tier::available().last(), Some(&tier));
}

#[test]
fn the_recommended_precision_is_the_trained_rounding() {
    assert_eq!(ModelOptions::recommended().precision, Precision::I8x1);
}

#[test]
fn the_recommended_threads_are_one_per_core_up_to_eight() {
    let cores = std::thread::available_parallelism().map_or(1, NonZeroUsize::get);
    assert_eq!(ModelOptions::recommended().threads.get(), cores.min(8));
}
