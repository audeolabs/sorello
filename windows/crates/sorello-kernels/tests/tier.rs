//! What a caller can rely on about tiers.

use sorello_kernels::Tier;

#[test]
fn the_scalar_reference_is_always_available_and_first() {
    assert_eq!(Tier::available().first(), Some(&Tier::SCALAR));
    assert_eq!(Tier::SCALAR.name(), "scalar");
}

#[test]
fn each_tier_has_a_distinct_name_that_finds_it() {
    let tiers = Tier::available();
    for tier in &tiers {
        assert_eq!(Tier::named(tier.name()), Some(*tier));
        assert_eq!(
            tiers
                .iter()
                .filter(|other| other.name() == tier.name())
                .count(),
            1
        );
    }
    assert_eq!(Tier::named("avx512"), None);
}

#[test]
fn the_best_tier_is_the_last_available() {
    assert_eq!(Tier::available().last(), Some(&Tier::best()));
}

/// NEON is offered exactly where the CPU has the dot-product extension, which every Apple-silicon Mac has.
#[cfg(target_arch = "aarch64")]
#[test]
fn neon_is_available_where_the_cpu_has_the_dot_product_extension() {
    let expected = std::arch::is_aarch64_feature_detected!("dotprod");
    assert_eq!(Tier::named("neon").is_some(), expected);
}
