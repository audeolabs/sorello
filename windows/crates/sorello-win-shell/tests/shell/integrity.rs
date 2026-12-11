use sorello_win_shell::{Elevation, IntegrityLevel, elevation};

const MEDIUM: Option<IntegrityLevel> = Some(IntegrityLevel::MEDIUM);

#[test]
fn a_level_above_ours_is_elevated() {
    for above in [
        IntegrityLevel::MEDIUM_PLUS,
        IntegrityLevel::HIGH,
        IntegrityLevel::SYSTEM,
        IntegrityLevel(0x2001),
    ] {
        assert_eq!(
            elevation(MEDIUM, Some(above)),
            Elevation::Elevated,
            "{above:?}"
        );
    }
}

#[test]
fn our_level_or_below_is_not_elevated() {
    for at_or_below in [
        IntegrityLevel::MEDIUM,
        IntegrityLevel::LOW,
        IntegrityLevel(0),
    ] {
        assert_eq!(
            elevation(MEDIUM, Some(at_or_below)),
            Elevation::NotElevated,
            "{at_or_below:?}"
        );
    }
}

#[test]
fn levels_are_compared_not_assumed_medium() {
    let high = Some(IntegrityLevel::HIGH);
    assert_eq!(
        elevation(high, Some(IntegrityLevel::HIGH)),
        Elevation::NotElevated
    );
    assert_eq!(
        elevation(high, Some(IntegrityLevel::SYSTEM)),
        Elevation::Elevated
    );
}

#[test]
fn a_level_that_could_not_be_read_is_unknown() {
    assert_eq!(elevation(MEDIUM, None), Elevation::Unknown);
    assert_eq!(
        elevation(None, Some(IntegrityLevel::LOW)),
        Elevation::Unknown
    );
    assert_eq!(elevation(None, None), Elevation::Unknown);
}

#[test]
fn the_rids_are_winnt_hs() {
    assert_eq!(IntegrityLevel::LOW.0, 0x1000);
    assert_eq!(IntegrityLevel::MEDIUM.0, 0x2000);
    assert_eq!(IntegrityLevel::MEDIUM_PLUS.0, 0x2100);
    assert_eq!(IntegrityLevel::HIGH.0, 0x3000);
    assert_eq!(IntegrityLevel::SYSTEM.0, 0x4000);
}
