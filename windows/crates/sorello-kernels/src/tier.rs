//! Which instruction set a kernel runs on.

/// An instruction-set tier. Every kernel gives the same bits on every tier; a tier only changes the speed.
///
/// A `Tier` can only be had for an instruction set this CPU runs ([`Tier::available`], [`Tier::named`]), so a kernel
/// given one never executes an instruction the machine lacks. The scalar tier exists everywhere.
///
/// v0 has two tiers: scalar, and NEON on ARM64 with the dot-product extension (every CPU Windows 11 runs on ARM
/// has it; one without it runs scalar). x86-64 runs scalar (ruling E14). A new tier is a new variant of the private
/// kind, one detection line in [`Tier::available`] and one arm in each kernel's dispatch, all inside this crate:
/// nothing that calls a kernel changes, and the cross-tier tests include it automatically.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Tier(Kind);

/// The tiers this build knows. Each kernel's `mod.rs` matches on it to dispatch.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) enum Kind {
    /// Plain Rust in the specification's order of operations: the reference, and what x86-64 runs.
    Scalar,
    /// AArch64 Advanced SIMD with the dot-product extension (`FEAT_DotProd`).
    #[cfg(target_arch = "aarch64")]
    Neon,
}

impl Tier {
    /// The scalar reference, available on every machine.
    pub const SCALAR: Tier = Tier(Kind::Scalar);

    /// Every tier this CPU runs, the scalar reference first, then faster ones in order of preference.
    pub fn available() -> Vec<Tier> {
        std::iter::once(Tier::SCALAR).chain(simd()).collect()
    }

    /// The fastest tier this CPU runs: the last of [`Tier::available`].
    pub fn best() -> Tier {
        Tier::available().pop().unwrap_or(Tier::SCALAR)
    }

    /// The tier called `name` ([`Tier::name`]), if this CPU runs it.
    pub fn named(name: &str) -> Option<Tier> {
        Tier::available()
            .into_iter()
            .find(|tier| tier.name() == name)
    }

    /// A short, stable name: `"scalar"` or `"neon"`.
    pub fn name(self) -> &'static str {
        match self.0 {
            Kind::Scalar => "scalar",
            #[cfg(target_arch = "aarch64")]
            Kind::Neon => "neon",
        }
    }

    /// The kind to dispatch on.
    pub(crate) fn kind(self) -> Kind {
        self.0
    }
}

/// The SIMD tier this CPU runs, if any: NEON where the dot-product extension is present.
#[cfg(target_arch = "aarch64")]
fn simd() -> Option<Tier> {
    std::arch::is_aarch64_feature_detected!("dotprod").then_some(Tier(Kind::Neon))
}

/// The SIMD tier this CPU runs: none on other architectures in v0 (ruling E14).
#[cfg(not(target_arch = "aarch64"))]
fn simd() -> Option<Tier> {
    None
}
