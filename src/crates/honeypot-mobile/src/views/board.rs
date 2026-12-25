//! The Board of the phone: the same groups, order and words as on the PC.

use honeypot_client::TaskCard;
use honeypot_client::board::BoardTask;
use honeypot_client::concierge::ConciergeView;
use honeypot_client::{Decision, DecisionBody};
use honeypot_core::{TaskId, Visit};
use honeypot_i18n::{tr, trf, trn};
use honeypot_view::board::phone::{circles_alert, finished_yesterday, title};
use honeypot_view::board::{
    Group, Row, Scene, decision_text, is_new, linked_text, needs_you, sentence,
};
use honeypot_view::concierge::{panel, parse_task_link, published_text};
use honeypot_view::decision_queue::{Key, pending};
use honeypot_view::viewmodel::{local_clock, local_day_start, relative_when};
use jiff::{SignedDuration, Timestamp};

use super::{glance, permission};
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
    let read = Read::of(pc)?;
    let (scene, inbox) = (read.scene(pc), &read.inbox);
    let board = scene.board(None);
    let visit = pc.visit().ok().flatten();
    // What does not hold up the work comes after what does.
    let aside = (Group::ALL.into_iter())
        .filter(|group| *group != Group::YourTurn && *group != Group::Closed)
        .flat_map(|group| board.rows(group))
        .flat_map(|row| inbox.iter().filter(|asked| asked.task == row.task.id))
        .filter(|asked| needs_you(asked, pc.now));
    let requests = pending(&board, inbox, pc.now)
        .iter()
        .filter_map(|item| match &item.key {
            Key::Request { run, request } => {
                (inbox.iter()).find(|d| &d.id == request && &d.execution == run)
            }
            Key::Recovery { .. } => None,
        })
        .chain(aside)
        .filter_map(|decision| card(decision, board.find(&decision.task), pc.now))
        .collect();
    let groups = GROUPS
        .into_iter()
        .flat_map(|(group, kind)| {
            let (yesterday, rows): (Vec<&Row>, Vec<&Row>) = (board.rows(group).iter())
                .partition(|row| finished_yesterday(row, &scene).is_some());
            let shown = |rows: Vec<&Row>| -> Vec<TaskRow> {
                let rows = rows.into_iter();
                rows.map(|row| task_row(row, &scene, visit.as_ref()))
                    .collect()
            };
            let group = BoardGroup {
                kind,
                title: tr(group.title_key()),
                rows: shown(rows),
            };
            let yesterday = (!yesterday.is_empty()).then(|| BoardGroup {
                kind: GroupKind::DoneYesterday,
                title: tr("mobile.board.done_yesterday"),
                rows: shown(yesterday),
            });
            yesterday.into_iter().chain([group])
        })
        .collect();
    // A project whose chats cannot be read hides a dot, not the Board.
    let chats_waiting = (pc.projects()?.iter())
        .filter_map(|project| pc.chat_activity(&project.id).ok())
        .flatten()
        .filter(|chat| chat.waiting)
        .count();
    let concierge = pc.concierge().ok().flatten();
    let tells = concierge.as_ref().is_some_and(|view| view.enabled);
    Ok(BoardView {
        title: title(&board),
        since: glance::since_view(&board, &scene, visit.as_ref(), tells),
        digest: concierge.and_then(|view| digest(&view, pc.now)),
        requests,
        groups,
        chats_waiting: chats_waiting as u32,
    })
}

/// What the Board is made from. The groups are those of the PC ([`Scene::board`]): a task is the
/// human's turn when nothing goes on without them.
pub(super) struct Read {
    tasks: Vec<BoardTask>,
    cards: Vec<TaskCard>,
    inbox: Vec<Decision>,
}

impl Read {
    pub fn of(pc: &Pc<'_>) -> Answer<Self> {
        Ok(Self {
            tasks: pc.board()?,
            cards: pc.kanban()?,
            inbox: pc.inbox()?,
        })
    }

    pub fn knows(&self, task: &TaskId) -> bool {
        self.tasks.iter().any(|known| known.id == *task)
    }

    pub fn scene(&self, pc: &Pc<'_>) -> Scene<'_> {
        Scene {
            tasks: &self.tasks,
            cards: &self.cards,
            inbox: &self.inbox,
            now: pc.now,
        }
    }
}

/// The row of one task.
pub(super) fn row_of(pc: &Pc<'_>, task: &TaskId) -> Answer<Option<Row>> {
    Ok(Read::of(pc)?.scene(pc).board(None).find(task).cloned())
}

fn task_row(row: &Row, scene: &Scene<'_>, visit: Option<&Visit>) -> TaskRow {
    let say = sentence(row, scene);
    let mine = row.group == Group::YourTurn && row.decision.is_some();
    let others = row.others_to_decide();
    TaskRow {
        id: row.task.id.to_string(),
        title: row.task.title.clone(),
        project: project_of(&row.task),
        sentence: without_folders(&say.whole()),
        mood: glance::mood_view(say.mood),
        circles: circles_alert(row, scene).is_some(),
        measure: glance::measure_view(row),
        chips: glance::chip_views(row, scene, say.kind),
        is_new: is_new(row, scene, visit),
        when: finished_yesterday(row, scene).unwrap_or_else(|| row.when.clone()),
        request: request_of(row),
        more: (mine && others > 0).then(|| trn("mobile.board.others", others)),
    }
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
pub(super) fn phone_links(text: &str) -> String {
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
