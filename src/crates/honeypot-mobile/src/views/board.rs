//! The Board of the phone: the same groups, order and words as on the PC.

use honeypot_client::board::BoardTask;
use honeypot_client::concierge::ConciergeView;
use honeypot_client::{Decision, DecisionBody};
use honeypot_core::TaskId;
use honeypot_i18n::{tr, trf, trn};
use honeypot_view::board::{Board, Group, Row, Tone, board, decision_text, linked_text};
use honeypot_view::concierge::{panel, parse_task_link, published_text};
use honeypot_view::decision_queue::{Key, pending};
use honeypot_view::viewmodel::{local_clock, local_day_start, relative_when};
use jiff::{SignedDuration, Timestamp};

use super::permission;
use crate::caller::{Pc, is_name};
use crate::dto::{BoardGroup, BoardView, DigestCard, GroupKind, RequestCard, RequestKind, TaskRow};
use crate::paths::without_folders;
use crate::refusal::Answer;

const GROUPS: [(Group, GroupKind); 7] = [
    (Group::YourTurn, GroupKind::YourTurn),
    (Group::Moving, GroupKind::Moving),
    (Group::Waiting, GroupKind::Waiting),
    (Group::Later, GroupKind::Later),
    (Group::DoneToday, GroupKind::DoneToday),
    (Group::DoneEarlier, GroupKind::DoneEarlier),
    (Group::Closed, GroupKind::Closed),
];

pub(crate) fn view(pc: &Pc<'_>) -> Answer<BoardView> {
    let (board, inbox) = read(pc)?;
    let requests = pending(&board, &inbox, pc.now)
        .iter()
        .filter_map(|item| match &item.key {
            Key::Request { run, request } => {
                (inbox.iter()).find(|d| &d.id == request && &d.execution == run)
            }
            Key::Recovery { .. } => None,
        })
        .filter_map(|decision| card(decision, board.find(&decision.task), pc.now))
        .collect();
    let groups = GROUPS
        .into_iter()
        .map(|(group, kind)| BoardGroup {
            kind,
            title: tr(group.title_key()),
            rows: board.rows(group).iter().map(task_row).collect(),
        })
        .collect();
    // A project whose chats cannot be read hides a dot, not the Board.
    let chats_waiting = (pc.projects()?.iter())
        .filter_map(|project| pc.chat_activity(&project.id).ok())
        .flatten()
        .filter(|chat| chat.waiting)
        .count();
    Ok(BoardView {
        title: board.title(),
        digest: (pc.concierge().ok().flatten()).and_then(|view| digest(&view, pc.now)),
        requests,
        groups,
        chats_waiting: chats_waiting as u32,
    })
}

/// The whole Board as the PC works it out, and what it was made from.
fn read(pc: &Pc<'_>) -> Answer<(Board, Vec<Decision>)> {
    let (tasks, cards, inbox) = (pc.board()?, pc.kanban()?, pc.inbox()?);
    Ok((board(&tasks, &cards, &inbox, None, pc.now), inbox))
}

/// The row of one task.
pub(super) fn row_of(pc: &Pc<'_>, task: &TaskId) -> Answer<Option<Row>> {
    Ok(read(pc)?.0.find(task).cloned())
}

fn task_row(row: &Row) -> TaskRow {
    TaskRow {
        id: row.task.id.to_string(),
        title: row.task.title.clone(),
        project: project_of(&row.task),
        sentence: without_folders(&row.sentence),
        alert: row.tone == Tone::Alert,
        done: done_of(row),
        progress: row.progress.clone(),
        agents: match row.task.agents {
            0 => String::new(),
            n => trn("ui.board.agents", n),
        },
        when: row.when.clone(),
        request: request_of(row),
    }
}

pub(super) fn done_of(row: &Row) -> Option<f32> {
    (row.group != Group::Later).then_some(row.done)
}

