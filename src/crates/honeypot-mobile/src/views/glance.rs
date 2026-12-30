//! What `honeypot_view` says of a task, as the phone receives it: without the folders of the PC.

use honeypot_client::{Decision, DecisionBody, StallRule};
use honeypot_core::Visit;
use honeypot_i18n::tr;
use honeypot_view::board::list::{self, FilterCount, Part};
use honeypot_view::board::phone::{
    Stands, agents_at_work, circles_alert, circles_sentence, stands,
};
use honeypot_view::board::{
    Board, Chip, ChipKind, Filter, Group, HeadTone, Measure, Mood, Row, SayKind, Scene, Segment,
    at_work, chips, decision_text, head_tone, measure, request_head, sentence, since,
};
use honeypot_view::viewmodel::{attempts, stall_sentence};

use super::agents::place;
use super::board::card;
use super::{credit, request};
use crate::caller::Pc;
use crate::dto::{
    AgentLine, AskView, AttemptView, ChipKindView, ChipView, CirclesView, FilterView, GroupKind,
    HeadToneView, ListFilter, ListSection, MeasureView, MoodView, SegmentView, SinceLine,
    SinceView, StandsView,
};
use crate::paths::without_folders;
use crate::refusal::Answer;

pub(super) fn head_tone_view(row: &Row) -> HeadToneView {
    match head_tone(row) {
        HeadTone::Yours => HeadToneView::Yours,
        HeadTone::Going => HeadToneView::Going,
        HeadTone::Quiet => HeadToneView::Quiet,
    }
}

pub(super) fn mood_view(mood: Mood) -> MoodView {
    match mood {
        Mood::Plain => MoodView::Plain,
        Mood::Yours => MoodView::Yours,
        Mood::Alert => MoodView::Alert,
        Mood::Good => MoodView::Good,
    }
}

pub(super) fn measure_view(row: &Row) -> Option<MeasureView> {
    let measure: Measure = measure(row)?;
    // A full bar says that it is over: not while the work is read again or corrected.
    let full = measure.segments.iter().all(|s| *s == Segment::Done);
    let over = row.is_over();
    let goes_on = (full && !over).then(|| tr(all_done_key(row)));
    let segments = match goes_on {
        Some(_) => &[],
        None => measure.segments.as_slice(),
    };
    let done = |s: &&Segment| matches!(s, Segment::Done | Segment::ToCheck);
    let done = segments.iter().filter(done).count();
    Some(MeasureView {
        count: (!segments.is_empty()).then(|| format!("{done}/{}", segments.len())),
        segments: (segments.iter())
            .map(|segment| match segment {
                Segment::Done => SegmentView::Done,
                Segment::ToCheck => SegmentView::ToCheck,
                Segment::Doing => SegmentView::Doing,
                Segment::Todo => SegmentView::Todo,
                Segment::Added => SegmentView::Added,
            })
            .collect(),
        words: goes_on.unwrap_or_else(|| measure.line()),
        mood: mood_view(measure.mood),
        others: measure.others,
    })
}

/// Every step is done, no fix is asked for, and the task is not over.
fn all_done_key(row: &Row) -> &'static str {
    match row.decision.as_ref().map(|decision| &decision.body) {
        Some(DecisionBody::DiffReview { .. }) => "mobile_gateway.measure.to_review",
        _ if at_work(&row.task) > 0 => "mobile_gateway.measure.goes_on",
        _ => "mobile_gateway.measure.not_over",
    }
}

pub(super) fn chip_views(row: &Row, scene: &Scene<'_>, said: SayKind) -> Vec<ChipView> {
    let shown = |chip: Chip| ChipView {
        kind: match chip.kind {
            ChipKind::ToDecide => ChipKindView::ToDecide,
            ChipKind::PointsToDo | ChipKind::PointsToCheck => ChipKindView::Points,
            ChipKind::Action => ChipKindView::Action,
            ChipKind::Files => ChipKindView::Files,
            ChipKind::AtWork => ChipKindView::AtWork,
            ChipKind::Plan | ChipKind::NoPlan => ChipKindView::Plan,
            ChipKind::Tests => ChipKindView::Tests,
            ChipKind::Document => ChipKindView::Document,
        },
        text: without_folders(&chip.text),
        mood: mood_view(chip.mood),
    };
    chips(row, scene, said).into_iter().map(shown).collect()
}

/// `None`: an older service that keeps no mark, and nothing to look at. `tells`: the concierge can
/// say what happened.
pub(super) fn since_view(
    board: &Board,
    scene: &Scene<'_>,
    visit: Option<&Visit>,
    tells: bool,
) -> Option<SinceView> {
    let since = since(board, scene, visit);
    let lines = |items: Vec<honeypot_view::board::SinceItem>| {
        items
            .into_iter()
            .map(|item| SinceLine {
                filter: filter_view(item.filter),
                text: item.text,
                title: item.filter.title(item.count, visit, scene.now),
                tasks: item.tasks.iter().map(ToString::to_string).collect(),
            })
            .collect::<Vec<_>>()
    };
    let view = SinceView {
        when: since.when,
        news: lines(since.news),
        standing: lines(since.standing),
        story: tells.then(|| tr("ui.since.what_happened")),
    };
    let empty = view.when.is_none() && view.news.is_empty() && view.standing.is_empty();
    (!empty).then_some(view)
}

