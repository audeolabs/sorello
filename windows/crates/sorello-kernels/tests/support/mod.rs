//! What every kernel's contract tests share: the cross-tier harness, deterministic inputs, exact comparison, and the
//! reference engine's kernel vectors. Each test file uses a subset.
#![allow(dead_code)]

use std::fmt::Debug;
use std::io::Write;
use std::path::PathBuf;

use sorello_kernels::Tier;

/// Every tier this machine runs, the scalar reference first.
pub fn tiers() -> Vec<Tier> {
    Tier::available()
}

/// Runs `run` on every tier and asserts each result equals the scalar reference's; returns the reference's. A
/// float result is compared as bits (see [`bits`]), so NaNs and signed zeros count.
///
/// This is the cross-tier test: write it once per kernel and every tier, present and future, is held to it.
pub fn across_tiers<T: PartialEq + Debug>(what: &str, run: impl Fn(Tier) -> T) -> T {
    let mut tiers = tiers().into_iter();
    let reference = run(tiers.next().unwrap_or(Tier::SCALAR));
    for tier in tiers {
        let got = run(tier);
        assert!(
            got == reference,
            "{what}: tier {} differs from scalar\n scalar: {reference:?}\n {}: {got:?}",
            tier.name(),
            tier.name()
        );
    }
    reference
}

/// The bit patterns of `values`, to compare floats exactly.
pub fn bits(values: &[f32]) -> Vec<u32> {
    values.iter().map(|value| value.to_bits()).collect()
}

/// Asserts `got` has exactly `expected`'s bits, naming the first difference and how many there are.
pub fn assert_bits(what: &str, expected: &[f32], got: &[f32]) {
    assert_eq!(expected.len(), got.len(), "{what}: lengths differ");
    let differing: Vec<usize> = (0..expected.len())
        .filter(|&i| expected[i].to_bits() != got[i].to_bits())
        .collect();
    if let Some(&first) = differing.first() {
        panic!(
            "{what}: {} of {} values differ; the first at {first}: expected {:#010x} ({}), got {:#010x} ({})",
            differing.len(),
            expected.len(),
            expected[first].to_bits(),
            expected[first],
            got[first].to_bits(),
            got[first],
        );
    }
}

/// The generator of part 2, example 8.6: a 64-bit LCG whose draws are `f32`s in `[-1, 1)`, each computed by the
/// example's own `f32` operations, so a test can reproduce the specification's inputs exactly.
pub struct Lcg(pub u64);

impl Lcg {
    /// The next draw.
    pub fn next_f32(&mut self) -> f32 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        ((self.0 >> 40) as f32 / 16_777_216.0) * 2.0 - 1.0
    }
}

/// `count` draws from [`Lcg`] seeded with `seed`, each multiplied by `scale`.
pub fn random(count: usize, seed: u64, scale: f32) -> Vec<f32> {
    let mut lcg = Lcg(seed);
    (0..count).map(|_| lcg.next_f32() * scale).collect()
}

/// Values that catch a tier that treats an edge differently: both zeros, the smallest and largest subnormals and
/// the smallest normal of each sign, ties for rounding to an integer, the largest finite values, both infinities and
/// a NaN. Use [`finite_awkward`] for a kernel whose input must be finite.
pub fn awkward() -> Vec<f32> {
    let mut values = finite_awkward();
    values.extend([f32::INFINITY, f32::NEG_INFINITY, f32::NAN]);
    values
}

/// [`awkward`] without the infinities and NaN.
pub fn finite_awkward() -> Vec<f32> {
    let subnormal_min = f32::from_bits(1);
    let subnormal_max = f32::from_bits(0x007f_ffff);
    vec![
        0.0,
        -0.0,
        subnormal_min,
        -subnormal_min,
        subnormal_max,
        -subnormal_max,
        f32::MIN_POSITIVE,
        -f32::MIN_POSITIVE,
        0.5,
        -0.5,
        1.5,
        -2.5,
        126.5,
        -127.5,
        1.0,
        -1.0,
        f32::MAX,
        f32::MIN,
    ]
}

