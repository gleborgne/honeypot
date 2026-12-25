use super::*;

#[test]
fn scheduled_dates_are_relative_and_human() {
    honeypot_i18n::set_locale("en");
    let tz = jiff::tz::TimeZone::UTC;
    let t = |s: &str| s.parse::<jiff::Timestamp>().unwrap();
    let now = t("2026-12-02T10:00:00Z"); // a Wednesday
    let when = |s: &str| relative_when(t(s), now, &tz);
    assert_eq!(when("2026-12-02T09:00:00Z"), "today 9:00");
    assert_eq!(when("2026-12-03T14:30:00Z"), "tomorrow 14:30");
    assert_eq!(when("2026-12-08T09:00:00Z"), "Tue Dec 8, 9:00");

    let fr = |key: &str, args: &[(&str, String)]| honeypot_i18n::translate_in("fr", key, args);
    let time = |h: &str| ("time", h.to_owned());
    assert_eq!(fr("ui.time.when.today", &[time("9 h")]), "aujourd'hui 9 h");
    assert_eq!(
        fr("ui.time.when.tomorrow", &[time("14 h 30")]),
        "demain 14 h 30"
    );
    let date = [
        ("weekday", fr("ui.time.weekday.1", &[])),
        ("day", "8".to_owned()),
        ("month", fr("ui.time.month.12", &[])),
        time("9 h"),
    ];
    assert_eq!(fr("ui.time.when.date", &date), "lun. 8 déc. 9 h");
    assert_eq!(fr("ui.time.clock_round", &[("h", "9".to_owned())]), "9 h");
}

#[test]
fn ages_use_the_right_unit() {
    honeypot_i18n::set_locale("en");
    assert_eq!(format_age(0), "just now");
    assert_eq!(format_age(5), "5 min ago");
    assert_eq!(format_age(120), "2 h ago");
    assert_eq!(format_age(3 * 1440), "3 d ago");
}

#[test]
fn clock_time_is_hours_and_minutes() {
    let text = clock_time(jiff::Timestamp::UNIX_EPOCH);
    assert_eq!(text.len(), 5);
    assert_eq!(&text[2..3], ":");
}

#[test]
fn a_day_of_the_past_is_worded_by_how_far_it_is() {
    honeypot_i18n::set_locale("en");
    let tz = jiff::tz::TimeZone::UTC;
    let t = |s: &str| s.parse::<jiff::Timestamp>().unwrap();
    let now = t("2026-12-25T10:00:00Z");
    let day = |s: &str| day_words_in(t(s), now, &tz);
    assert_eq!(day("2026-12-25T07:00:00Z"), "3 h ago");
    assert_eq!(day("2026-12-24T23:00:00Z"), "yesterday");
    assert_eq!(day("2026-12-21T10:00:00Z"), "4 d ago");
    assert_eq!(day("2026-12-18T10:00:00Z"), "on December 18");
    assert_eq!(day("2025-12-18T10:00:00Z"), "on December 18, 2025");
    // The clocks of two computers are never quite the same.
    assert_eq!(day("2026-12-26T01:00:00Z"), "just now");
}
