//! The words of a task that comes back, and what the user types to plan it.

use honeypot_core::KanbanColumn;
use honeypot_core::repeat::{Repeat, RepeatTime, RepeatTrouble, RepeatView, Rhythm};
use honeypot_i18n::{tr, trf};

use crate::viewmodel::{clock_words, scheduled_when};

/// The rhythms the user picks from; the day is chosen apart.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Every {
    Day,
    Weekday,
    Week,
    Month,
}

impl Every {
    pub const ALL: [Self; 4] = [Self::Day, Self::Weekday, Self::Week, Self::Month];

    pub fn of(rhythm: Rhythm) -> Self {
        match rhythm {
            Rhythm::Day => Self::Day,
            Rhythm::Weekday => Self::Weekday,
            Rhythm::Week { .. } => Self::Week,
            Rhythm::Month { .. } => Self::Month,
        }
    }

    pub fn label(self) -> String {
        tr(match self {
            Self::Day => "ui.sheet.every.day",
            Self::Weekday => "ui.sheet.every.weekday",
            Self::Week => "ui.sheet.every.week",
            Self::Month => "ui.sheet.every.month",
        })
    }

    /// `week_day`: 1 is Monday.
    pub fn rhythm(self, week_day: i8, month_day: i8) -> Rhythm {
        match self {
            Self::Day => Rhythm::Day,
            Self::Weekday => Rhythm::Weekday,
            Self::Week => Rhythm::Week { day: week_day },
            Self::Month => Rhythm::Month { day: month_day },
        }
    }
}

/// "Monday". `day`: 1 is Monday.
pub fn day_name(day: i8) -> String {
    tr(&format!("ui.sheet.day.{}", day.clamp(1, 7)))
}

/// "Every Monday, 9:00".
pub fn rhythm_words(time: &RepeatTime) -> String {
    let when = match time.rhythm {
        Rhythm::Day => tr("ui.sheet.each.day"),
        Rhythm::Weekday => tr("ui.sheet.each.weekday"),
        Rhythm::Week { day } => trf("ui.sheet.each.week", &[("day", day_name(day))]),
        Rhythm::Month { day: 1 } => tr("ui.sheet.each.month_first"),
        Rhythm::Month { day } => trf("ui.sheet.each.month", &[("day", day.to_string())]),
    };
    format!("{when}, {}", clock_words(time.hour, time.minute))
}

/// "Every Monday, 9:00. Next: Mon Jan 4, 9:00".
pub fn when_words(repeat: &Repeat) -> String {
    let rhythm = rhythm_words(&repeat.draft.time);
    if repeat.paused {
        return format!("{rhythm}. {}", tr("ui.sheet.repeat.paused"));
    }
    let next = trf(
        "ui.sheet.repeat.next",
        &[("when", scheduled_when(repeat.next))],
    );
    format!("{rhythm}. {next}")
}

/// How the last one went. `None`: it never ran.
pub fn last_words(view: &RepeatView) -> Option<String> {
    let key = match view.last? {
        KanbanColumn::Done => "ui.sheet.repeat.last.done",
        KanbanColumn::Failed => "ui.sheet.repeat.last.failed",
        KanbanColumn::Cancelled => "ui.sheet.repeat.last.cancelled",
        KanbanColumn::ToReview => "ui.sheet.repeat.last.review",
        KanbanColumn::WaitingAnswer => "ui.sheet.repeat.last.answer",
        KanbanColumn::Todo => "ui.sheet.repeat.last.todo",
        KanbanColumn::InProgress | KanbanColumn::PausedQuota | KanbanColumn::Interrupted => {
            "ui.sheet.repeat.last.open"
        }
    };
    Some(tr(key))
}

/// What went wrong at the last date. The second: something to repair, not only to know.
pub fn trouble_words(repeat: &Repeat) -> Option<(String, bool)> {
    match repeat.trouble.as_ref()? {
        RepeatTrouble::StillOpen => Some((tr("ui.sheet.repeat.still_open"), false)),
        RepeatTrouble::Refused { code, message } => {
            let key = format!("api.error.{code}");
            let known = tr(&key);
            let why = if known == key { message.clone() } else { known };
            let said = if repeat.paused {
                "ui.sheet.repeat.refused_paused"
            } else {
                "ui.sheet.repeat.refused"
            };
            Some((trf(said, &[("why", why)]), true))
        }
    }
}

/// Reads an hour as people write it: "9", "9h", "9 h 30", "09:30".
pub fn read_clock(text: &str) -> Option<(i8, i8)> {
    let text = text.trim().to_lowercase().replace(' ', "");
    let (hour, minute) = match text.split_once([':', 'h']) {
        Some((hour, minute)) => (hour, minute),
        None => (text.as_str(), ""),
    };
    let number = |text: &str| -> Option<i8> {
        let digits = !text.is_empty() && text.len() <= 2;
        (digits && text.bytes().all(|b| b.is_ascii_digit()))
            .then(|| text.parse().ok())
            .flatten()
    };
    let hour = number(hour)?;
    let minute = if minute.is_empty() {
        0
    } else {
        number(minute)?
    };
    ((0..24).contains(&hour) && (0..60).contains(&minute)).then_some((hour, minute))
}

/// The same hour in the field.
pub fn write_clock(hour: i8, minute: i8) -> String {
    format!("{hour:02}:{minute:02}")
}
