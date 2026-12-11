use sorello_win_shell::{
    MAX_OFFSET_MINUTES, TIME_ZONE_ID_DAYLIGHT, TIME_ZONE_ID_STANDARD, TIME_ZONE_ID_UNKNOWN,
    ZoneReading, ZoneTime, utc_offset,
};

const HOUR: i32 = 3600;
const MINUTE: i32 = 60;

/// A zone as Windows' registry describes it (`TZI`: Bias, StandardBias, DaylightBias), at `now`.
fn zone(bias: i32, standard_bias: i32, daylight_bias: i32, now: ZoneTime) -> ZoneReading {
    ZoneReading {
        bias,
        standard_bias,
        daylight_bias,
        now,
    }
}

#[test]
fn the_return_value_says_which_time_is_in_effect() {
    assert_eq!(
        ZoneTime::from_return(TIME_ZONE_ID_UNKNOWN),
        Some(ZoneTime::Unknown)
    );
    assert_eq!(
        ZoneTime::from_return(TIME_ZONE_ID_STANDARD),
        Some(ZoneTime::Standard)
    );
    assert_eq!(
        ZoneTime::from_return(TIME_ZONE_ID_DAYLIGHT),
        Some(ZoneTime::Daylight)
    );
}

#[test]
fn a_failed_reading_or_an_unknown_code_has_no_offset() {
    // TIME_ZONE_ID_INVALID, from timezoneapi.h.
    assert_eq!(ZoneTime::from_return(0xFFFF_FFFF), None);
    assert_eq!(ZoneTime::from_return(3), None);
}

#[test]
fn utc_is_no_offset() {
    assert_eq!(utc_offset(&zone(0, 0, 0, ZoneTime::Unknown)), Some(0));
}

#[test]
fn a_northern_zone_in_standard_and_daylight_time() {
    // Pacific Standard Time.
    assert_eq!(
        utc_offset(&zone(480, 0, -60, ZoneTime::Standard)),
        Some(-8 * HOUR)
    );
    assert_eq!(
        utc_offset(&zone(480, 0, -60, ZoneTime::Daylight)),
        Some(-7 * HOUR)
    );
    // Central Europe.
    assert_eq!(
        utc_offset(&zone(-60, 0, -60, ZoneTime::Standard)),
        Some(HOUR)
    );
    assert_eq!(
        utc_offset(&zone(-60, 0, -60, ZoneTime::Daylight)),
        Some(2 * HOUR)
    );
}

#[test]
fn a_southern_zone_in_standard_and_daylight_time() {
    // AUS Eastern: daylight time in December, standard in June.
    assert_eq!(
        utc_offset(&zone(-600, 0, -60, ZoneTime::Daylight)),
        Some(11 * HOUR)
    );
    assert_eq!(
        utc_offset(&zone(-600, 0, -60, ZoneTime::Standard)),
        Some(10 * HOUR)
    );
    // Pacific SA (Chile): west of UTC, daylight time in December.
    assert_eq!(
        utc_offset(&zone(240, 0, -60, ZoneTime::Daylight)),
        Some(-3 * HOUR)
    );
}

#[test]
fn automatic_adjustment_off_is_the_base_bias_alone() {
    // Pacific with "Adjust for daylight saving time automatically" off: GetTimeZoneInformation answers UNKNOWN and
    // still reports the daylight bias, which must not be applied.
    assert_eq!(
        utc_offset(&zone(480, 0, -60, ZoneTime::Unknown)),
        Some(-8 * HOUR)
    );
    assert_eq!(
        utc_offset(&zone(-600, 0, -60, ZoneTime::Unknown)),
        Some(10 * HOUR)
    );
}

#[test]
fn zones_without_daylight_time() {
    // India, Japan, Arizona (US Mountain).
    assert_eq!(
        utc_offset(&zone(-330, 0, 0, ZoneTime::Unknown)),
        Some(5 * HOUR + 30 * MINUTE)
    );
    assert_eq!(
        utc_offset(&zone(-540, 0, 0, ZoneTime::Unknown)),
        Some(9 * HOUR)
    );
    assert_eq!(
        utc_offset(&zone(420, 0, 0, ZoneTime::Unknown)),
        Some(-7 * HOUR)
    );
}

