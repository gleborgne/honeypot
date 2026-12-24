//! What the Board and the task list say about the tasks: the groups, one sentence per task, its
//! progress. Pure functions over the client data: the screens only draw the result, so both
//! show the same groups and the same numbers.

use honeypot_core::{ExecutionStatus, KanbanColumn, TaskId};
use jiff::Timestamp;

use crate::request_summary::{irreversible, permission_sentence};
use crate::viewmodel::{self, TaskState};
use honeypot_client::board::{BoardTask, TaskProgress};
use honeypot_client::{Decision, DecisionBody, Links, TaskCard, api};
use honeypot_i18n::{tr, trf, trn};

/// The groups, in display order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Group {
    /// The task needs the human to go on.
    YourTurn,
    Moving,
    /// Started or planned, but nothing works on it now.
    Waiting,
    /// Not started, and the proposals of the agents.
    Later,
    DoneToday,
    /// Finished before today, or closed.
    DoneEarlier,
    /// Closed by the human (§8): put away, to reopen or to delete.
    Closed,
}

impl Group {
    /// In display order: the place of a group here is its place in the preferences of the app.
    pub const ALL: [Self; 7] = [
        Self::YourTurn,
        Self::Moving,
        Self::Waiting,
        Self::Later,
        Self::DoneToday,
        Self::DoneEarlier,
        Self::Closed,
    ];

    pub fn title_key(self) -> &'static str {
        match self {
            Self::YourTurn => "ui.board.group.your_turn",
            Self::Moving => "ui.board.group.moving",
            Self::Waiting => "ui.board.group.waiting",
            Self::Later => "ui.board.group.later",
            Self::DoneToday => "ui.board.group.done_today",
            Self::DoneEarlier => "ui.board.group.done_earlier",
            Self::Closed => "ui.board.group.closed",
        }
    }
}

/// How the sentence of a row reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Plain,
    /// Something is wrong: a stuck or failed task.
    Alert,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub task: BoardTask,
    pub group: Group,
    /// The request the human answers first; only in [`Group::YourTurn`].
    pub decision: Option<Decision>,
    /// Requests waiting after `decision`.
    pub more: usize,
    pub sentence: String,
    pub tone: Tone,
    /// Part done, 0 to 1.
    pub done: f32,
    /// The progress in words: `≈ 55 %`, "step 2 of 5", "not started".
    pub progress: String,
    /// Since when, at what time for a finished task, or how long ago a draft was written.
    pub when: String,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Board {
    pub your_turn: Vec<Row>,
    pub moving: Vec<Row>,
    pub waiting: Vec<Row>,
    pub later: Vec<Row>,
    /// Tasks the agents propose, shown after `later`.
    pub proposals: Vec<Decision>,
    pub done_today: Vec<Row>,
    pub done_earlier: Vec<Row>,
    pub closed: Vec<Row>,
}

impl Board {
    pub fn rows(&self, group: Group) -> &[Row] {
        match group {
            Group::YourTurn => &self.your_turn,
            Group::Moving => &self.moving,
            Group::Waiting => &self.waiting,
            Group::Later => &self.later,
            Group::DoneToday => &self.done_today,
            Group::DoneEarlier => &self.done_earlier,
            Group::Closed => &self.closed,
        }
    }

    /// Tasks started and not finished.
    pub fn open(&self) -> usize {
        self.your_turn.len() + self.moving.len() + self.waiting.len()
    }

    pub fn find(&self, task: &TaskId) -> Option<&Row> {
        Group::ALL
            .into_iter()
            .flat_map(|group| self.rows(group))
            .find(|row| &row.task.id == task)
    }

    /// "13 tasks in progress, 3 wait for you".
    pub fn title(&self) -> String {
        let count = |key: &str, n: usize| trn(key, n).to_string();
        match (self.open(), self.your_turn.len()) {
            (0, _) => tr("ui.board.title.none"),
            (open, 0) => count("ui.board.title.open", open),
            (open, yours) => trf(
                "ui.board.title.both",
                &[
                    ("open", count("ui.board.title.open", open)),
                    ("yours", count("ui.board.title.yours", yours)),
                ],
            )
            .to_string(),
        }
    }
}

