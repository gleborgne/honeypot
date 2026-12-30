//! The first page: what waits for the user, what goes on without them, and where the project
//! stands.

use honeypot_client::Links;
use honeypot_core::project_overview::{ProjectOverview, RepoGlance};
use honeypot_core::{ProjectId, TaskId};
use honeypot_i18n::{tr, trf, trn};

use super::{Sheet, pulls};
use crate::board::{Board, Measure, Row, Scene, kind_icon, measure, sentence};
use crate::style::AppIcon;
use crate::thread::harness_title;
use honeypot_core::KanbanColumn;

/// More tasks than this are on the Board.
pub const MOST_TASKS: usize = 5;

/// What waits for the user.
#[derive(Debug, Clone, PartialEq)]
pub enum Waits {
    Task {
        task: TaskId,
        title: String,
        text: String,
        /// Its work is to read again: the button says so.
        review: bool,
        /// The same sign as on its card of the board.
        sign: AppIcon,
    },
    Pull {
        title: String,
        text: String,
    },
    /// Facts the agents learned.
    Facts(usize),
}

/// A task that goes on without the user.
#[derive(Debug, Clone, PartialEq)]
pub struct Moves {
    pub task: TaskId,
    pub title: String,
    pub text: String,
    pub measure: Option<Measure>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Overview {
    pub waits: Vec<Waits>,
    /// Those not in `waits`: too many tasks.
    pub more_waits: usize,
    pub moves: Vec<Moves>,
    pub more_moves: usize,
    /// "4 to launch, 9 finished". `None`: nothing else.
    pub others: Option<String>,
}

pub fn overview(scene: &Scene<'_>, project: &ProjectId, sheet: &Sheet) -> Overview {
    let board = scene.board(Some(&Links::from(vec![project.clone()])));
    let board = board.without_pins();
    let say = |row: &Row| sentence(row, scene).whole();
    let tasks = board.your_turn.iter().take(MOST_TASKS);
    let mut waits: Vec<Waits> = tasks
        .map(|row| Waits::Task {
            task: row.task.id.clone(),
            title: row.task.title.clone(),
            text: say(row),
            review: row.task.column == KanbanColumn::ToReview,
            sign: kind_icon(row),
        })
        .collect();
    if let Some(all) = &sheet.pulls {
        let mine = all.pulls.iter().filter(|p| p.waits_for_user(all.rules));
        waits.extend(mine.map(|pull| Waits::Pull {
            title: pull.task_title.clone(),
            text: pulls::why(pull),
        }));
    }
    match sheet.to_check().count() {
        0 => {}
        facts => waits.push(Waits::Facts(facts)),
    }
    let moves = board.moving.iter().take(MOST_TASKS);
    let moves = moves
        .map(|row| Moves {
            task: row.task.id.clone(),
            title: row.task.title.clone(),
            text: say(row),
            measure: measure(row),
        })
        .collect();
    Overview {
        waits,
        more_waits: board.your_turn.len().saturating_sub(MOST_TASKS),
        moves,
        more_moves: board.moving.len().saturating_sub(MOST_TASKS),
        others: others(&board),
    }
}

impl Overview {
    /// "3 things wait for you".
    pub fn waits_title(&self) -> String {
        match self.waits.len() + self.more_waits {
            0 => tr("ui.sheet.waits.none"),
            n => trn("ui.sheet.waits", n),
        }
    }

    pub fn moves_title(&self) -> String {
        match self.moves.len() + self.more_moves {
            0 => tr("ui.sheet.moves.none"),
            n => trn("ui.sheet.moves", n),
        }
    }
}

fn others(board: &Board) -> Option<String> {
    let parts = [
        ("ui.sheet.others.waiting", board.waiting.len()),
        ("ui.sheet.others.later", board.later.len()),
        ("ui.sheet.others.finished", board.finished.len()),
    ];
    let parts: Vec<String> = parts
        .into_iter()
        .filter(|(_, n)| *n > 0)
        .map(|(key, n)| trn(key, n))
        .collect();
    (!parts.is_empty()).then(|| trf("ui.sheet.others", &[("tasks", parts.join(", "))]))
}

/// "GitHub, branch main".
pub fn repo_words(repo: &RepoGlance) -> String {
    let host = repo.host.as_deref().map(host_name);
    let branch = repo.branch.clone();
    let branch = branch.map(|name| trf("ui.sheet.branch", &[("name", name)]));
    let known: Vec<String> = host.into_iter().chain(branch).collect();
    match known.is_empty() {
        true => tr("ui.sheet.repo.unknown"),
        false => known.join(", "),
    }
}

/// The name people know of a site of repositories, from its address or its kind.
pub fn host_name(host: &str) -> String {
    match host {
        h if h.contains("github") => "GitHub".into(),
        h if h.contains("azure") || h.contains("visualstudio") => "Azure DevOps".into(),
        h if h.contains("gitlab") => "GitLab".into(),
        other => other.to_owned(),
    }
}

/// "Claude 62 % · Codex 18 %".
pub fn week_words(overview: &ProjectOverview) -> String {
    let shares: Vec<String> = (overview.week.iter())
        .filter(|share| share.percent > 0)
        .map(|share| {
            let name = harness_title(&share.harness.to_string());
            let args = [("name", name), ("n", share.percent.to_string())];
            trf("ui.sheet.week.share", &args)
        })
        .collect();
    match shares.is_empty() {
        true => tr("ui.sheet.week.none"),
        false => shares.join(" · "),
    }
}