#[test]
fn half_hour_and_45_minute_zones() {
    // Nepal +5:45, Marquesas -9:30.
    assert_eq!(
        utc_offset(&zone(-345, 0, 0, ZoneTime::Unknown)),
        Some(5 * HOUR + 45 * MINUTE)
    );
    assert_eq!(
        utc_offset(&zone(570, 0, 0, ZoneTime::Unknown)),
        Some(-(9 * HOUR + 30 * MINUTE))
    );
    // Newfoundland -3:30, -2:30 in daylight time.
    assert_eq!(
        utc_offset(&zone(210, 0, -60, ZoneTime::Standard)),
        Some(-(3 * HOUR + 30 * MINUTE))
    );
    assert_eq!(
        utc_offset(&zone(210, 0, -60, ZoneTime::Daylight)),
        Some(-(2 * HOUR + 30 * MINUTE))
    );
    // Chatham Islands +12:45, +13:45 in daylight time (southern summer).
    assert_eq!(
        utc_offset(&zone(-765, 0, -60, ZoneTime::Daylight)),
        Some(13 * HOUR + 45 * MINUTE)
    );
    // Lord Howe +10:30, whose daylight time adds half an hour.
    assert_eq!(
        utc_offset(&zone(-630, 0, -30, ZoneTime::Daylight)),
        Some(11 * HOUR)
    );
}

#[test]
fn the_furthest_zones_windows_has() {
    // Line Islands +14, Dateline -12.
    assert_eq!(
        utc_offset(&zone(-840, 0, 0, ZoneTime::Unknown)),
        Some(14 * HOUR)
    );
    assert_eq!(
        utc_offset(&zone(720, 0, 0, ZoneTime::Unknown)),
        Some(-12 * HOUR)
    );
}

#[test]
fn a_standard_bias_is_applied_in_standard_time_only() {
    assert_eq!(
        utc_offset(&zone(60, -60, -120, ZoneTime::Standard)),
        Some(0)
    );
    assert_eq!(
        utc_offset(&zone(60, -60, -120, ZoneTime::Daylight)),
        Some(HOUR)
    );
    assert_eq!(
        utc_offset(&zone(60, -60, -120, ZoneTime::Unknown)),
        Some(-HOUR)
    );
}

#[test]
fn an_offset_of_a_day_or_more_is_refused() {
    let most = MAX_OFFSET_MINUTES as i32;
    assert_eq!(MAX_OFFSET_MINUTES, 1439);
    assert_eq!(
        utc_offset(&zone(most, 0, 0, ZoneTime::Unknown)),
        Some(-most * 60)
    );
    assert_eq!(
        utc_offset(&zone(-most, 0, 0, ZoneTime::Unknown)),
        Some(most * 60)
    );
    assert_eq!(utc_offset(&zone(1440, 0, 0, ZoneTime::Unknown)), None);
    assert_eq!(utc_offset(&zone(-1440, 0, 0, ZoneTime::Unknown)), None);
    // The sum is what counts: a daylight bias that takes a valid base past a day is refused, and one that brings an
    // invalid base back within it is taken.
    assert_eq!(utc_offset(&zone(1400, 0, 60, ZoneTime::Daylight)), None);
    assert_eq!(
        utc_offset(&zone(1500, 0, -120, ZoneTime::Daylight)),
        Some(-1380 * 60)
    );
}

#[test]
fn extreme_biases_do_not_overflow() {
    for (bias, extra) in [
        (i32::MAX, i32::MAX),
        (i32::MIN, i32::MIN),
        (i32::MAX, i32::MIN),
        (i32::MIN, 0),
    ] {
        for now in [ZoneTime::Standard, ZoneTime::Daylight, ZoneTime::Unknown] {
            let offset = utc_offset(&zone(bias, extra, extra, now));
            assert!(
                offset.is_none_or(|seconds| seconds.abs() < 24 * HOUR),
                "{bias} {extra} {now:?}: {offset:?}"
            );
        }
    }
    assert_eq!(
        utc_offset(&zone(i32::MAX, 0, i32::MIN, ZoneTime::Daylight)),
        Some(60)
    );
}