/// The request holds the work until the human answers. Not a proposal or a stall alert (nothing
/// waits for them), nor a question the concierge still looks at, nor a review of what an agent
/// is changing again.
pub fn needs_you(decision: &Decision, now: Timestamp) -> bool {
    !matches!(
        decision.body,
        DecisionBody::TaskProposal { .. } | DecisionBody::StuckAlert { .. }
    ) && !decision.agent_at_work
        && decision.concierge_until.is_none_or(|until| until <= now)
}

/// The name of what a task is linked to, and how many others: "inwink-front", "Sites +1".
pub fn linked_text(task: &BoardTask) -> String {
    let project = || {
        let id = task.own_projects.first()?;
        let name = task.project_name.clone().filter(|n| !n.is_empty());
        Some(name.unwrap_or_else(|| id.to_string()))
    };
    let Some(name) = project().or_else(|| task.group_names.first().cloned()) else {
        return tr("ui.board.no_project");
    };
    match task.own_projects.len() + task.groups.len() {
        0 | 1 => name,
        n => format!("{name} +{}", n - 1),
    }
}

/// Is the task linked to one of these projects or groups?
fn is_linked(task: &BoardTask, only: &Links) -> bool {
    task.projects.iter().any(|p| only.projects.contains(p))
        || task.groups.iter().any(|g| only.groups.contains(g))
}

/// Everything the board shows. `only`: the tasks linked to one of these.
pub fn board(
    tasks: &[BoardTask],
    cards: &[TaskCard],
    inbox: &[Decision],
    only: Option<&Links>,
    now: Timestamp,
) -> Board {
    let mut board = Board::default();
    let day = viewmodel::local_day_start(now);
    for task in tasks {
        if only.is_some_and(|only| !is_linked(task, only)) {
            continue;
        }
        let row = row(task, tasks, cards, inbox, now, day);
        match row.group {
            Group::YourTurn => board.your_turn.push(row),
            Group::Moving => board.moving.push(row),
            Group::Waiting => board.waiting.push(row),
            Group::Later => board.later.push(row),
            Group::DoneToday => board.done_today.push(row),
            Group::DoneEarlier => board.done_earlier.push(row),
            Group::Closed => board.closed.push(row),
        }
    }
    // Overdue first, then the oldest request.
    board.your_turn.sort_by_key(|row| {
        let (overdue, minutes) = row
            .decision
            .as_ref()
            .map_or((false, 0), |d| (d.overdue, d.minutes_ago));
        (!overdue, std::cmp::Reverse(minutes))
    });
    // The rows keep their place while the agents work: only a stuck task moves up.
    board
        .moving
        .sort_by_key(|row| (row.tone == Tone::Plain, row.task.created_at));
    board.waiting.sort_by_key(|row| row.task.created_at);
    board.later.sort_by_key(|row| {
        (
            row.task.todo_rank.unwrap_or(usize::MAX),
            row.task.created_at,
        )
    });
    for rows in [&mut board.done_today, &mut board.done_earlier] {
        rows.sort_by_key(|row| std::cmp::Reverse(row.task.updated_at));
    }
    board
        .closed
        .sort_by_key(|row| std::cmp::Reverse(row.task.closed_at));
    board.proposals = inbox
        .iter()
        .filter(|d| matches!(d.body, DecisionBody::TaskProposal { .. }))
        .filter(|d| only.is_none_or(|only| only.projects.contains(&d.project)))
        .cloned()
        .collect();
    board
}

