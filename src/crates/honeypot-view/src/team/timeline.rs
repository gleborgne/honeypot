//! The timeline of a team: one row per agent, from the start of the run to now. When it works,
//! when it waits and for whom, when it ended.

use honeypot_core::projection::{LaneSpan, LaneState, WaitReason};
use honeypot_core::team_view::{TeamMember, TeamView};
use honeypot_i18n::{tr, trf};
use jiff::tz::TimeZone;
use jiff::{Timestamp, ToSpan};

use super::names::{member_name, names_list, names_of, runs_on, say_named};
use crate::board::{at_words, upper_first, wait_words};
use crate::viewmodel::{first_names, format_span, local_clock, seconds_since};

/// Where "now" stands, as a fraction of the width: room is left after it for the marks of what
/// just ended.
pub const NOW_AT: f32 = 0.92;
/// However short it lasted, a segment is drawn this wide, in pixels.
pub const MIN_SEGMENT: f32 = 4.0;
/// Two hours written closer than this, as a fraction, would touch.
const MARK_GAP: f32 = 0.14;
/// Minutes between two hours written over the rows.
const STEPS: [i64; 8] = [5, 10, 15, 30, 60, 120, 360, 720];
/// At most this many between the start and now.
const MARKS: i64 = 2;

#[derive(Debug, Clone, PartialEq)]
pub struct Timeline {
    /// "The team".
    pub title: String,
    /// "Started at 10:42", and when it ended.
    pub when: Option<String>,
    pub marks: Vec<HourMark>,
    /// Where the vertical line of "now" is; `None` once the team is over.
    pub now: Option<f32>,
    pub lanes: Vec<Lane>,
    /// What each kind of segment means; "failed" only when somebody failed.
    pub legend: Vec<(LaneKind, String)>,
}

/// An hour over the rows.
#[derive(Debug, Clone, PartialEq)]
pub struct HourMark {
    pub at: f32,
    pub text: String,
}

/// One agent.
#[derive(Debug, Clone, PartialEq)]
pub struct Lane {
    pub id: String,
    pub name: String,
    /// "Sonnet"; `None` when it is not known.
    pub model: Option<String>,
    /// In the order to draw them: what comes later goes over.
    pub segments: Vec<Segment>,
    /// "Waits for Service", "Runs the tests", "Finished at 10:55".
    pub words: String,
    pub failed: bool,
    /// The row in one sentence, for a screen reader.
    pub spoken: String,
    /// "Open the conversation of Écran": what a click on the row does.
    pub open: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LaneKind {
    Works,
    Waits,
    /// A mark without length, after the work.
    Done,
    Failed,
}

/// From and to, as fractions of the width of the row.
#[derive(Debug, Clone, PartialEq)]
pub struct Segment {
    pub kind: LaneKind,
    pub from: f32,
    pub to: f32,
    /// "Waited for Service, 6 min". `None`: nothing more than the row says.
    pub tip: Option<String>,
}

/// The time the rows show.
struct Scale {
    start: Timestamp,
    end: Timestamp,
}

impl Scale {
    fn of(view: &TeamView) -> Self {
        let spans = || view.agents.iter().flat_map(|agent| &agent.spans);
        let first = spans().map(|span| span.from).min();
        let start = [view.started_at, first].into_iter().flatten().min();
        let last = spans().filter_map(|span| span.to).max();
        let end = last.filter(|_| view.over).unwrap_or(view.now);
        let start = start.unwrap_or(end);
        Self {
            start,
            end: end.max(start),
        }
    }

    fn seconds(&self) -> f32 {
        seconds_since(self.start, self.end).max(1) as f32
    }

