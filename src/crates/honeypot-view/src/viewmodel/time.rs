//! Ages, durations, clock times and dates, worded for the screens.

use honeypot_i18n::{tr, trf, trn};

/// "now", "5 min ago", "3 h ago", "2 d ago".
pub fn format_age(minutes: u32) -> String {
    match minutes {
        0 => tr("ui.time.now"),
        1..=59 => trn("ui.time.minutes_ago", minutes),
        60..=1439 => trn("ui.time.hours_ago", minutes / 60),
        _ => trn("ui.time.days_ago", minutes / 1440),
    }
}

/// Seconds from `from` to `now` (0 when `from` is in the future: clocks drift).
pub fn seconds_since(from: jiff::Timestamp, now: jiff::Timestamp) -> u64 {
    u64::try_from(now.as_second() - from.as_second()).unwrap_or(0)
}

/// The day of something of the past, as the end of a sentence: "3 h ago", "yesterday", "4 d ago",
/// then "on December 18", with the year when it is another one.
pub fn day_words(at: jiff::Timestamp, now: jiff::Timestamp) -> String {
    day_words_in(at, now, &jiff::tz::TimeZone::system())
}

fn day_words_in(at: jiff::Timestamp, now: jiff::Timestamp, tz: &jiff::tz::TimeZone) -> String {
    let date = at.to_zoned_datetime(tz.clone()).date();
    let today = now.to_zoned_datetime(tz.clone()).date();
    let days = (today - date).get_days();
    match days {
        ..=0 => format_age_seconds(seconds_since(at, now)),
        1 => tr("ui.time.yesterday"),
        2..=6 => trn("ui.time.days_ago", days),
        _ => {
            let key = if date.year() == today.year() {
                "ui.time.on_day"
            } else {
                "ui.time.on_day_of_year"
            };
            let month = tr(&format!("ui.time.full_month.{}", date.month()));
            trf(
                key,
                &[
                    ("day", date.day().to_string()),
                    ("month", month),
                    ("year", date.year().to_string()),
                ],
            )
        }
    }
}

/// Like [`format_age`], to the second under a minute: "just now", "12 s ago", "5 min ago".
pub fn format_age_seconds(seconds: u64) -> String {
    match seconds {
        0..=4 => tr("ui.time.now"),
        5..=59 => trn("ui.time.seconds_ago", seconds as u32),
        _ => format_age((seconds / 60).min(u32::MAX as u64) as u32),
    }
}

/// Like [`format_duration`], to the second under a minute: "40 s", "12 min", "3 h".
pub fn format_span(seconds: u64) -> String {
    if seconds < 60 {
        trn("ui.duration.seconds", seconds as u32)
    } else {
        format_duration((seconds / 60).min(u32::MAX as u64) as u32)
    }
}

/// "9 h 10" (FR) or "9:10" (EN): a time of day.
pub fn clock_text(hour: i8, minute: i8) -> String {
    trf(
        "ui.time.clock",
        &[("h", hour.to_string()), ("m", format!("{minute:02}"))],
    )
    .to_string()
}

/// [`clock_text`], without the minutes on the hour where the language drops them: "9 h".
pub fn clock_words(hour: i8, minute: i8) -> String {
    if minute == 0 {
        trf("ui.time.clock_round", &[("h", hour.to_string())])
    } else {
        clock_text(hour, minute)
    }
}

/// A planned launch worded for a card, in the local time zone ("today 9:00").
pub fn scheduled_when(at: jiff::Timestamp) -> String {
    relative_when(at, jiff::Timestamp::now(), &jiff::tz::TimeZone::system())
}

/// `at` relative to `now` in `tz`: "today 9:00", "tomorrow 14:30", then "Mon Dec 8, 9:00" (the
/// wording and the clock style come from the catalog). Minutes are dropped on the hour in French.
pub fn relative_when(at: jiff::Timestamp, now: jiff::Timestamp, tz: &jiff::tz::TimeZone) -> String {
    let at = at.to_zoned_datetime(tz.clone());
    let today = now.to_zoned_datetime(tz.clone()).date();
    let date = at.date();
    let time = clock_words(at.hour(), at.minute());
    if date == today {
        return trf("ui.time.when.today", &[("time", time)]).to_string();
    }
    if today.tomorrow().is_ok_and(|t| t == date) {
        return trf("ui.time.when.tomorrow", &[("time", time)]).to_string();
    }
    let weekday = format!("ui.time.weekday.{}", date.weekday().to_monday_one_offset());
    let month = format!("ui.time.month.{}", date.month());
    trf(
        "ui.time.when.date",
        &[
            ("weekday", tr(&weekday).to_string()),
            ("day", date.day().to_string()),
            ("month", tr(&month).to_string()),
            ("time", time),
        ],
    )
    .to_string()
}

/// A time of day in the local time zone.
pub fn local_clock(at: jiff::Timestamp) -> String {
    let zoned = at.to_zoned_datetime(jiff::tz::TimeZone::system());
    clock_text(zoned.hour(), zoned.minute())
}

/// Start of the local day of `now`.
pub fn local_day_start(now: jiff::Timestamp) -> jiff::Timestamp {
    now.to_zoned_datetime(jiff::tz::TimeZone::system())
        .start_of_day()
        .map_or(now, |z| z.timestamp())
}

/// Local wall-clock time `HH:MM` of an instant.
pub fn clock_time(at: jiff::Timestamp) -> String {
    at.to_zoned_datetime(jiff::tz::TimeZone::system())
        .strftime("%H:%M")
        .to_string()
}

/// "12 min", "3 h", "2 d".
pub fn format_duration(minutes: u32) -> String {
    match minutes {
        0..=59 => trn("ui.lifecycle.duration.minutes", minutes),
        60..=1439 => trn("ui.lifecycle.duration.hours", minutes / 60),
        _ => trn("ui.lifecycle.duration.days", minutes / 1440),
    }
}

#[cfg(test)]
mod tests;