fn row(
    task: &BoardTask,
    tasks: &[BoardTask],
    cards: &[TaskCard],
    inbox: &[Decision],
    now: Timestamp,
    day: Timestamp,
) -> Row {
    let card = cards.iter().find(|c| c.id == task.id);
    let waiting_slot = card.and_then(|c| c.activity.waiting_slot.as_deref());
    // Its run is over, but the human wrote to an agent and it works again.
    let works_again =
        task.column == KanbanColumn::InProgress && task.status.is_some_and(api::is_final);
    let state = match works_again {
        true => TaskState::Running,
        false => TaskState::of_status(task.status, waiting_slot.is_some()),
    };
    let asked: Vec<&Decision> = inbox.iter().filter(|d| d.task == task.id).collect();
    let mut yours: Vec<&Decision> = asked
        .iter()
        .copied()
        .filter(|d| needs_you(d, now))
        .collect();
    yours.sort_by_key(|d| (!d.overdue, std::cmp::Reverse(d.minutes_ago)));
    let stall = asked.iter().find_map(|d| match &d.body {
        DecisionBody::StuckAlert { rule, details, .. } => {
            Some(viewmodel::stall_sentence(*rule, details))
        }
        _ => None,
    });
    let held = asked
        .iter()
        .any(|d| d.concierge_until.is_some_and(|until| until > now));
    let reason = card
        .and_then(|c| c.activity.reason.clone())
        .filter(|r| !r.trim().is_empty());
    let finished = matches!(task.column, KanbanColumn::Done | KanbanColumn::Cancelled);

    let (group, sentence, tone) = if task.closed_at.is_some() {
        (Group::Closed, tr("ui.board.say.closed"), Tone::Plain)
    } else if let Some(first) = yours.first() {
        let tone = match &first.body {
            DecisionBody::StepFailure { .. } => Tone::Alert,
            DecisionBody::Permission { tool, input, .. } if irreversible(tool, input) => {
                Tone::Alert
            }
            _ => Tone::Plain,
        };
        (Group::YourTurn, decision_text(first), tone)
    } else if finished {
        let group = if task.updated_at >= day {
            Group::DoneToday
        } else {
            Group::DoneEarlier
        };
        let key = match state {
            TaskState::Cancelled => "ui.board.say.cancelled",
            _ => "ui.board.say.done",
        };
        (group, tr(key), Tone::Plain)
    } else {
        match state {
            TaskState::Todo => draft(task, tasks),
            TaskState::Review => (Group::YourTurn, tr("ui.board.say.review"), Tone::Plain),
            TaskState::Failed => (
                Group::YourTurn,
                first_line(&reason.unwrap_or_else(|| tr("ui.board.say.failed"))),
                Tone::Alert,
            ),
            TaskState::Interrupted => {
                (Group::YourTurn, tr("ui.board.say.interrupted"), Tone::Plain)
            }
            TaskState::WaitingSlot => (
                Group::Waiting,
                match waiting_slot.filter(|slot| !slot.is_empty()) {
                    Some(slot) => trf("ui.board.say.slot", &[("name", harness_name(slot))]),
                    None => tr("ui.board.say.slot_any"),
                },
                Tone::Plain,
            ),
            TaskState::Paused => (Group::Waiting, tr("ui.board.say.paused"), Tone::Plain),
            TaskState::PausedQuota => {
                (Group::Waiting, tr("ui.board.say.paused_quota"), Tone::Plain)
            }
            _ => match stall {
                Some(stall) => (Group::Moving, stall, Tone::Alert),
                None if held => (Group::Moving, tr("ui.board.say.concierge"), Tone::Plain),
                None => (Group::Moving, working(task), Tone::Plain),
            },
        }
    };

    let (done, progress) = progress(task, group);
    let started = card.and_then(|c| c.activity.started_at);
    let when = match group {
        Group::DoneToday => trf(
            "ui.board.at",
            &[("time", viewmodel::local_clock(task.updated_at))],
        ),
        Group::YourTurn if !yours.is_empty() => viewmodel::format_duration(yours[0].minutes_ago),
        Group::Closed => span(task.closed_at.unwrap_or(task.updated_at), now),
        Group::Moving => span(started.unwrap_or(task.created_at), now),
        // Nothing runs: a bare "24 s" would read as a stopwatch. Say when it was last written.
        Group::Later => {
            let minutes = viewmodel::seconds_since(task.updated_at, now) / 60;
            viewmodel::format_age(minutes.min(u32::MAX as u64) as u32)
        }
        _ => span(task.updated_at, now),
    };
    Row {
        task: task.clone(),
        group,
        more: yours.len().saturating_sub(1),
        decision: yours.first().map(|d| (*d).clone()),
        sentence,
        tone,
        done,
        progress,
        when,
    }
}

