//! The compact list: the content of the Board with one line for each task, on the PC and on the
//! phone. The words and the counts are those of the cards; here are the filters with their
//! counts, the sections, and what a line shows.

use honeypot_client::DecisionBody;
use honeypot_core::{KanbanColumn, TaskId, Visit};
use honeypot_i18n::{tr, trf, trn};

use super::phone::finished_yesterday;
use super::{
    Board, Filter, Group, Row, Say, Scene, files_text, is_new, kind_word, linked_text, measure,
    needs_watch, sentence,
};

pub mod in_view;

/// The page is too narrow for the bar and the button that opens the task.
const WIDE_FROM: f32 = 1100.;

pub fn is_wide(page: f32) -> bool {
    page >= WIDE_FROM
}

/// One button over the list. `None`: every task.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FilterCount {
    pub filter: Option<Filter>,
    /// Tasks, or points for "Points to check". 0 stays on screen: the place of a filter is known.
    pub count: usize,
}

impl FilterCount {
    pub fn label(&self) -> String {
        match self.filter {
            Some(filter) => filter.label(),
            None => tr("ui.since.filter.all"),
        }
    }

    /// The others count tasks: a line sets it apart.
    pub fn counts_points(&self) -> bool {
        self.filter == Some(Filter::PointsToCheck)
    }
}

/// "All", then the filters, with their counts over `board`: the tasks before any of them.
pub fn filters(board: &Board, scene: &Scene<'_>, visit: Option<&Visit>) -> Vec<FilterCount> {
    let count = |filter: Filter| {
        let item = filter.item(board, scene, visit);
        item.map_or(0, |item| item.count)
    };
    let all = FilterCount {
        filter: None,
        count: all(board),
    };
    let others = Filter::LIST.into_iter().map(|filter| FilterCount {
        filter: Some(filter),
        count: count(filter),
    });
    [all].into_iter().chain(others).collect()
}

/// The tasks in progress and the finished ones. "For later" has its own place, and a closed task
/// is put away.
fn all(board: &Board) -> usize {
    let aside = [Group::Later, Group::Closed];
    let groups = Group::ALL.into_iter().filter(|g| !aside.contains(g));
    groups.map(|group| board.rows(group).len()).sum()
}

/// The title of the page: what the filter keeps, or the title of the Board. A filter with nothing
/// left says so in place of the tasks, see [`nothing`].
pub fn title(
    board: &Board,
    filter: Option<Filter>,
    scene: &Scene<'_>,
    visit: Option<&Visit>,
) -> Option<String> {
    let filter = filter?;
    let left = filter.item(board, scene, visit)?;
    Some(filter.title(left.count, visit, scene.now))
}

/// "No blocked task", in place of the tasks. `None`: the filter keeps something.
pub fn nothing(
    board: &Board,
    filter: Option<Filter>,
    scene: &Scene<'_>,
    visit: Option<&Visit>,
) -> Option<String> {
    let filter = filter?;
    let empty = filter.item(board, scene, visit).is_none();
    empty.then(|| filter.title(0, visit, scene.now))
}

/// The groups of the Board; the tasks to watch and the ones finished yesterday have their own.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Part {
    Of(Group),
    /// Taken out of the moving and the waiting ones, see [`needs_watch`].
    Watch,
    Yesterday,
}

