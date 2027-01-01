//! The Board of the phone: the same groups, order and words as on the PC.

use honeypot_client::TaskCard;
use honeypot_client::board::BoardTask;
use honeypot_client::concierge::ConciergeView;
use honeypot_client::groups::Links;
use honeypot_client::{Decision, DecisionBody};
use honeypot_core::{ProjectId, TaskId, Visit};
use honeypot_i18n::{tr, trf, trn};
use honeypot_view::board::list::Part;
use honeypot_view::board::phone::{circles_alert, title};
use honeypot_view::board::synthesis;
use honeypot_view::board::{
    Board, Group, Row, Say, Scene, decision_text, is_new, linked_text, sentence,
};
use honeypot_view::concierge::{panel, parse_task_link, published_text};
use honeypot_view::group_actions::{Batch, GroupAction, group_actions};
use honeypot_view::team::team_sentence;
use honeypot_view::viewmodel::{local_clock, local_day_start, relative_when};
use jiff::{SignedDuration, Timestamp};

use super::{credit, glance, menu, permission, team, turns};
use crate::caller::{Pc, is_name};
use crate::dto::{
    BoardGroup, BoardProject, BoardView, DigestCard, GroupKind, RequestCard, RequestKind, TaskRow,
};
use crate::paths::without_folders;
use crate::push_watch::Waiting;
use crate::refusal::Answer;

/// A native client can reconcile an optional wake notification without
/// downloading task names, messages, project names or commands.
#[derive(serde::Serialize)]
pub(crate) struct Attention {
    requests: usize,
    chats: usize,
}

pub(crate) fn attention(pc: &Pc<'_>) -> Answer<Attention> {
    let waiting = waiting(pc)?;
    Ok(Attention {
        requests: waiting.requests.len(),
        chats: waiting.chats,
    })
}

/// What waits for the human, and nothing of what it says.
pub(crate) fn waiting(pc: &Pc<'_>) -> Answer<Waiting> {
    let read = Read::of(pc)?;
    let scene = read.scene(pc);
    let board = scene.board(None);
    let requests = turns::of(pc, &board, &scene).requests;
    Ok(Waiting {
        requests: requests.into_iter().map(|card| card.id).collect(),
        chats: pc.chats_waiting()?,
    })
}

/// `only`: the project the Board is reduced to. One that is gone reduces nothing.
pub(crate) fn view(pc: &Pc<'_>, only: Option<&ProjectId>) -> Answer<BoardView> {
    let read = Read::of(pc)?;
    let scene = read.scene(pc);
    let whole = scene.board(None);
    let projects = projects(pc, &whole);
    let project = only.and_then(|id| projects.iter().find(|one| one.id == id.as_str()).cloned());
    let board = match &project {
        Some(project) => scene.board(Some(&Links {
            projects: vec![project.id.as_str().into()],
            groups: Vec::new(),
        })),
        None => whole,
    };
    let visit = pc.visit().ok().flatten();
    let turns = turns::of(pc, &board, &scene);
    let shown = |rows: Vec<&Row>| -> Vec<TaskRow> {
        let rows = rows.into_iter();
        rows.map(|row| task_row(pc, row, &scene, visit.as_ref()))
            .collect()
    };
    let watched = board.watched();
    let mut watch = (!watched.is_empty()).then(|| BoardGroup {
        kind: GroupKind::Watch,
        closes: Vec::new(),
        title: Part::Watch.title(),
        rows: shown(watched.iter().collect()),
    });
    let rest = board.clone().without_watched();
    let groups = Group::ALL
        .into_iter()
        .flat_map(|group| {
            // Before the tasks that go on: something looks wrong in these ones.
            let watch = watch.take_if(|_| group == Group::Moving);
            let group = BoardGroup {
                kind: glance::group_kind(group),
                title: Part::Of(group).title(),
                rows: shown(rest.rows(group).iter().collect()),
                closes: closes(group, rest.rows(group)),
            };
            watch.into_iter().chain([group])
        })
        .collect();
    // A project whose chats cannot be read hides a dot, not the Board.
    let chats_waiting = pc.chats_waiting().unwrap_or_default();
    // What it writes is about every project.
    let concierge = match project {
        Some(_) => None,
        None => pc.concierge().ok().flatten(),
    };
    let tells = concierge.as_ref().is_some_and(|view| view.enabled);
    Ok(BoardView {
        title: title(&board),
        // "All seen" is about every project too.
        since: (project.is_none())
            .then(|| glance::since_view(&board, &scene, visit.as_ref(), tells))
            .flatten(),
        digest: concierge.and_then(|view| digest(&view, pc.now)),
        turns: turns.turns,
        requests: turns.requests,
        stopped: turns.stopped,
        groups,
        filters: glance::list_filters(&board, &scene, visit.as_ref()),
        chats_waiting: chats_waiting as u32,
        // A list that cannot be read hides its entry, not the Board.
        to_try: honeypot_view::tries::entry(&pc.tries().unwrap_or_default()),
        projects,
        project,
    })
}