fn span(from: Timestamp, now: Timestamp) -> String {
    viewmodel::format_span(viewmodel::seconds_since(from, now))
}

/// A task not started. A planned one starts by itself; the others wait for the human.
fn draft(task: &BoardTask, tasks: &[BoardTask]) -> (Group, String, Tone) {
    let blocker = task.blocked.then(|| {
        task.depends_on
            .iter()
            .filter_map(|id| tasks.iter().find(|t| &t.id == id))
            .find(|t| t.status != Some(ExecutionStatus::Succeeded))
            .map(|t| t.title.clone())
            .unwrap_or_default()
    });
    let (group, text) = match (&task.scheduled, blocker) {
        (Some(_), Some(title)) => (
            Group::Waiting,
            trf("ui.board.say.starts_after", &[("title", title)]),
        ),
        (Some(planned), None) => (
            Group::Waiting,
            trf(
                "ui.board.say.starts_at",
                &[("when", viewmodel::scheduled_when(planned.at))],
            ),
        ),
        (None, Some(title)) => (Group::Later, trf("ui.board.say.after", &[("title", title)])),
        // The name is the first line of the description: alone, it says nothing more.
        (None, None) if ["", task.title.trim()].contains(&task.description.trim()) => {
            (Group::Later, tr("ui.board.say.title_only"))
        }
        (None, None) => (
            Group::Later,
            last_words(&task.description).unwrap_or_else(|| tr("ui.board.say.described")),
        ),
    };
    (group, text, Tone::Plain)
}

/// The last line written in a description, without its Markdown marks: where the human left it.
/// `None` when it holds only pictures and code fences.
fn last_words(description: &str) -> Option<String> {
    description
        .lines()
        .rev()
        .map(str::trim)
        .filter(|line| !line.starts_with("![") && !line.starts_with("```"))
        .map(|line| {
            let line = line.trim_start_matches(['#', '>', '-', '*', '+', ' ']);
            ["[ ] ", "[x] "]
                .iter()
                .find_map(|mark| line.strip_prefix(mark))
                .unwrap_or(line)
                .trim()
        })
        .find(|line| !line.is_empty())
        .map(str::to_owned)
}

/// What a running task does: the words of its agent, else its step, else its agents.
fn working(task: &BoardTask) -> String {
    if let Some(doing) = task.doing.as_ref().filter(|d| !d.text.trim().is_empty()) {
        return first_line(&doing.text);
    }
    if let Some(step) = task.progress.as_ref().and_then(|p| p.current.as_ref()) {
        return trf("ui.board.say.step", &[("name", step.clone())]);
    }
    match task.agents {
        0 => tr("ui.board.say.running"),
        n => trn("ui.board.say.agents", n),
    }
}

