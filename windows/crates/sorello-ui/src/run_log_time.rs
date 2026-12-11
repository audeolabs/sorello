//! How the Run Log words a dictation's time and length (ui.md, 4.8; ruling U1). Pure: the current time and the
//! local offset are arguments, never read, and the calendar is our own arithmetic (the proleptic Gregorian
//! calendar, days counted from 1970), so the same arguments give the same words on every machine. English only.

use crate::strings::run_log as words;

const MINUTE: i128 = 60;
const HOUR: i128 = 3_600;
const DAY: i128 = 86_400;

/// When an entry was saved, as the Run Log says it. `saved_at` and `now` are seconds since 1970 in UTC;
/// `utc_offset` is the local time's offset from UTC in seconds, east positive, applied to both.
///
/// The first that applies: "Just now" under a minute ago, or for any time after `now` (the clock was changed);
/// "{n} min ago" under an hour ago, in whole minutes; the time on the 12-hour clock ("3:30 PM") on the same local
/// day; "Yesterday, 3:30 PM" on the day before; the weekday ("Monday, 3:30 PM") two to six days before; otherwise
/// the month and day without a year ("Nov 2, 3:30 PM"). Days are local calendar days, so an hour and a half ago
/// can be yesterday. Seconds are dropped, never rounded. Every `i64` and `i32` gives words; nothing panics.
pub fn when(saved_at: i64, now: i64, utc_offset: i32) -> String {
    let (saved, now_at) = (i128::from(saved_at), i128::from(now));
    let elapsed = now_at - saved;
    if elapsed < MINUTE {
        return words::JUST_NOW.to_string();
    }
    if elapsed < HOUR {
        // Under 60, so it fits.
        return words::minutes_ago((elapsed / MINUTE) as i64);
    }
    let offset = i128::from(utc_offset);
    let local = saved + offset;
    let day = local.div_euclid(DAY);
    let days_back = (now_at + offset).div_euclid(DAY) - day;
    let time = clock_time(local.rem_euclid(DAY));
    match days_back {
        0 => time,
        1 => words::yesterday(&time),
        2..=6 => words::day_and_time(weekday(day), &time),
        _ => {
            let (month, day_of_month) = month_and_day(day);
            words::day_and_time(&words::date(month, day_of_month), &time)
        }
    }
}

/// A recording's length: whole minutes, a colon, two digits of seconds ("0:03", "10:09", "60:00"). Drawn with
/// tabular digits.
pub fn duration(seconds: u32) -> String {
    format!("{}:{:02}", seconds / 60, seconds % 60)
}

/// "3:30 PM" for a second of the day, `0..DAY`.
fn clock_time(second_of_day: i128) -> String {
    let hour = (second_of_day / HOUR) as u32;
    let minute = ((second_of_day % HOUR) / MINUTE) as u32;
    let meridiem = if hour < 12 { words::AM } else { words::PM };
    let hour12 = match hour % 12 {
        0 => 12,
        h => h,
    };
    words::clock(hour12, minute, meridiem)
}

/// The weekday of a day counted from 1970-01-01, which was a Thursday.
fn weekday(day: i128) -> &'static str {
    // Sunday is 0 in WEEKDAYS; Thursday is 4.
    words::WEEKDAYS[(day + 4).rem_euclid(7) as usize]
}

/// The month's abbreviation and the day of the month of a day counted from 1970-01-01, by the Gregorian rule
/// (a year divisible by 4 is a leap year, except centuries not divisible by 400). Counts in 400-year eras of
/// 146,097 days, each starting on 1 March so the leap day falls at an era-year's end.
fn month_and_day(day: i128) -> (&'static str, u32) {
    let shifted = day + 719_468; // days from 0000-03-01
    let era = shifted.div_euclid(146_097);
    let day_of_era = shifted - era * 146_097; // 0..146_097
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365; // 0..400
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100); // 0..366
    let month_from_march = (5 * day_of_year + 2) / 153; // 0..12, March first
    let day_of_month = (day_of_year - (153 * month_from_march + 2) / 5 + 1) as u32; // 1..=31
    let month = if month_from_march < 10 {
        month_from_march + 2
    } else {
        month_from_march - 10
    }; // 0..12, January first
    (words::MONTHS[month as usize], day_of_month)
}