/// The projects the Board can be reduced to: nothing to choose with a single one.
fn projects(pc: &Pc<'_>, board: &Board) -> Vec<BoardProject> {
    let all = pc.projects().unwrap_or_default();
    if all.len() < 2 {
        return Vec::new();
    }
    let shown = all.into_iter().map(|project| BoardProject {
        detail: match board.open_in(&project.id) {
            0 => tr("ui.board.title.none"),
            open => trn("ui.board.title.open", open),
        },
        name: project.label(),
        id: project.id.to_string(),
    });
    shown.collect()
}

/// What "Close all" of this group closes.
fn closes(group: Group, rows: &[Row]) -> Vec<String> {
    if !group_actions(group).contains(&GroupAction::Close) {
        return Vec::new();
    }
    let batch = Batch::new(GroupAction::Close, rows);
    let tasks = batch.into_iter().flat_map(|batch| batch.tasks);
    tasks.map(|task| task.id.to_string()).collect()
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

/// The one sentence of a task, and the same without the folders of the PC.
pub(super) fn said(pc: &Pc<'_>, row: &Row, scene: &Scene<'_>) -> (Say, String) {
    let say = sentence(row, scene);
    let text = credit::sentence(pc, row, &say).unwrap_or_else(|| say.whole());
    let text = without_folders(&text);
    (say, text)
}

fn task_row(pc: &Pc<'_>, row: &Row, scene: &Scene<'_>, visit: Option<&Visit>) -> TaskRow {
    let (say, text) = said(pc, row, scene);
    let mine = row.group == Group::YourTurn && row.decision.is_some();
    let others = row.others_to_decide();
    TaskRow {
        sources: synthesis::sources(&row.task, row.decision.as_ref())
            .into_iter()
            .map(|s| crate::dto::SourceView {
                id: s.id,
                name: s.document,
                item: s.item,
                version: s.version,
                title: without_folders(&if s.previous {
                    format!("{} · {}", tr("ui.board.variant"), s.title)
                } else {
                    s.title
                }),
                markdown: without_folders(&s.markdown),
            })
            .collect(),
        warning: synthesis::warning(row).map(|s| without_folders(&s)),
        parallel: synthesis::parallel(row).map(|s| without_folders(&s)),
        recap: honeypot_view::board::recap_lines(&row.task, &say)
            .into_iter()
            .map(|line| (line.lead, without_folders(&line.text)))
            .collect(),
        recap_when: row
            .task
            .recap
            .as_ref()
            .map(|r| honeypot_view::board::at_words(r.ended_at, scene.now)),
        location: row
            .task
            .branches
            .first()
            .filter(|_| row.task.branches.len() == 1)
            .map(|s| without_folders(s)),
        pinned: row.task.pinned_at.is_some(),
        menu: menu::of_row(pc, row),
        id: row.task.id.to_string(),
        title: row.task.title.clone(),
        project: project_of(&row.task),
        sentence: text,
        mood: glance::mood_view(say.mood),
        circles: circles_alert(row, scene).is_some(),
        measure: glance::measure_view(row),
        chips: glance::chip_views(row, scene, say.kind),
        is_new: is_new(row, scene, visit),
        when: row.when.clone(),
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

pub(super) fn card(pc: &Pc<'_>, decision: &Decision, row: Option<&Row>) -> Option<RequestCard> {
    let kind = kind_of(decision)?;
    let asked = permission::of(decision, None);
    let of_team = row.and_then(|row| team_sentence(&row.task, decision));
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
        sentence: without_folders(&of_team.unwrap_or_else(|| {
            if matches!(decision.body, DecisionBody::DiffReview { .. }) {
                tr("mobile_gateway.review_ready")
            } else {
                decision_text(decision)
            }
        })),
        quick: asked.as_ref().is_some_and(|asked| asked.quick),
        command: asked.map(|asked| asked.command),
        since: since(decision.minutes_ago, pc.now),
        overdue: decision.overdue,
        held: (decision.agent_at_work).then(|| tr("mobile_gateway.held")),
        team: team::place(pc, decision, row.map(|row| &row.task)),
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