/// The compact list: what each filter keeps, in the sections of the PC.
pub(super) fn list_filters(
    board: &Board,
    scene: &Scene<'_>,
    visit: Option<&Visit>,
) -> Vec<ListFilter> {
    let shown = |found: FilterCount, chip: bool| ListFilter {
        filter: found.filter.map(filter_view),
        chip,
        label: found.label(),
        count: found.count as u32,
        title: list::title(board, found.filter, scene, visit),
        nothing: list::nothing(board, found.filter, scene, visit),
        sections: (list::sections(board, found.filter, scene, visit).into_iter())
            .map(|section| ListSection {
                kind: section_kind(section.part),
                title: section.part.title(),
                count: section.count(),
                tasks: (section.rows.iter())
                    .map(|row| row.task.id.to_string())
                    .collect(),
            })
            .collect(),
    };
    let chips = list::filters(board, scene, visit).into_iter();
    let others = [
        Filter::Decisions,
        Filter::Finished,
        Filter::Documents,
        Filter::Circles,
        Filter::Forgotten,
    ];
    let others = others.into_iter().map(|filter| FilterCount {
        filter: Some(filter),
        count: filter
            .item(board, scene, visit)
            .map_or(0, |item| item.count),
    });
    chips
        .map(|chip| shown(chip, true))
        .chain(others.map(|other| shown(other, false)))
        .collect()
}

fn section_kind(part: Part) -> GroupKind {
    match part {
        Part::Watch => GroupKind::Watch,
        Part::Of(group) => group_kind(group),
    }
}

pub(super) fn group_kind(group: Group) -> GroupKind {
    match group {
        Group::YourTurn => GroupKind::YourTurn,
        Group::Pinned => GroupKind::Pinned,
        Group::Moving => GroupKind::Moving,
        Group::Waiting => GroupKind::Waiting,
        Group::Later => GroupKind::Later,
        Group::Snoozed => GroupKind::Snoozed,
        Group::Finished => GroupKind::Finished,
        Group::Closed => GroupKind::Closed,
    }
}

fn filter_view(filter: Filter) -> FilterView {
    match filter {
        Filter::Decisions => FilterView::Decisions,
        Filter::Finished => FilterView::Finished,
        Filter::Documents => FilterView::Documents,
        Filter::Circles => FilterView::Circles,
        Filter::PointsToCheck => FilterView::PointsToCheck,
        Filter::Forgotten => FilterView::Forgotten,
        Filter::Yours => FilterView::Yours,
        Filter::Blocked => FilterView::Blocked,
        Filter::New => FilterView::New,
    }
}

// ------------------------------------------------------------- the page of a task

pub(super) fn circles_view(row: &Row, scene: &Scene<'_>) -> Option<CirclesView> {
    let circles = circles_alert(row, scene);
    // Any other alert: when it is what the Board says of the task.
    let said = || sentence(row, scene).kind == SayKind::Alert;
    let alert: &Decision = circles.or_else(|| scene.alert(&row.task).filter(|_| said()))?;
    let DecisionBody::StuckAlert { rule, details, .. } = &alert.body else {
        return None;
    };
    if circles.is_none() {
        return Some(CirclesView {
            alert: alert.id.to_string(),
            // A long action or the same error again is not "no progress".
            title: tr(match rule {
                StallRule::NoProgress => "mobile_gateway.stuck",
                _ => "mobile_gateway.watch",
            }),
            reason: without_folders(&stall_sentence(*rule, details)),
            attempts: Vec::new(),
        });
    }
    Some(CirclesView {
        alert: alert.id.to_string(),
        title: tr("ui.since.filter.circles"),
        reason: without_folders(&circles_sentence(details)),
        attempts: (attempts(details).into_iter())
            .map(|attempt| AttemptView {
                time: attempt.time,
                line: without_folders(&attempt.line),
            })
            .collect(),
    })
}

/// `None`: the task asks for nothing a phone can answer.
pub(super) fn ask_view(pc: &Pc<'_>, row: &Row, scene: &Scene<'_>) -> Answer<Option<AskView>> {
    let (Some(decision), Some(head)) = (&row.decision, request_head(row)) else {
        return Ok(None);
    };
    let Some(card) = card(pc, decision, Some(row)) else {
        return Ok(None);
    };
    let say = sentence(row, scene);
    let text = match say.kind {
        SayKind::Decision => say.whole(),
        _ => decision_text(decision),
    };
    Ok(Some(AskView {
        card,
        title: head.title,
        detail: head.detail,
        mood: mood_view(head.mood),
        sentence: without_folders(&text),
        options: request::short_options(pc, decision)?,
    }))
}

pub(super) fn stands_view(pc: &Pc<'_>, row: &Row, scene: &Scene<'_>) -> StandsView {
    let Stands {
        say,
        when,
        tests,
        tests_failed,
    } = stands(row, scene);
    StandsView {
        mood: say
            .as_ref()
            .map_or(MoodView::Plain, |say| mood_view(say.mood)),
        sentence: say.map(|say| {
            let credit = credit::sentence(pc, row, &say);
            without_folders(&credit.unwrap_or_else(|| say.whole()))
        }),
        when,
        measure: measure_view(row),
        tests,
        tests_failed,
    }
}

pub(super) fn agent_lines(row: &Row, scene: &Scene<'_>) -> Vec<AgentLine> {
    let line = |agent: honeypot_view::board::phone::AgentRow| AgentLine {
        place: agent.agent.as_ref().map(place),
        name: agent.name,
        does: without_folders(&agent.does),
        working: agent.working,
        circles: agent.circles,
    };
    agents_at_work(row, scene).into_iter().map(line).collect()
}
