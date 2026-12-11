//! Reading the time zone for the local time's offset (rulings U1 and A17).
//!
//! `GetTimeZoneInformation`, not `GetDynamicTimeZoneInformation`: Microsoft documents its `TIME_ZONE_ID_UNKNOWN` as
//! covering a zone whose "automatic adjustment for daylight saving time is disabled", which is the answer the user
//! who turned that setting off must get (standard time all year). The dynamic function's page gives that return value
//! only for a zone with no transition dates, and its `DynamicDaylightTimeDisabled` flag means fixed transition dates,
//! not none. Both report the transition in effect now, which is all the offset needs.

use windows::Win32::System::Time::{GetTimeZoneInformation, TIME_ZONE_INFORMATION};

use crate::{ZoneReading, ZoneTime, utc_offset};

/// The local time's offset from UTC in effect now, in seconds east of UTC, read afresh on every call. `None` when
/// Windows cannot report the time zone or reports one more than a day from UTC; the caller then shows UTC. Nothing is
/// allocated or opened: the call fills a structure on this function's stack.
pub fn local_utc_offset() -> Option<i32> {
    let mut zone = TIME_ZONE_INFORMATION::default();
    // SAFETY: `zone` is valid for the write for the call. Nothing in it is a pointer: the names are inline arrays.
    let code = unsafe { GetTimeZoneInformation(&mut zone) };
    let now = ZoneTime::from_return(code)?;
    utc_offset(&ZoneReading {
        bias: zone.Bias,
        standard_bias: zone.StandardBias,
        daylight_bias: zone.DaylightBias,
        now,
    })
}