/// Lengths that reach every tail of a 4-, 8- or 16-lane loop, and the sizes the engine uses.
pub fn lengths() -> Vec<usize> {
    let mut lengths: Vec<usize> = (0..=67).collect();
    lengths.extend([
        127, 128, 129, 255, 256, 257, 400, 511, 512, 513, 514, 640, 1023, 1024, 1025, 1030, 2048,
        4096,
    ]);
    lengths
}

/// `count` values that mix [`awkward`] (cycled) into [`random`] draws, so a long input has both.
pub fn mixed(count: usize, seed: u64, scale: f32) -> Vec<f32> {
    let edges = awkward();
    let mut values = random(count, seed, scale);
    for (i, value) in values.iter_mut().enumerate() {
        if i % 7 == 3 {
            *value = edges[(i / 7) % edges.len()];
        }
    }
    values
}

/// The `f32` whose bits a vector file writes as `"0x3f800000"`.
pub fn hex_f32(text: &str) -> f32 {
    f32::from_bits(hex_u32(text))
}

/// The `u32` a vector file writes as `"0x3f800000"`.
pub fn hex_u32(text: &str) -> u32 {
    let digits = text.trim_start_matches("0x");
    u32::from_str_radix(digits, 16).unwrap_or_else(|_| panic!("not a hex word: {text}"))
}

/// The golden-data directory from `SORELLO_GOLDEN_DIR`, or `None` after saying loudly that the test is skipped.
/// With `SORELLO_REQUIRE_GOLDEN` set, a missing directory fails the test instead, so a full check cannot pass by
/// skipping.
pub fn golden_dir(test: &str) -> Option<PathBuf> {
    match std::env::var_os("SORELLO_GOLDEN_DIR") {
        Some(directory) => Some(PathBuf::from(directory)),
        None if std::env::var_os("SORELLO_REQUIRE_GOLDEN").is_some() => {
            panic!("{test}: SORELLO_REQUIRE_GOLDEN is set but SORELLO_GOLDEN_DIR is not")
        }
        None => {
            // Written to the stderr handle itself, not through `eprintln!`, which the test harness captures and
            // hides for a passing test.
            let _ = writeln!(
                std::io::stderr(),
                "\n*** SKIPPED {test}: SORELLO_GOLDEN_DIR is not set ***\n"
            );
            None
        }
    }
}

/// The reference engine's kernel vectors (`oracle-a/i8x2/kernels/kernels.json`): each kernel's inputs and, under
/// `"avx2"`, its outputs. Its three tiers gave identical outputs, so `"avx2"` is the one to compare with.
pub struct GoldenKernels(serde_json::Value);

impl GoldenKernels {
    /// The vectors, or `None` (skipped loudly) without `SORELLO_GOLDEN_DIR`.
    pub fn load(test: &str) -> Option<GoldenKernels> {
        let path = golden_dir(test)?.join("oracle-a/i8x2/kernels/kernels.json");
        let text = std::fs::read_to_string(&path)
            .unwrap_or_else(|error| panic!("{test}: cannot read {}: {error}", path.display()));
        let value = serde_json::from_str(&text)
            .unwrap_or_else(|error| panic!("{test}: {} is not JSON: {error}", path.display()));
        Some(GoldenKernels(value))
    }

    /// The reference engine's output for `kernel` (for example `"relu"`, `"quantize"`).
    pub fn output(&self, kernel: &str) -> &serde_json::Value {
        &self.0["avx2"][kernel]
    }

    /// A top-level input list, such as `"relu_in"`, as floats.
    pub fn input_f32(&self, name: &str) -> Vec<f32> {
        hex_list(&self.0[name])
    }
}

/// A JSON list of `"0x..."` words as floats.
pub fn hex_list(value: &serde_json::Value) -> Vec<f32> {
    value
        .as_array()
        .unwrap_or_else(|| panic!("not a list: {value}"))
        .iter()
        .map(|word| {
            hex_f32(
                word.as_str()
                    .unwrap_or_else(|| panic!("not a string: {word}")),
            )
        })
        .collect()
}
