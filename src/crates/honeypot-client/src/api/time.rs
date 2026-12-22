//! Durations, clock times and the time a human types.

use super::*;
use jiff::Timestamp;
use jiff::tz::TimeZone;

/// Whole minutes from `from` to `to` (0 when negative).
pub fn minutes_between(from: Timestamp, to: Timestamp) -> u32 {
    u32::try_from(to.duration_since(from).as_mins().max(0)).unwrap_or(u32::MAX)
}

/// `HH:MM` in the system time zone.
pub fn clock(ts: Timestamp) -> String {
    ts.to_zoned_datetime(TimeZone::system())
        .strftime("%H:%M")
        .to_string()
}

/// `2026-12-02 09:00` (local time) typed by the user, as an instant. Also takes `09:00` (today)
/// and RFC 3339.
pub fn parse_local_time(text: &str, now: Timestamp) -> ClientResult<Timestamp> {
    let raw = text.trim();
    let bad = || ClientError::BadDate(raw.to_owned());
    if let Ok(ts) = raw.parse::<Timestamp>() {
        return Ok(ts);
    }
    let tz = TimeZone::system();
    let civil = match raw.parse::<jiff::civil::DateTime>() {
        Ok(dt) => dt,
        Err(_) => {
            let time: jiff::civil::Time = raw.parse().map_err(|_| bad())?;
            now.to_zoned_datetime(tz.clone()).date().to_datetime(time)
        }
    };
    civil
        .to_zoned_datetime(tz)
        .map(|z| z.timestamp())
        .map_err(|_| bad())
}