/// What the human reads on the card of a request.
pub fn decision_text(decision: &Decision) -> String {
    let text: String = match &decision.body {
        DecisionBody::Permission {
            agent,
            command,
            reason,
            tool,
            input,
        } => permission_sentence(agent, tool, input, command, reason),
        DecisionBody::Question { text, .. } => text.trim().to_owned(),
        DecisionBody::PlanReview { steps, .. } => match steps.len() {
            0 => tr("ui.board.ask.plan"),
            n => trn("ui.board.ask.plan_steps", n),
        },
        DecisionBody::DiffReview {
            summary, verdict, ..
        } => {
            let rule = viewmodel::quick_review(verdict.as_ref());
            let summary = match summary.trim() {
                "" => tr("ui.board.say.review"),
                summary => summary.to_owned(),
            };
            match rule.notice() {
                Some(blocker) if rule.is_blocked() => blocker,
                Some(notice) => format!("{notice} {summary}"),
                None => summary,
            }
        }
        DecisionBody::StepFailure { error, .. } => {
            trf("ui.board.ask.failure", &[("error", first_line(error))])
        }
        DecisionBody::TaskProposal { title, .. } => title.clone(),
        DecisionBody::StuckAlert { rule, details, .. } => viewmodel::stall_sentence(*rule, details),
    };
    // One flowing sentence: a card has room for two lines.
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The part done and its words.
fn progress(task: &BoardTask, group: Group) -> (f32, String) {
    match group {
        Group::DoneToday | Group::DoneEarlier | Group::Closed => {
            let key = if task.column == KanbanColumn::Cancelled {
                "ui.board.progress.cancelled"
            } else if task.status.is_none() {
                "ui.board.progress.closed"
            } else {
                "ui.board.progress.done"
            };
            let full = task.column == KanbanColumn::Done;
            (if full { 1. } else { 0. }, tr(key))
        }
        Group::Later => (0., tr("ui.board.progress.draft")),
        _ if task.status.is_none() => (0., tr("ui.board.progress.not_started")),
        _ => match task.progress.as_ref().filter(|p| p.total > 0) {
            Some(p) => (part(p), progress_text(p)),
            None => (0., tr("ui.board.progress.unknown")),
        },
    }
}

fn part(p: &TaskProgress) -> f32 {
    (p.done as f32 / p.total as f32).clamp(0., 1.)
}

/// "step 2 of 5" for the steps of a recipe, `≈ 55 %` for the items of a plan.
pub fn progress_text(p: &TaskProgress) -> String {
    if p.current.is_some() {
        let step = (p.done + 1).min(p.total);
        return trf(
            "ui.board.progress.step",
            &[("n", step.to_string()), ("total", p.total.to_string())],
        );
    }
    trn(
        "ui.board.progress.percent",
        (part(p) * 100.).round() as usize,
    )
}

/// The quota name of a harness, as a name: `claude` gives "Claude".
fn harness_name(quota: &str) -> String {
    let mut chars = quota.chars();
    chars
        .next()
        .map(|first| first.to_uppercase().chain(chars).collect())
        .unwrap_or_default()
}

fn first_line(text: &str) -> String {
    text.trim().lines().next().unwrap_or_default().to_owned()
}

/// The name to show for what a run follows: an agent alone reads as its name.
pub fn launcher_name(orchestration: &str) -> &str {
    honeypot_config::single_agent(orchestration).unwrap_or(orchestration)
}

/// Two letters for a task too narrow for its title: "Refacto perf, vague 2" gives "RP".
pub fn initials(title: &str) -> String {
    let mut words = title
        .split(|ch: char| !ch.is_alphanumeric())
        .filter(|word| !word.is_empty());
    let letters: String = match (words.next(), words.next()) {
        (Some(first), Some(second)) => first
            .chars()
            .take(1)
            .chain(second.chars().take(1))
            .collect(),
        (Some(only), None) => only.chars().take(2).collect(),
        _ => "?".into(),
    };
    letters.to_uppercase()
}

#[cfg(test)]
mod tests {
    use super::*;
    use honeypot_client::ServiceClient;
    use honeypot_client::board::BoardClient;
    use honeypot_client::mock::MockClient;

    struct Data {
        tasks: Vec<BoardTask>,
        cards: Vec<TaskCard>,
        inbox: Vec<Decision>,
    }

    fn data() -> Data {
        let mock = MockClient::new();
        Data {
            tasks: mock.board().unwrap(),
            cards: mock.kanban().unwrap(),
            inbox: mock.inbox().unwrap(),
        }
    }

    fn view(data: &Data, project: Option<&str>) -> Board {
        let only = project.map(|id| Links::from(vec![id.into()]));
        board(
            &data.tasks,
            &data.cards,
            &data.inbox,
            only.as_ref(),
            Timestamp::now(),
        )
    }

    fn ids(rows: &[Row]) -> Vec<&str> {
        rows.iter().map(|r| r.task.id.as_str()).collect()
    }

    #[test]
    fn a_title_gives_two_letters() {
        assert_eq!(initials("Refacto perf, vague 2"), "RP");
        assert_eq!(initials("l'écran"), "LÉ");
        assert_eq!(initials("cache"), "CA");
        assert_eq!(initials(" "), "?");
    }

    #[test]
    fn a_draft_says_its_last_line() {
        let last = |text: &str| last_words(text);
        assert_eq!(last("One\n\n- [ ] Two\n").as_deref(), Some("Two"));
        assert_eq!(
            last("# Plan\n![capture 1](attachments/capture-1.png)").as_deref(),
            Some("Plan")
        );
        assert_eq!(last("![a](b.png)\n"), None);
    }

    #[test]
    fn a_task_of_one_line_does_not_say_its_name_twice() {
        let mut data = data();
        let mut tasks = data.tasks.iter_mut();
        let task = tasks.find(|t| t.id.as_str() == "t-certificats").unwrap();
        task.description = format!("{}\n", task.title);
        let later = view(&data, None).later;
        let row = later.iter().find(|r| r.task.id.as_str() == "t-certificats");
        assert_eq!(row.unwrap().sentence, tr("ui.board.say.title_only"));
    }

    #[test]
    fn a_draft_says_its_age_not_a_running_time() {
        let mut data = data();
        let id = TaskId::from("t-certificats");
        let at = data.tasks.iter().position(|t| t.id == id).unwrap();
        let now = Timestamp::now();
        let mut when = |seconds: i64| {
            data.tasks[at].updated_at = now - jiff::SignedDuration::from_secs(seconds);
            let b = board(&data.tasks, &data.cards, &data.inbox, None, now);
            let row = b.find(&id).unwrap();
            assert_eq!(row.group, Group::Later);
            row.when.clone()
        };
        assert_eq!(when(24), tr("ui.time.now"));
        assert_eq!(when(5 * 60), trn("ui.time.minutes_ago", 5u32));
        assert_eq!(when(2 * 86_400), trn("ui.time.days_ago", 2u32));
    }

    #[test]
    fn every_task_is_in_one_group() {
        let data = data();
        let b = view(&data, None);
        let shown = b.open() + b.later.len() + b.done_today.len() + b.done_earlier.len();
        assert_eq!(shown, data.tasks.len());
        for row in b.your_turn.iter().chain(&b.moving).chain(&b.waiting) {
            assert!(!row.sentence.is_empty(), "{}", row.task.id);
            assert!(!row.progress.is_empty(), "{}", row.task.id);
        }
        assert!(b.later.iter().all(|r| r.task.status.is_none()));
        assert_eq!(b.proposals.len(), 3);
    }

    #[test]
    fn a_request_puts_the_task_on_your_side_the_overdue_first() {
        let data = data();
        let b = view(&data, None);
        assert_eq!(b.your_turn[0].task.id.as_str(), "t-theme");
        let big = b.find(&TaskId::from("t-vague")).unwrap();
        assert_eq!(big.group, Group::YourTurn);
        assert!(matches!(
            big.decision.as_ref().unwrap().body,
            DecisionBody::Question { .. }
        ));
    }

    #[test]
    fn a_question_held_by_the_concierge_waits_for_nobody_yet() {
        let mut data = data();
        let id = TaskId::from("t-vague");
        for d in data.inbox.iter_mut().filter(|d| d.task == id) {
            d.concierge_until = Some(Timestamp::now() + jiff::Span::new().seconds(60));
        }
        assert_eq!(view(&data, None).find(&id).unwrap().group, Group::Moving);
        // The concierge ran out of time: the question is for the human.
        for d in data.inbox.iter_mut().filter(|d| d.task == id) {
            d.concierge_until = Some(Timestamp::now() - jiff::Span::new().seconds(1));
        }
        assert_eq!(view(&data, None).find(&id).unwrap().group, Group::YourTurn);
    }

    #[test]
    fn a_task_whose_agent_works_again_moves_even_when_its_run_is_over() {
        let mut data = data();
        let id = TaskId::from("t-vague");
        for d in data.inbox.iter_mut().filter(|d| d.task == id) {
            d.agent_at_work = true;
        }
        use ExecutionStatus::{Failed, Running, Succeeded};
        for status in [Running, Succeeded, Failed].map(Some) {
            for task in data.tasks.iter_mut().filter(|t| t.id == id) {
                (task.status, task.column) = (status, KanbanColumn::of_task(status, true));
            }
            let b = view(&data, None);
            let row = b.find(&id).unwrap();
            assert_eq!((row.group, &row.decision), (Group::Moving, &None));
        }
    }

    #[test]
    fn a_stuck_task_stays_with_the_moving_ones_on_top() {
        let data = data();
        let b = view(&data, None);
        let azure = b.find(&TaskId::from("t-azure")).unwrap();
        assert_eq!((azure.group, azure.tone), (Group::Moving, Tone::Alert));
        let alerts = b
            .moving
            .iter()
            .take_while(|r| r.tone == Tone::Alert)
            .count();
        assert!(b.moving[alerts..].iter().all(|r| r.tone == Tone::Plain));
    }

    #[test]
    fn a_closed_task_has_its_own_group() {
        let mut data = data();
        let now = Timestamp::now();
        let ago = |hours: i64| now - jiff::Span::new().hours(hours);
        let ended: Vec<usize> = (0..data.tasks.len())
            .filter(|ix| data.tasks[*ix].column == KanbanColumn::Done)
            .take(2)
            .collect();
        data.tasks[ended[0]].closed_at = Some(ago(2));
        data.tasks[ended[1]].closed_at = Some(ago(1));
        let b = view(&data, None);
        // The last one closed comes first.
        let expected = [ended[1], ended[0]].map(|ix| data.tasks[ix].id.as_str());
        assert_eq!(ids(&b.closed), expected);
        assert!(b.done_today.iter().all(|r| r.task.closed_at.is_none()));
        assert!(b.done_earlier.iter().all(|r| r.task.closed_at.is_none()));
    }

    #[test]
    fn the_filter_keeps_every_linked_project() {
        let data = data();
        // Linked second to this project.
        assert!(ids(&view(&data, Some("inwink-ui")).your_turn).contains(&"t-vague"));
        // A task without a project shows without filter only.
        assert!(view(&data, None).find(&TaskId::from("t-idee")).is_some());
        assert!(
            view(&data, Some("inwink-ui"))
                .find(&TaskId::from("t-idee"))
                .is_none()
        );
    }

    #[test]
    fn a_task_is_named_after_its_project_then_its_group() {
        let data = data();
        let id = TaskId::from(honeypot_client::mock::board::GROUP_TASK);
        let mut task = data.tasks.into_iter().find(|t| t.id == id).unwrap();
        assert_eq!(linked_text(&task), "inwink");
        task.own_projects = vec!["api".into()];
        task.project_name = Some(String::new());
        assert_eq!(linked_text(&task), "api +1");
        task.own_projects.clear();
        task.groups.clear();
        task.group_names.clear();
        assert_eq!(linked_text(&task), tr("ui.board.no_project"));
    }

    #[test]
    fn the_filter_takes_a_group() {
        let data = data();
        let only = Links {
            projects: vec![],
            groups: vec!["g-inwink".into()],
        };
        let now = Timestamp::now();
        let b = board(&data.tasks, &data.cards, &data.inbox, Some(&only), now);
        let id = TaskId::from(honeypot_client::mock::board::GROUP_TASK);
        assert!(b.find(&id).is_some());
        assert_eq!(b.open() + b.later.len(), 1);
    }

    #[test]
    fn a_blocked_draft_waits_for_the_human_a_planned_one_starts_alone() {
        let mut data = data();
        let id = data
            .tasks
            .iter()
            .find(|t| t.blocked && t.status.is_none())
            .expect("a blocked draft")
            .id
            .clone();
        let at = data.tasks.iter().position(|t| t.id == id).unwrap();
        data.tasks[at].scheduled = None;
        assert_eq!(view(&data, None).find(&id).unwrap().group, Group::Later);
        data.tasks[at].scheduled = Some(honeypot_client::board::Scheduled {
            at: Timestamp::now(),
        });
        assert_eq!(view(&data, None).find(&id).unwrap().group, Group::Waiting);
    }

    #[test]
    fn the_progress_counts_steps_or_items() {
        let steps = TaskProgress {
            done: 1,
            total: 5,
            current: Some("plan".into()),
        };
        assert!(progress_text(&steps).contains('2') && progress_text(&steps).contains('5'));
        let last = TaskProgress { done: 5, ..steps };
        assert!(!progress_text(&last).contains('6'));
        let items = TaskProgress {
            done: 4,
            total: 7,
            current: None,
        };
        assert!(progress_text(&items).contains("57"));
    }
}