/// The first request of the task a phone can answer.
pub(super) fn request_of(row: &Row) -> Option<String> {
    let decision = row.decision.as_ref()?;
    kind_of(decision)?;
    Some(decision.id.to_string())
}

/// "website", "Sites +1"; `None` for a task without a project.
pub(super) fn project_of(task: &BoardTask) -> Option<String> {
    let linked = !task.own_projects.is_empty() || !task.group_names.is_empty();
    linked.then(|| linked_text(task))
}

/// `None`: nothing a phone answers.
pub(super) fn kind_of(decision: &Decision) -> Option<RequestKind> {
    match &decision.body {
        DecisionBody::Permission { .. } => Some(RequestKind::Permission),
        DecisionBody::Question { .. } => Some(RequestKind::Question),
        DecisionBody::PlanReview { .. } => Some(RequestKind::PlanReview),
        DecisionBody::DiffReview { .. } => Some(RequestKind::Review),
        DecisionBody::StepFailure { .. } => Some(RequestKind::StepFailure),
        DecisionBody::TaskProposal { .. } | DecisionBody::StuckAlert { .. } => None,
    }
}

pub(super) fn card(decision: &Decision, row: Option<&Row>, now: Timestamp) -> Option<RequestCard> {
    let kind = kind_of(decision)?;
    let asked = permission::of(decision, None);
    let project = match row {
        Some(row) => project_of(&row.task),
        None => Some(decision.project_name.clone()).filter(|name| !name.is_empty()),
    };
    Some(RequestCard {
        id: decision.id.to_string(),
        kind,
        task: decision.task.to_string(),
        task_title: decision.task_title.clone(),
        project,
        sentence: without_folders(&decision_text(decision)),
        quick: asked.as_ref().is_some_and(|asked| asked.quick),
        command: asked.map(|asked| asked.command),
        since: since(decision.minutes_ago, now),
        overdue: decision.overdue,
        held: (decision.agent_at_work).then(|| tr("mobile_gateway.held")),
    })
}

/// "since 10:30".
fn since(minutes: u32, now: Timestamp) -> String {
    let at = now - SignedDuration::from_mins(minutes.into());
    let when = if at >= local_day_start(now) {
        local_clock(at)
    } else {
        relative_when(at, now, &jiff::tz::TimeZone::system())
    };
    trf("mobile_gateway.since", &[("when", when)])
}

fn digest(view: &ConciergeView, now: Timestamp) -> Option<DigestCard> {
    let digest = panel(view)?.digest?;
    let title = if digest.published_at >= local_day_start(now) {
        let time = local_clock(digest.published_at);
        trf("mobile_gateway.digest", &[("time", time)])
    } else {
        published_text(digest, now)
    };
    Some(DigestCard {
        title,
        text: phone_links(&digest.text),
    })
}

/// The links of the concierge to a task (`task:<project>/<task>`), as addresses of the page.
fn phone_links(text: &str) -> String {
    const LINK: &str = "](task:";
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find(LINK) {
        let (before, link) = rest.split_at(at + "](".len());
        out.push_str(before);
        let end = link.find(')').unwrap_or(link.len());
        match parse_task_link(&link[..end]).filter(|task| is_name(task)) {
            Some(task) => out.push_str(&format!("#/tasks/{task}")),
            None => out.push_str(&link[..end]),
        }
        rest = &link[end..];
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_link_of_the_digest_opens_the_task_on_the_phone() {
        assert_eq!(
            phone_links("See [the images](task:site/t-1), then [x](https://e.test) (ok)."),
            "See [the images](#/tasks/t-1), then [x](https://e.test) (ok)."
        );
        for text in ["[a](task:broken)", "[a](task:p/..)", "[a](task:p/t", "none"] {
            let shown = phone_links(text);
            assert!(!shown.contains("#/tasks/.."), "{shown}");
        }
        assert_eq!(phone_links("[a](task:p/t"), "[a](#/tasks/t");
    }
}