impl Part {
    pub fn title(self) -> String {
        match self {
            Self::Of(group) => tr(group.title_key()),
            Self::Watch => tr("ui.board.group.watch"),
            Self::Yesterday => tr("ui.board.group.done_yesterday"),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Section {
    pub part: Part,
    /// The tasks it holds without the filter.
    pub total: usize,
    pub rows: Vec<Row>,
}

impl Section {
    /// "4"; "1 of 4" when the filter leaves some out.
    pub fn count(&self) -> String {
        if self.rows.len() == self.total {
            return self.total.to_string();
        }
        trf(
            "ui.list.count_of",
            &[
                ("n", self.rows.len().to_string()),
                ("total", self.total.to_string()),
            ],
        )
    }
}

/// The sections that have something to show, in the order of the Board. `board`: the tasks before
/// the filter.
pub fn sections(
    board: &Board,
    filter: Option<Filter>,
    scene: &Scene<'_>,
    visit: Option<&Visit>,
) -> Vec<Section> {
    let kept = match filter {
        Some(filter) => filter.only(board.clone(), scene, visit),
        None => board.clone(),
    };
    let mut sections = of_kept(board, &kept, scene);
    // "For later" is not part of what a filter answers.
    sections.retain(|section| filter.is_none() || section.part != Part::Of(Group::Later));
    sections
}

/// The same, when the screen already worked out what its filter keeps: in the order of `kept`.
pub fn of_kept(board: &Board, kept: &Board, scene: &Scene<'_>) -> Vec<Section> {
    let part_of = |row: &Row, group: Group| {
        if finished_yesterday(row, scene).is_some() {
            Part::Yesterday
        } else if needs_watch(row) {
            Part::Watch
        } else {
            Part::Of(group)
        }
    };
    let in_part = |group: Group, rows: &[Row], part: Part| -> Vec<Row> {
        let rows = rows.iter();
        rows.filter(|row| part_of(row, group) == part)
            .cloned()
            .collect()
    };
    let section = |group: Group, part: Part| {
        let (before, rows) = (board.rows(group), in_part(group, kept.rows(group), part));
        // A task set aside for later that the filter keeps comes with those that wait.
        let moved = rows.iter().filter(|row| row.group != group).count();
        let total = in_part(group, before, part).len() + moved;
        (!rows.is_empty()).then_some(Section { part, total, rows })
    };
    let watch = || {
        let rows = kept.watched();
        let total = board.watched().len().max(rows.len());
        let part = Part::Watch;
        (!rows.is_empty()).then_some(Section { part, total, rows })
    };
    Group::ALL
        .into_iter()
        .flat_map(|group| {
            let before = match group {
                Group::Moving => watch(),
                _ => section(group, Part::Yesterday),
            };
            before.into_iter().chain(section(group, Part::Of(group)))
        })
        .collect()
}

/// What the line of a task says, beside its sign and its title.
#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    pub say: Say,
    pub is_new: bool,
    /// "2 of 7 done", "Audit: 4 of 9"; what came out of a finished task: "5 files".
    pub measure: Option<String>,
    /// "Permission", "Question": what the human is asked for. It takes the place of the measure.
    pub kind: Option<String>,
    /// The project, small under the title. `None`: a task without one.
    pub project: Option<String>,
    /// "41 min", "yesterday".
    pub when: String,
    /// "Allow" and "Deny" may show on the line. A question is answered in its task.
    pub allows: bool,
    /// "and 1 other request", beside these two.
    pub others: Option<String>,
}

pub fn line(row: &Row, scene: &Scene<'_>, visit: Option<&Visit>) -> Line {
    let finished = matches!(
        row.group,
        Group::DoneToday | Group::DoneEarlier | Group::Closed
    );
    let measured = if finished {
        files_text(row.task.glance.files.as_ref())
    } else {
        measure(row).map(|measure| measure.short)
    };
    let yours = row.group == Group::YourTurn;
    let decision = row.decision.as_ref().filter(|_| yours);
    let allows =
        decision.is_some_and(|asked| matches!(asked.body, DecisionBody::Permission { .. }));
    let others = row.others_to_decide();
    let yesterday = finished_yesterday(row, scene).is_some();
    Line {
        say: sentence(row, scene),
        is_new: is_new(row, scene, visit),
        kind: kind_word(row),
        project: Some(linked_text(&row.task)).filter(|project| !project.is_empty()),
        measure: measured.filter(|_| row.task.column != KanbanColumn::Cancelled),
        when: if yesterday {
            tr("ui.list.yesterday")
        } else {
            row.when.clone()
        },
        allows,
        others: (allows && others > 0).then(|| trn("ui.board.more", others)),
    }
}

/// The line under or over the chosen one; from none, the first or the last. `shown`: the tasks on
/// screen, in order.
pub fn step(shown: &[TaskId], from: Option<&TaskId>, up: bool) -> Option<TaskId> {
    let at = from.and_then(|from| shown.iter().position(|task| task == from));
    let next = match (at, up) {
        (Some(at), true) => at.saturating_sub(1),
        (Some(at), false) => (at + 1).min(shown.len().saturating_sub(1)),
        (None, true) => shown.len().saturating_sub(1),
        (None, false) => 0,
    };
    shown.get(next).cloned()
}

/// What the icon of the app shows on the task bar: how many tasks wait for the human, and nothing
/// else. `None`: no mark at all.
pub fn badge(board: &Board) -> Option<usize> {
    Some(board.your_turn.len()).filter(|waiting| *waiting > 0)
}

/// The badge has room for one digit, or for "9+".
pub fn badge_text(waiting: usize) -> String {
    match waiting {
        0..=9 => waiting.to_string(),
        _ => "9+".to_owned(),
    }
}

/// How the badge reads aloud: "3 wait for you".
pub fn badge_words(waiting: usize) -> String {
    trn("ui.board.title.yours", waiting)
}

#[cfg(test)]
mod tests;
