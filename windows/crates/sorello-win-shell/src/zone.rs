//! The local time's offset from UTC, for the Run Log's times (rulings U1 and A17). The Win32 half reads the time zone
//! as `GetTimeZoneInformation` reports it; this module decides the offset in effect now.

/// `TIME_ZONE_ID_UNKNOWN`, from `winnt.h`: no daylight saving time is in use, because the zone has no transition
/// dates or the user turned off "Adjust for daylight saving time automatically".
pub const TIME_ZONE_ID_UNKNOWN: u32 = 0;
/// `TIME_ZONE_ID_STANDARD`, from `winnt.h`: standard time is in effect.
pub const TIME_ZONE_ID_STANDARD: u32 = 1;
/// `TIME_ZONE_ID_DAYLIGHT`, from `winnt.h`: daylight saving time is in effect.
pub const TIME_ZONE_ID_DAYLIGHT: u32 = 2;

/// The most minutes an offset may be from UTC either way: one less than a day.
pub const MAX_OFFSET_MINUTES: i64 = 24 * 60 - 1;

/// Which of the zone's two times is in effect, as `GetTimeZoneInformation`'s return value says.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ZoneTime {
    /// Standard time.
    Standard,
    /// Daylight saving time.
    Daylight,
    /// Neither applies: the zone has no daylight saving time, or its automatic adjustment is off.
    Unknown,
}

impl ZoneTime {
    /// The return value of `GetTimeZoneInformation`, or `None` for `TIME_ZONE_ID_INVALID` (the call failed) and any
    /// other number.
    pub fn from_return(code: u32) -> Option<ZoneTime> {
        match code {
            TIME_ZONE_ID_UNKNOWN => Some(ZoneTime::Unknown),
            TIME_ZONE_ID_STANDARD => Some(ZoneTime::Standard),
            TIME_ZONE_ID_DAYLIGHT => Some(ZoneTime::Daylight),
            _ => None,
        }
    }
}

/// The time zone as Windows reports it, every bias in minutes with UTC = local time + bias.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct ZoneReading {
    /// `Bias`: the zone's base bias (480 for Pacific time, -330 for India).
    pub bias: i32,
    /// `StandardBias`: added to `bias` during standard time; 0 in most zones.
    pub standard_bias: i32,
    /// `DaylightBias`: added to `bias` during daylight saving time; -60 in most zones.
    pub daylight_bias: i32,
    /// Which applies now.
    pub now: ZoneTime,
}

/// The offset in effect now, in seconds east of UTC: `-(bias + the bias in effect) × 60`, where the bias in effect is
/// the standard or daylight bias as `now` says, and nothing for `Unknown`. `None` when the reading is not within a day
/// of UTC either way ([`MAX_OFFSET_MINUTES`]), which Windows should never report: such a reading is refused rather than
/// clamped, because a clamped offset would be a wrong local time shown as if it were right, where the caller shows a
/// refused one as UTC.
pub fn utc_offset(reading: &ZoneReading) -> Option<i32> {
    let in_effect = match reading.now {
        ZoneTime::Standard => reading.standard_bias,
        ZoneTime::Daylight => reading.daylight_bias,
        ZoneTime::Unknown => 0,
    };
    let minutes = i64::from(reading.bias) + i64::from(in_effect);
    if minutes.abs() > MAX_OFFSET_MINUTES {
        return None;
    }
    i32::try_from(-minutes * 60).ok()
}