    fn at(&self, at: Timestamp) -> f32 {
        let part = seconds_since(self.start, at) as f32 / self.seconds();
        part.clamp(0.0, 1.0) * NOW_AT
    }
}

pub fn timeline(view: &TeamView) -> Timeline {
    let scale = Scale::of(view);
    let lanes: Vec<Lane> = view.agents.iter().map(|a| lane(view, a, &scale)).collect();
    let has = |kind| {
        lanes
            .iter()
            .any(|l| l.segments.iter().any(|s| s.kind == kind))
    };
    let kinds = [
        (LaneKind::Works, "ui.team.legend.works"),
        (LaneKind::Waits, "ui.team.legend.waits"),
        (LaneKind::Done, "ui.team.legend.done"),
        (LaneKind::Failed, "ui.team.legend.failed"),
    ];
    Timeline {
        title: tr("ui.team.title"),
        when: when(view, &scale),
        marks: marks(view, &scale),
        now: (!view.over).then_some(NOW_AT),
        legend: (kinds.into_iter())
            .filter(|(kind, _)| *kind != LaneKind::Failed || has(*kind))
            .map(|(kind, key)| (kind, tr(key)))
            .collect(),
        lanes,
    }
}

fn when(view: &TeamView, scale: &Scale) -> Option<String> {
    view.started_at?;
    let start = [("start", at_words(scale.start, view.now))];
    if !view.over {
        return Some(trf("ui.team.started", &start));
    }
    let [start] = start;
    let end = ("end", at_words(scale.end, view.now));
    Some(trf("ui.team.started_ended", &[start, end]))
}

/// The start, round hours between, and "now".
fn marks(view: &TeamView, scale: &Scale) -> Vec<HourMark> {
    let mut out = vec![HourMark {
        at: 0.0,
        text: local_clock(scale.start),
    }];
    let minutes = (scale.seconds() / 60.0) as i64;
    let step = STEPS.into_iter().find(|step| minutes / step <= MARKS);
    for at in step.into_iter().flat_map(|step| rounds(scale, step)) {
        let mark = scale.at(at);
        let last = out.last().map_or(0.0, |mark| mark.at);
        if mark - last >= MARK_GAP && NOW_AT - mark >= MARK_GAP {
            out.push(HourMark {
                at: mark,
                text: local_clock(at),
            });
        }
    }
    // A team that just started: "now" is the start.
    if minutes > 0 {
        out.push(HourMark {
            at: NOW_AT,
            text: match view.over {
                true => local_clock(scale.end),
                false => tr("ui.team.now"),
            },
        });
    }
    out
}

/// The times of day every `step` minutes, on the clock of this machine.
fn rounds(scale: &Scale, step: i64) -> Vec<Timestamp> {
    let start = scale.start.to_zoned_datetime(TimeZone::system());
    let into = (i64::from(start.hour()) * 60 + i64::from(start.minute())) % step;
    let back = into.minutes().seconds(i64::from(start.second()));
    let Ok(first) = start.checked_sub(back) else {
        return Vec::new();
    };
    let next = |n: i64| first.checked_add((n * step).minutes()).ok();
    (1..)
        .map_while(next)
        .map(|at| at.timestamp())
        .take_while(|at| *at < scale.end)
        .collect()
}

fn lane(view: &TeamView, member: &TeamMember, scale: &Scale) -> Lane {
    let mut segments: Vec<Segment> = member
        .spans
        .iter()
        .map(|span| segment(view, span, scale))
        .collect();
    // A short piece of work between two waits stays in sight, and the end over everything.
    segments.sort_by_key(|segment| match segment.kind {
        LaneKind::Waits => 0,
        LaneKind::Works => 1,
        LaneKind::Done | LaneKind::Failed => 2,
    });
    let name = member_name(member);
    let words = state_words(view, member);
    let last = member.spans.last().map(|span| &span.state);
    Lane {
        id: member.id.clone(),
        model: runs_on(&member.agent),
        segments,
        failed: last == Some(&LaneState::Failed),
        spoken: trf(
            "ui.team.lane.spoken",
            &[("name", name.clone()), ("state", words.clone())],
        ),
        open: say_named("ui.team.lane.open", &name),
        name,
        words,
    }
}

fn segment(view: &TeamView, span: &LaneSpan, scale: &Scale) -> Segment {
    let end = span.to.unwrap_or(scale.end);
    let time = format_span(seconds_since(span.from, end));
    let (kind, tip) = match &span.state {
        LaneState::Working => (
            LaneKind::Works,
            // What goes on now is in the words of the row.
            (span.to.is_some()).then(|| trf("ui.team.worked", &[("time", time)])),
        ),
        LaneState::Waiting { reason, on } => (
            LaneKind::Waits,
            Some(wait_tip(view, span, *reason, on, time)),
        ),
        LaneState::Done => (LaneKind::Done, None),
        LaneState::Failed => (LaneKind::Failed, None),
    };
    Segment {
        kind,
        from: scale.at(span.from),
        to: scale.at(end),
        tip,
    }
}

/// "Waited for Service, 6 min"; for a wait that lasts, "Waits for Service, 6 min".
fn wait_tip(
    view: &TeamView,
    span: &LaneSpan,
    reason: WaitReason,
    on: &[String],
    time: String,
) -> String {
    let names = names_list(&names_of(view, on));
    let named = (!names.is_empty()).then_some(names);
    let words = match span.to {
        None => upper_first(&wait_words(reason, named)),
        Some(_) => match (reason, named) {
            (WaitReason::Children, Some(names)) => trf("ui.team.waited.named", &[("names", names)]),
            (reason, _) => tr(waited_key(reason)),
        },
    };
    trf("ui.team.lasted", &[("what", words), ("time", time)])
}

fn waited_key(reason: WaitReason) -> &'static str {
    match reason {
        WaitReason::Children => "ui.team.waited.children",
        WaitReason::Human => "ui.team.waited.human",
        WaitReason::Permission => "ui.team.waited.permission",
        WaitReason::Slot => "ui.team.waited.slot",
        WaitReason::Quota => "ui.team.waited.quota",
        WaitReason::SignIn => "ui.team.waited.sign_in",
        WaitReason::Message => "ui.team.waited.message",
        WaitReason::Paused => "ui.team.waited.paused",
    }
}

/// What the agent does now, or how it ended.
pub(super) fn state_words(view: &TeamView, member: &TeamMember) -> String {
    let Some(last) = member.spans.last() else {
        return tr("ui.team.lane.not_started");
    };
    let at = |key: &str| trf(key, &[("at", at_words(last.from, view.now))]);
    match &last.state {
        LaneState::Done => at("ui.team.lane.done"),
        LaneState::Failed => at("ui.team.lane.failed"),
        LaneState::Waiting { reason, on } => {
            upper_first(&wait_words(*reason, first_names(&names_of(view, on))))
        }
        LaneState::Working => {
            let current = member.current.as_deref().map(str::trim);
            let current = current.filter(|c| !c.is_empty());
            current.map_or_else(|| tr("ui.team.lane.works"), upper_first)
        }
    }
}
