//! Pure mapping from client data to display rows. No GPUI types here (except none at all), so
//! everything in this module is unit-tested. Screens only lay the results out.

use std::ops::Range;

use honeypot_core::{ExecutionStatus, KanbanColumn, ProjectId, StepState, TaskId};

use crate::client::*;
use crate::components::AppIcon;
use crate::i18n::{tr, trf, trn};
use crate::theme;

// ---------------------------------------------------------------- time

/// "now", "5 min ago", "3 h ago", "2 d ago".
pub fn format_age(minutes: u32) -> String {
    match minutes {
        0 => tr("ui.time.now").to_string(),
        1..=59 => trn("ui.time.minutes_ago", minutes).to_string(),
        60..=1439 => trn("ui.time.hours_ago", minutes / 60).to_string(),
        _ => trn("ui.time.days_ago", minutes / 1440).to_string(),
    }
}

/// Seconds from `from` to `now` (0 when `from` is in the future: clocks drift).
pub fn seconds_since(from: jiff::Timestamp, now: jiff::Timestamp) -> u64 {
    u64::try_from(now.as_second() - from.as_second()).unwrap_or(0)
}

/// Like [`format_age`], to the second under a minute: "just now", "12 s ago", "5 min ago".
pub fn format_age_seconds(seconds: u64) -> String {
    match seconds {
        0..=4 => tr("ui.time.now").to_string(),
        5..=59 => trn("ui.time.seconds_ago", seconds as u32).to_string(),
        _ => format_age((seconds / 60).min(u32::MAX as u64) as u32),
    }
}

/// Like [`format_duration`], to the second under a minute: "40 s", "12 min", "3 h".
pub fn format_span(seconds: u64) -> String {
    if seconds < 60 {
        trn("ui.duration.seconds", seconds as u32).to_string()
    } else {
        format_duration((seconds / 60).min(u32::MAX as u64) as u32)
    }
}

// ---------------------------------------------------------------- kanban

/// Column order of the board. The four exceptional columns only show when they hold a card.
pub const MAIN_COLUMNS: [KanbanColumn; 5] = [
    KanbanColumn::Todo,
    KanbanColumn::InProgress,
    KanbanColumn::WaitingAnswer,
    KanbanColumn::ToReview,
    KanbanColumn::Done,
];
pub const EXCEPTIONAL_COLUMNS: [KanbanColumn; 4] = [
    KanbanColumn::Failed,
    KanbanColumn::Cancelled,
    KanbanColumn::PausedQuota,
    KanbanColumn::Interrupted,
];

pub fn column_of(card: &TaskCard) -> KanbanColumn {
    KanbanColumn::from_execution(card.status)
}

pub fn column_title_key(column: KanbanColumn) -> &'static str {
    match column {
        KanbanColumn::Todo => "ui.kanban.column.todo",
        KanbanColumn::InProgress => "ui.kanban.column.in_progress",
        KanbanColumn::WaitingAnswer => "ui.kanban.column.waiting_answer",
        KanbanColumn::ToReview => "ui.kanban.column.to_review",
        KanbanColumn::Done => "ui.kanban.column.done",
        KanbanColumn::Failed => "ui.kanban.column.failed",
        KanbanColumn::Cancelled => "ui.kanban.column.cancelled",
        KanbanColumn::PausedQuota => "ui.kanban.column.paused_quota",
        KanbanColumn::Interrupted => "ui.kanban.column.interrupted",
    }
}

/// Dot color of a column (token): the color of its state family.
pub fn column_color(column: KanbanColumn) -> u32 {
    column_family(column).color()
}

/// The state family of a kanban column (DESIGN.md "States → colors").
pub fn column_family(column: KanbanColumn) -> StateFamily {
    match column {
        KanbanColumn::Todo | KanbanColumn::PausedQuota | KanbanColumn::Cancelled => {
            StateFamily::Waiting
        }
        KanbanColumn::InProgress => StateFamily::Runs,
        KanbanColumn::WaitingAnswer | KanbanColumn::ToReview => StateFamily::YourTurn,
        KanbanColumn::Done => StateFamily::Done,
        KanbanColumn::Failed | KanbanColumn::Interrupted => StateFamily::Problem,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Segment {
    Done,
    Running,
    Human,
    Todo,
}

/// The progress bar of a card: one segment per step.
pub fn segments(card: &TaskCard) -> Vec<Segment> {
    let running = task_state(card) == TaskState::Running;
    (0..card.steps_total)
        .map(|i| {
            if i < card.steps_done || card.status == Some(ExecutionStatus::Succeeded) {
                Segment::Done
            } else if i == card.steps_done && running {
                Segment::Running
            } else if card.human_step == Some(i) {
                Segment::Human
            } else {
                Segment::Todo
            }
        })
        .collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TagKind {
    Wait,
    Info,
    Ok,
    Run,
    Bad,
}

pub fn badge_view(badge: &Badge) -> (String, TagKind) {
    match badge {
        Badge::BlockedBy(n) => (
            trn("ui.kanban.badge.blocked_by", n).to_string(),
            TagKind::Info,
        ),
        Badge::Scheduled(when) => (
            trf(
                "ui.kanban.badge.scheduled",
                &[("when", scheduled_when(*when))],
            )
            .to_string(),
            TagKind::Info,
        ),
        Badge::Agents(n) => (trn("ui.kanban.badge.agents", n).to_string(), TagKind::Run),
        Badge::Minutes(n) => (trn("ui.kanban.badge.minutes", n).to_string(), TagKind::Info),
        Badge::InReviewStep => (tr("ui.kanban.badge.review_step").to_string(), TagKind::Run),
        Badge::PermissionAsked => (tr("ui.kanban.badge.permission").to_string(), TagKind::Wait),
        Badge::PlanToValidate => (tr("ui.kanban.badge.plan").to_string(), TagKind::Wait),
        Badge::Question => (tr("ui.kanban.badge.question").to_string(), TagKind::Wait),
        Badge::StepFailed => (tr("ui.kanban.badge.step_failed").to_string(), TagKind::Bad),
        Badge::Files(n) => (trn("ui.kanban.badge.files", n).to_string(), TagKind::Info),
        Badge::PullRequest { number, merged } => (
            trf(
                if *merged {
                    "ui.kanban.badge.pr_merged"
                } else {
                    "ui.kanban.badge.pr"
                },
                &[("n", number.to_string())],
            )
            .to_string(),
            TagKind::Ok,
        ),
    }
}

/// A task is blocked while a task it depends on has not succeeded.
pub fn is_blocked(card: &TaskCard, all: &[TaskCard]) -> bool {
    card.depends_on.iter().any(|dep| {
        all.iter()
            .find(|t| &t.id == dep)
            .is_some_and(|t| t.status != Some(ExecutionStatus::Succeeded))
    })
}

#[derive(Debug, Clone)]
pub struct ColumnVm {
    pub column: KanbanColumn,
    pub cards: Vec<TaskCard>,
}

/// Columns of the board. Cards keep the service order (the "To do" order is the priority).
/// `project` filters one project; `query` matches the title or the project, case-insensitively.
/// Executions of `project` that the service still holds live: it refuses to remove the project
/// while one exists (`project_busy`). Everything but a finished or interrupted execution counts.
pub fn running_executions(tasks: &[TaskCard], project: &ProjectId) -> usize {
    tasks
        .iter()
        .filter(|t| &t.project == project)
        .filter(|t| {
            matches!(
                t.status,
                Some(
                    ExecutionStatus::Queued
                        | ExecutionStatus::Running
                        | ExecutionStatus::WaitingAnswer
                        | ExecutionStatus::WaitingReview
                        | ExecutionStatus::PausedQuota
                        | ExecutionStatus::Paused
                )
            )
        })
        .count()
}

pub fn kanban_columns(tasks: &[TaskCard], project: Option<&str>, query: &str) -> Vec<ColumnVm> {
    let query = query.trim().to_lowercase();
    let visible: Vec<&TaskCard> = tasks
        .iter()
        .filter(|t| project.is_none_or(|p| t.project.as_str() == p))
        .filter(|t| {
            query.is_empty()
                || t.title.to_lowercase().contains(&query)
                || t.project.as_str().to_lowercase().contains(&query)
        })
        .collect();
    let column_vm = |column: KanbanColumn| ColumnVm {
        column,
        cards: visible
            .iter()
            .filter(|t| column_of(t) == column)
            .map(|t| (*t).clone())
            .collect(),
    };
    MAIN_COLUMNS
        .into_iter()
        .map(column_vm)
        .chain(
            EXCEPTIONAL_COLUMNS
                .into_iter()
                .map(column_vm)
                .filter(|c| !c.cards.is_empty()),
        )
        .collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DropAction {
    /// Sort the priorities inside "To do".
    Reorder,
    /// Open the launch dialog.
    OpenLaunch,
    /// Columns are computed: any other move is refused.
    Refuse,
}

pub fn drop_action(card: &TaskCard, target: KanbanColumn, all: &[TaskCard]) -> DropAction {
    match (column_of(card), target) {
        (KanbanColumn::Todo, KanbanColumn::Todo) => DropAction::Reorder,
        (KanbanColumn::Todo, KanbanColumn::InProgress) if !is_blocked(card, all) => {
            DropAction::OpenLaunch
        }
        _ => DropAction::Refuse,
    }
}

/// New order of the ids after dragging `moved` in front of `before` (`None` = at the end).
pub fn reorder(order: &[TaskId], moved: &TaskId, before: Option<&TaskId>) -> Vec<TaskId> {
    if before == Some(moved) {
        return order.to_vec();
    }
    let mut rest: Vec<TaskId> = order.iter().filter(|id| *id != moved).cloned().collect();
    let at = before
        .and_then(|b| rest.iter().position(|id| id == b))
        .unwrap_or(rest.len());
    rest.insert(at, moved.clone());
    rest
}

// ---------------------------------------------------------------- task list (cockpit, left column)

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TaskGroup {
    WaitingForYou,
    /// Failed, interrupted or paused on a quota: the human picks it up (resume, retry, relaunch).
    Attention,
    InProgress,
    Todo,
    Other,
}

impl TaskGroup {
    pub fn title_key(self) -> &'static str {
        match self {
            Self::InProgress => "ui.tasks.group.in_progress",
            Self::WaitingForYou => "ui.tasks.group.waiting",
            Self::Attention => "ui.tasks.group.attention",
            Self::Todo => "ui.tasks.group.todo",
            Self::Other => "ui.tasks.group.other",
        }
    }
}

/// The group of a task in the task list. `inbox` holds the open decisions: a task with one
/// waits for you whatever its status (the same rule as the Home "À toi" group).
pub fn task_group(card: &TaskCard, inbox: &[Decision]) -> TaskGroup {
    if waits_for_you(card, inbox) {
        return TaskGroup::WaitingForYou;
    }
    match column_of(card) {
        KanbanColumn::InProgress => TaskGroup::InProgress,
        KanbanColumn::WaitingAnswer | KanbanColumn::ToReview => TaskGroup::WaitingForYou,
        KanbanColumn::Failed | KanbanColumn::Interrupted | KanbanColumn::PausedQuota => {
            TaskGroup::Attention
        }
        KanbanColumn::Todo => TaskGroup::Todo,
        _ => TaskGroup::Other,
    }
}

/// The groups of the cockpit list, "Waiting for you" first (the default selection comes from it).
pub fn group_tasks(
    tasks: &[TaskCard],
    inbox: &[Decision],
    project: Option<&str>,
) -> Vec<(TaskGroup, Vec<TaskCard>)> {
    [
        TaskGroup::WaitingForYou,
        TaskGroup::Attention,
        TaskGroup::InProgress,
        TaskGroup::Todo,
        TaskGroup::Other,
    ]
    .into_iter()
    .map(|group| {
        let cards = tasks
            .iter()
            .filter(|t| {
                project.is_none_or(|p| t.project.as_str() == p) && task_group(t, inbox) == group
            })
            .cloned()
            .collect::<Vec<_>>();
        (group, cards)
    })
    .filter(|(_, cards)| !cards.is_empty())
    .collect()
}

/// Dot of a task in a list: `Some(color)` = filled, `None` = ring ("to do").
pub fn task_dot(card: &TaskCard) -> Option<u32> {
    match task_state(card) {
        TaskState::Todo => None,
        state => Some(state.family().color()),
    }
}

/// Second line of a task in a list.
/// Joins the non-empty parts of a meta line with " · ", so an empty part never leaves a
/// dangling separator ("honeypot ·").
pub fn join_meta<I, S>(parts: I) -> String
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    parts
        .into_iter()
        .filter_map(|p| {
            let p = p.as_ref().trim();
            (!p.is_empty()).then(|| p.to_owned())
        })
        .collect::<Vec<_>>()
        .join(" \u{b7} ")
}

pub fn task_meta(card: &TaskCard) -> String {
    if let Some(title) = &card.depends_on_title {
        return trf("ui.tasks.meta.depends_on", &[("title", title.clone())]).to_string();
    }
    if let Some(Badge::Scheduled(when)) = card
        .badges
        .iter()
        .find(|b| matches!(b, Badge::Scheduled(_)))
    {
        return trf(
            "ui.tasks.meta.scheduled",
            &[("when", scheduled_when(*when))],
        )
        .to_string();
    }
    match (&card.current_step, card.minutes) {
        (Some(step), Some(min)) => format!("{step} · {}", trn("ui.kanban.badge.minutes", min)),
        (Some(step), None) => step.clone(),
        _ => card.orchestration.clone(),
    }
}

// ---------------------------------------------------------------- state families

/// The five state families (DESIGN.md "States → colors"): one color each, the same everywhere.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StateFamily {
    /// Works on its own (blue).
    Runs,
    /// Waits for the human: answer, review, permission (honey amber).
    YourTurn,
    /// Succeeded (green).
    Done,
    /// To do, waiting for a slot, paused (gray).
    Waiting,
    /// Failed or interrupted (red).
    Problem,
}

impl StateFamily {
    /// Color of the family's dots, icons and group titles (token).
    pub fn color(self) -> u32 {
        match self {
            Self::Runs => theme::RUNNING,
            Self::YourTurn => theme::ACCENT,
            Self::Done => theme::SUCCESS,
            Self::Waiting => theme::TEXT_SUBTLE,
            Self::Problem => theme::DANGER,
        }
    }

    /// `(background, text)` tokens of a chip of the family.
    pub fn chip(self) -> (u32, u32) {
        match self {
            Self::Runs => (theme::RUNNING_BG, theme::RUNNING_TEXT),
            Self::YourTurn => (theme::SURFACE_MUTED, theme::ACCENT_TEXT_ON_SOFT),
            Self::Done => (theme::SUCCESS_BG, theme::SUCCESS_TEXT),
            Self::Waiting => (theme::SURFACE_MUTED, theme::TEXT_STRONG_MUTED),
            Self::Problem => (theme::DANGER_BG, theme::DANGER),
        }
    }
}

/// The state of a task as the screens tell it: the status of its latest execution, refined
/// (a queued execution waits for a slot, a permission is not a question).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TaskState {
    Todo,
    /// Queued, or started but every next agent waits for a harness slot. Not running.
    WaitingSlot,
    Running,
    Paused,
    PausedQuota,
    /// Waits for an answer (question, plan, failed step).
    Answer,
    /// Waits for a permission.
    Permission,
    /// Waits for the human review.
    Review,
    Done,
    Failed,
    Interrupted,
    Cancelled,
}

impl TaskState {
    /// The state of an execution status. `waits_slot`: its agents wait for a harness slot.
    pub fn of_status(status: Option<ExecutionStatus>, waits_slot: bool) -> Self {
        match status {
            None => Self::Todo,
            Some(ExecutionStatus::Queued) => Self::WaitingSlot,
            Some(ExecutionStatus::Running) if waits_slot => Self::WaitingSlot,
            Some(ExecutionStatus::Running) => Self::Running,
            Some(ExecutionStatus::WaitingAnswer) => Self::Answer,
            Some(ExecutionStatus::WaitingReview) => Self::Review,
            Some(ExecutionStatus::PausedQuota) => Self::PausedQuota,
            Some(ExecutionStatus::Paused) => Self::Paused,
            Some(ExecutionStatus::Interrupted) => Self::Interrupted,
            Some(ExecutionStatus::Succeeded) => Self::Done,
            Some(ExecutionStatus::Failed) => Self::Failed,
            Some(ExecutionStatus::Cancelled) => Self::Cancelled,
        }
    }

    pub fn family(self) -> StateFamily {
        match self {
            Self::Running => StateFamily::Runs,
            Self::Answer | Self::Permission | Self::Review => StateFamily::YourTurn,
            Self::Done => StateFamily::Done,
            Self::Todo | Self::WaitingSlot | Self::Paused | Self::PausedQuota | Self::Cancelled => {
                StateFamily::Waiting
            }
            Self::Failed | Self::Interrupted => StateFamily::Problem,
        }
    }

    /// The shape of the state: color is never the only signal.
    pub fn icon(self) -> AppIcon {
        match self {
            Self::Todo => AppIcon::CircleTodo,
            Self::WaitingSlot => AppIcon::StateWaitingSlot,
            Self::Running => AppIcon::StateRunning,
            Self::Paused => AppIcon::StatePaused,
            Self::PausedQuota => AppIcon::StatePausedQuota,
            Self::Answer => AppIcon::HumanGate,
            Self::Permission => AppIcon::Permission,
            Self::Review => AppIcon::Diff,
            Self::Done => AppIcon::CircleCheck,
            Self::Failed => AppIcon::CircleX,
            Self::Interrupted => AppIcon::CircleAlert,
            Self::Cancelled => AppIcon::StateCancelled,
        }
    }

    /// The state in words ("En cours", "En attente d'une place").
    pub fn label_key(self) -> &'static str {
        match self {
            Self::Todo => "ui.state.todo",
            Self::WaitingSlot => "ui.state.waiting_slot",
            Self::Running => "ui.status.running",
            Self::Paused => "ui.status.paused",
            Self::PausedQuota => "ui.status.paused_quota",
            Self::Answer => "ui.status.waiting_answer",
            Self::Permission => "ui.state.permission",
            Self::Review => "ui.status.waiting_review",
            Self::Done => "ui.status.succeeded",
            Self::Failed => "ui.status.failed",
            Self::Interrupted => "ui.status.interrupted",
            Self::Cancelled => "ui.status.cancelled",
        }
    }
}

/// The state of a task: the one function every list, card and counter reads.
pub fn task_state(card: &TaskCard) -> TaskState {
    match TaskState::of_status(card.status, card.activity.waiting_slot.is_some()) {
        TaskState::Answer if card.badges.contains(&Badge::PermissionAsked) => TaskState::Permission,
        state => state,
    }
}

// ---------------------------------------------------------------- counts (one number, one definition)

/// True when the task waits for the human: an open decision, or a status that waits for them.
/// A decision of one of its workstreams counts for the parent task.
pub fn waits_for_you(card: &TaskCard, inbox: &[Decision]) -> bool {
    task_state(card).family() == StateFamily::YourTurn || inbox.iter().any(|d| d.concerns(&card.id))
}

/// What waits for the human: the header badge, the Home and the task list show this count.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct YourTurnCount {
    /// Open decisions.
    pub decisions: usize,
    /// Tasks that wait for the human (with a decision or a status that waits for them).
    pub tasks: usize,
}

/// Counts what waits for the human in `project` (`None` = every project).
pub fn your_turn_count(
    tasks: &[TaskCard],
    inbox: &[Decision],
    project: Option<&str>,
) -> YourTurnCount {
    let in_project = |p: &ProjectId| project.is_none_or(|want| p.as_str() == want);
    let inbox: Vec<Decision> = inbox
        .iter()
        .filter(|d| in_project(d.owner_project()))
        .cloned()
        .collect();
    // A workstream counts as its parent: one task, one line.
    let mut ids: Vec<&TaskId> = tasks
        .iter()
        .filter(|t| {
            let project = t.live_parent().map_or(&t.project, |p| &p.project);
            in_project(project) && waits_for_you(t, &inbox)
        })
        .map(|t| t.live_parent().map_or(&t.id, |p| &p.task))
        .collect();
    // A decision of a task the list does not hold (closed meanwhile) still waits.
    ids.extend(inbox.iter().map(|d| d.owner_task()));
    ids.sort();
    ids.dedup();
    YourTurnCount {
        decisions: inbox.len(),
        tasks: ids.len(),
    }
}

/// "7 décisions sur 5 tâches", "1 décision sur 1 tâche", "2 tâches" (reviews without decision).
pub fn your_turn_text(count: YourTurnCount) -> String {
    match (count.decisions, count.tasks) {
        (0, 0) => tr("ui.count.nothing_waits").to_string(),
        (0, tasks) => trn("ui.cockpit.task_count", tasks).to_string(),
        (decisions, tasks) => format!(
            "{} {}",
            trn("ui.count.decisions", decisions),
            trn("ui.count.on_tasks", tasks)
        ),
    }
}

/// Tasks that work on their own and tasks that wait for a harness slot.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct LiveCounts {
    pub running: usize,
    pub waiting_slot: usize,
}

/// The header counters and the Home groups count with this function.
pub fn live_counts(tasks: &[TaskCard], project: Option<&str>) -> LiveCounts {
    let mut counts = LiveCounts::default();
    for card in tasks
        .iter()
        .filter(|t| project.is_none_or(|p| t.project.as_str() == p))
    {
        match task_state(card) {
            TaskState::Running => counts.running += 1,
            TaskState::WaitingSlot => counts.waiting_slot += 1,
            _ => {}
        }
    }
    counts
}

/// "2 actifs", "2 en attente" (header counters, never "+2").
pub fn live_counts_texts(counts: LiveCounts) -> (String, String) {
    (
        trn("ui.count.active", counts.running).to_string(),
        trn("ui.count.waiting_slot", counts.waiting_slot).to_string(),
    )
}

// ---------------------------------------------------------------- Home dashboard

/// The groups of the Home, in this order. Empty groups are hidden.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HomeGroup {
    /// "À toi": decisions and reviews.
    YourTurn,
    /// "Avancent seules": running.
    Running,
    /// "En attente d'une place".
    WaitingSlot,
    /// "À reprendre": failed, interrupted, paused.
    ToResume,
    /// "Terminées aujourd'hui" (folded).
    DoneToday,
}

impl HomeGroup {
    pub const ORDER: [HomeGroup; 5] = [
        HomeGroup::YourTurn,
        HomeGroup::Running,
        HomeGroup::WaitingSlot,
        HomeGroup::ToResume,
        HomeGroup::DoneToday,
    ];

    pub fn title_key(self) -> &'static str {
        match self {
            Self::YourTurn => "ui.home.group.your_turn",
            Self::Running => "ui.home.group.running",
            Self::WaitingSlot => "ui.home.group.waiting_slot",
            Self::ToResume => "ui.home.group.to_resume",
            Self::DoneToday => "ui.home.group.done_today",
        }
    }

    /// The family whose color marks the group title.
    pub fn family(self) -> StateFamily {
        match self {
            Self::YourTurn => StateFamily::YourTurn,
            Self::Running => StateFamily::Runs,
            Self::WaitingSlot => StateFamily::Waiting,
            Self::ToResume => StateFamily::Problem,
            Self::DoneToday => StateFamily::Done,
        }
    }
}

/// The Home group of a task, `None` when the Home does not show it (to do, cancelled, done
/// before `day_start`).
pub fn home_group(
    card: &TaskCard,
    inbox: &[Decision],
    day_start: jiff::Timestamp,
) -> Option<HomeGroup> {
    // A workstream folds into its parent.
    if card.live_parent().is_some() {
        return None;
    }
    let own = own_home_group(card, inbox, day_start);
    // A parent takes the state of its most urgent part (DESIGN.md "Dashboard").
    let parts = card.workstreams.as_ref().and_then(|w| match w.family {
        honeypot_core::StateFamily::YourTurn => Some(HomeGroup::YourTurn),
        honeypot_core::StateFamily::Problem => Some(HomeGroup::ToResume),
        honeypot_core::StateFamily::Runs => Some(HomeGroup::Running),
        honeypot_core::StateFamily::Waiting | honeypot_core::StateFamily::Done => None,
    });
    [own, parts]
        .into_iter()
        .flatten()
        .min_by_key(|g| g.urgency())
}

impl HomeGroup {
    /// Your turn → problem → runs → waiting → done.
    fn urgency(self) -> u8 {
        match self {
            Self::YourTurn => 0,
            Self::ToResume => 1,
            Self::Running => 2,
            Self::WaitingSlot => 3,
            Self::DoneToday => 4,
        }
    }
}

/// The group of a task's own run, its workstreams aside.
fn own_home_group(
    card: &TaskCard,
    inbox: &[Decision],
    day_start: jiff::Timestamp,
) -> Option<HomeGroup> {
    if waits_for_you(card, inbox) {
        return Some(HomeGroup::YourTurn);
    }
    match task_state(card) {
        TaskState::Running => Some(HomeGroup::Running),
        TaskState::WaitingSlot => Some(HomeGroup::WaitingSlot),
        TaskState::Failed | TaskState::Interrupted | TaskState::PausedQuota | TaskState::Paused => {
            Some(HomeGroup::ToResume)
        }
        TaskState::Done
            if card
                .activity
                .last_event_at
                .is_some_and(|at| at >= day_start) =>
        {
            Some(HomeGroup::DoneToday)
        }
        _ => None,
    }
}

/// One line of the Home: everything readable without a hover.
#[derive(Debug, Clone, PartialEq)]
pub struct HomeRow {
    pub card: TaskCard,
    pub state: TaskState,
    /// "3/7 · implementation".
    pub step: Option<String>,
    /// Why it waits or stopped: "permission · 2 min", the failure reason, "claude".
    pub reason: Option<String>,
    /// "depuis 12 min", or "il y a 2 h" for a done task.
    pub since: Option<String>,
    /// "silencieux depuis 9 min" when a running task's agents went quiet.
    pub quiet: Option<String>,
    /// Open decisions of the task.
    pub decisions: usize,
    /// The task waits for its human review (its row opens the review screen).
    pub review: bool,
    /// Its workstreams, as the compact strip of the line.
    pub workstreams: Vec<WorkstreamPill>,
    /// The state its icon shows: the group's family wins over the task's own run (a running
    /// parent whose workstream waits for you shows the amber hand).
    pub badge: TaskState,
    /// Why the task is stuck (its stall alert, in one sentence): the row shows a "stuck" badge.
    pub stuck: Option<String>,
}

/// The state a Home line shows for `state` in `group`: the same family as its group.
pub fn home_badge(state: TaskState, group: HomeGroup) -> TaskState {
    let family = state.family();
    match group {
        HomeGroup::YourTurn if family != StateFamily::YourTurn => TaskState::Answer,
        HomeGroup::ToResume if family != StateFamily::Problem => TaskState::Interrupted,
        HomeGroup::Running if family != StateFamily::Runs => TaskState::Running,
        _ => state,
    }
}

/// "fait partie de Nouvelle API des inscriptions": the marker of a workstream's task in lists.
pub fn part_of_text(card: &TaskCard) -> Option<String> {
    let parent = card.live_parent()?;
    Some(trf("ui.workstream.part_of_task", &[("task", parent.label())]).to_string())
}

/// "3/7 · implementation", "3/7", or the step id alone.
pub fn step_progress(card: &TaskCard) -> Option<String> {
    let number = card
        .activity
        .step_number
        .filter(|_| card.steps_total > 0)
        .map(|n| format!("{}/{}", n.min(card.steps_total), card.steps_total));
    match (number, &card.current_step) {
        (Some(n), Some(step)) => Some(format!("{n} \u{b7} {step}")),
        (Some(n), None) => Some(n),
        (None, Some(step)) => Some(step.clone()),
        (None, None) => None,
    }
}

/// First letter in lower case: a label used inside a sentence ("Permission" → "permission").
fn lower_first(text: &str) -> String {
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => first.to_lowercase().chain(chars).collect(),
        None => String::new(),
    }
}

/// The decision of a task to show first: one that blocks an agent, then the oldest.
fn first_decision<'a>(decisions: &[&'a Decision]) -> Option<&'a Decision> {
    decisions.iter().copied().min_by_key(|d| {
        (
            decision_group(d) != DecisionGroup::BlocksAgent,
            std::cmp::Reverse(d.minutes_ago),
        )
    })
}

fn home_row(
    card: &TaskCard,
    group: HomeGroup,
    inbox: &[Decision],
    now: jiff::Timestamp,
) -> HomeRow {
    let state = task_state(card);
    let decisions: Vec<&Decision> = inbox.iter().filter(|d| d.concerns(&card.id)).collect();
    let age = |at: Option<jiff::Timestamp>| at.map(|at| seconds_since(at, now));
    let since_text =
        |seconds: u64| trf("ui.home.since", &[("duration", format_span(seconds))]).to_string();
    let reason = match group {
        HomeGroup::YourTurn => match first_decision(&decisions) {
            Some(first) => {
                let kind = lower_first(&tr(decision_kind(first).label_key()));
                let mut text = format!("{kind} \u{b7} {}", format_duration(first.minutes_ago));
                if decisions.len() > 1 {
                    text = format!(
                        "{text} \u{b7} {}",
                        trn("ui.count.decisions", decisions.len())
                    );
                }
                Some(text)
            }
            None => Some(lower_first(&tr(state.label_key()))),
        },
        HomeGroup::WaitingSlot => card
            .activity
            .waiting_slot
            .clone()
            .filter(|quota| !quota.is_empty())
            .map(|quota| trf("ui.home.waiting_for", &[("quota", quota)]).to_string()),
        HomeGroup::ToResume => Some(
            card.activity
                .reason
                .clone()
                .filter(|r| !r.trim().is_empty())
                .unwrap_or_else(|| lower_first(&tr(state.label_key()))),
        ),
        HomeGroup::Running | HomeGroup::DoneToday => None,
    };
    let since = match group {
        HomeGroup::DoneToday => age(card.activity.last_event_at).map(format_age_seconds),
        HomeGroup::Running => {
            age(card.activity.step_started_at.or(card.activity.started_at)).map(since_text)
        }
        _ => age(card
            .activity
            .last_event_at
            .or(card.activity.step_started_at))
        .map(since_text),
    };
    let quiet = match (state, age(card.activity.last_event_at)) {
        (TaskState::Running, Some(seconds)) if seconds >= LANE_IDLE_SECONDS => {
            Some(trf("ui.lane.idle_for", &[("duration", format_span(seconds))]).to_string())
        }
        _ => None,
    };
    HomeRow {
        card: card.clone(),
        state,
        step: step_progress(card),
        reason,
        since,
        quiet,
        decisions: decisions.len(),
        review: state == TaskState::Review,
        workstreams: card.workstream_list().iter().map(workstream_pill).collect(),
        badge: home_badge(state, group),
        stuck: stall_reason_of(inbox, &card.project, &card.id),
    }
}

/// Sort key inside a group: what waits longest first, quiet agents first, latest done first.
fn home_order(row: &HomeRow, group: HomeGroup, inbox: &[Decision]) -> (bool, i64) {
    let last = row
        .card
        .activity
        .last_event_at
        .map_or(0, |at| at.as_second());
    match group {
        HomeGroup::YourTurn => {
            let decisions: Vec<&Decision> =
                inbox.iter().filter(|d| d.concerns(&row.card.id)).collect();
            match first_decision(&decisions) {
                Some(first) => (
                    decision_group(first) != DecisionGroup::BlocksAgent,
                    -i64::from(first.minutes_ago),
                ),
                None => (true, last),
            }
        }
        HomeGroup::Running => (row.quiet.is_none(), last),
        HomeGroup::WaitingSlot => (false, last),
        HomeGroup::ToResume | HomeGroup::DoneToday => (false, -last),
    }
}

/// What the Home shows: its groups and the numbers of its summary line.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct HomeVm {
    pub groups: Vec<(HomeGroup, Vec<HomeRow>)>,
    pub your_turn: YourTurnCount,
    pub live: LiveCounts,
    pub done_today: usize,
    pub to_resume: usize,
    /// The earliest start of an execution shown today ("Depuis 9 h 10").
    pub since: Option<jiff::Timestamp>,
}

impl HomeVm {
    pub fn rows(&self, group: HomeGroup) -> &[HomeRow] {
        self.groups
            .iter()
            .find(|(g, _)| *g == group)
            .map_or(&[], |(_, rows)| rows.as_slice())
    }

    /// Nothing waits for the human: no decision, nothing to resume.
    pub fn calm(&self) -> bool {
        self.rows(HomeGroup::YourTurn).is_empty() && self.rows(HomeGroup::ToResume).is_empty()
    }
}

/// The Home of `project` (`None` = every project). `day_start` is the start of the local day
/// (the "done today" group and the summary count from it).
pub fn home_view(
    tasks: &[TaskCard],
    inbox: &[Decision],
    project: Option<&str>,
    now: jiff::Timestamp,
    day_start: jiff::Timestamp,
) -> HomeVm {
    let visible: Vec<&TaskCard> = tasks
        .iter()
        .filter(|t| project.is_none_or(|p| t.project.as_str() == p))
        .collect();
    let inbox: Vec<Decision> = inbox
        .iter()
        .filter(|d| project.is_none_or(|p| d.owner_project().as_str() == p))
        .cloned()
        .collect();
    let groups: Vec<(HomeGroup, Vec<HomeRow>)> = HomeGroup::ORDER
        .into_iter()
        .map(|group| {
            let mut rows: Vec<HomeRow> = visible
                .iter()
                .filter(|t| home_group(t, &inbox, day_start) == Some(group))
                .map(|t| home_row(t, group, &inbox, now))
                .collect();
            rows.sort_by_key(|row| home_order(row, group, &inbox));
            (group, rows)
        })
        .filter(|(_, rows)| !rows.is_empty())
        .collect();
    let count = |group: HomeGroup| {
        groups
            .iter()
            .find(|(g, _)| *g == group)
            .map_or(0, |(_, rows)| rows.len())
    };
    let since = groups
        .iter()
        .flat_map(|(_, rows)| rows.iter())
        .filter_map(|row| row.card.activity.started_at)
        .filter(|at| *at >= day_start)
        .min();
    HomeVm {
        your_turn: your_turn_count(tasks, &inbox, project),
        live: live_counts(tasks, project),
        done_today: count(HomeGroup::DoneToday),
        to_resume: count(HomeGroup::ToResume),
        since,
        groups,
    }
}

// ---------------------------------------------------------------- workstreams (§8)

/// The family of the service's state family.
pub fn family_of(family: honeypot_core::StateFamily) -> StateFamily {
    match family {
        honeypot_core::StateFamily::YourTurn => StateFamily::YourTurn,
        honeypot_core::StateFamily::Problem => StateFamily::Problem,
        honeypot_core::StateFamily::Runs => StateFamily::Runs,
        honeypot_core::StateFamily::Waiting => StateFamily::Waiting,
        honeypot_core::StateFamily::Done => StateFamily::Done,
    }
}

/// One part of a parent task, as a pill (task screen) or a strip item (Home).
#[derive(Debug, Clone, PartialEq)]
pub struct WorkstreamPill {
    /// The project, by name.
    pub project: String,
    pub task: TaskId,
    pub title: String,
    pub family: StateFamily,
    pub icon: AppIcon,
    /// Short state of the pill: "à toi", "étape 3/6", "terminé", "en attente de lancement".
    pub state: String,
    /// One word for the Home strip: "à toi", "avance", "terminé".
    pub word: String,
    /// It needs the human: the only amber pill.
    pub your_turn: bool,
}

/// The pill of a workstream.
pub fn workstream_pill(ws: &Workstream) -> WorkstreamPill {
    use honeypot_core::WorkstreamEnd;
    let family = family_of(ws.family);
    let step = (ws.steps_total > 0).then(|| {
        trf(
            "ui.workstream.state.step",
            &[
                ("n", (ws.steps_done + 1).min(ws.steps_total).to_string()),
                ("total", ws.steps_total.to_string()),
            ],
        )
        .to_string()
    });
    let (key, icon) = if !ws.available {
        ("ui.workstream.state.gone", AppIcon::Kept)
    } else if ws.launch_pending {
        ("ui.workstream.state.launch_pending", AppIcon::Play)
    } else if let Some(end) = ws.end {
        match end {
            WorkstreamEnd::Done => ("ui.workstream.state.done", AppIcon::CircleCheck),
            WorkstreamEnd::Failed => ("ui.workstream.state.failed", AppIcon::CircleX),
            WorkstreamEnd::Cancelled => ("ui.workstream.state.cancelled", AppIcon::StateCancelled),
            WorkstreamEnd::Refused => ("ui.workstream.state.refused", AppIcon::StateCancelled),
        }
    } else if ws.closed {
        ("ui.workstream.state.closed", AppIcon::Archive)
    } else {
        match family {
            StateFamily::YourTurn => ("ui.workstream.state.your_turn", AppIcon::HumanGate),
            StateFamily::Runs => ("ui.workstream.state.runs", AppIcon::StateRunning),
            StateFamily::Problem => ("ui.workstream.state.problem", AppIcon::CircleAlert),
            StateFamily::Done => ("ui.workstream.state.done", AppIcon::CircleCheck),
            StateFamily::Waiting
                if ws.start == honeypot_core::WorkstreamStart::AfterParent
                    && ws.status.is_none() =>
            {
                (
                    "ui.workstream.state.after_parent",
                    AppIcon::StateWaitingSlot,
                )
            }
            StateFamily::Waiting => ("ui.workstream.state.waiting", AppIcon::CircleTodo),
        }
    };
    let word = tr(key).to_string();
    let state = match (key, step) {
        ("ui.workstream.state.runs", Some(step)) => step,
        _ => word.clone(),
    };
    WorkstreamPill {
        project: ws.project_label(),
        task: ws.task.clone(),
        title: ws.title.clone(),
        family,
        icon,
        state,
        word,
        your_turn: family == StateFamily::YourTurn,
    }
}

/// The first pill of a parent: its own run.
pub fn own_pill(card: &TaskCard, inbox: &[Decision]) -> WorkstreamPill {
    let state = task_state(card);
    let own_decision = inbox.iter().any(|d| d.task == card.id);
    let your_turn = state.family() == StateFamily::YourTurn || own_decision;
    let family = if own_decision {
        StateFamily::YourTurn
    } else {
        state.family()
    };
    let word = if your_turn {
        tr("ui.workstream.state.your_turn").to_string()
    } else {
        lower_first(&tr(state.label_key()))
    };
    let text = match (state, card.activity.step_number) {
        (TaskState::Running, Some(n)) if card.steps_total > 0 && !your_turn => trf(
            "ui.workstream.state.step",
            &[
                ("n", n.min(card.steps_total).to_string()),
                ("total", card.steps_total.to_string()),
            ],
        )
        .to_string(),
        _ => word.clone(),
    };
    WorkstreamPill {
        project: card.project_label(),
        task: card.id.clone(),
        title: card.title.clone(),
        family,
        icon: if own_decision && state.family() != StateFamily::YourTurn {
            AppIcon::HumanGate
        } else {
            state.icon()
        },
        state: text,
        word,
        your_turn,
    }
}

/// "2 workstreams :" before the Home strip.
pub fn workstream_strip_label(count: usize) -> String {
    trn("ui.workstream.strip", count).to_string()
}

/// Why an `ask_parent` question reached the human (`None` for the other decisions).
pub fn escalation_text(decision: &Decision) -> Option<String> {
    let escalation = decision.link.as_ref()?.escalation.as_ref()?;
    Some(match escalation.why {
        honeypot_core::QuestionEscalation::Supervisor => {
            match escalation.note.as_deref().filter(|n| !n.trim().is_empty()) {
                Some(note) => trf(
                    "ui.workstream.escalated.supervisor_note",
                    &[("note", note.to_owned())],
                )
                .to_string(),
                None => tr("ui.workstream.escalated.supervisor").to_string(),
            }
        }
        honeypot_core::QuestionEscalation::Timeout => {
            tr("ui.workstream.escalated.timeout").to_string()
        }
        honeypot_core::QuestionEscalation::NoSupervisor => {
            tr("ui.workstream.escalated.no_supervisor").to_string()
        }
    })
}

/// Longest error excerpt in the one-line reason of a stuck-task alert.
const STALL_ERROR_CHARS: usize = 100;

/// First line of an error, at most [`STALL_ERROR_CHARS`] characters.
fn error_excerpt(error: &str) -> String {
    let line = error.lines().map(str::trim).find(|l| !l.is_empty());
    let line = line.unwrap_or_default();
    if line.chars().count() <= STALL_ERROR_CHARS {
        return line.to_owned();
    }
    let cut: String = line.chars().take(STALL_ERROR_CHARS - 1).collect();
    format!("{}…", cut.trim_end())
}

type TranslateFn<'a> = dyn Fn(&str, &[(&str, String)]) -> String + 'a;

/// The one sentence of a stall alert, in the language `translate` speaks. A detail the service
/// did not send falls back to a sentence without it.
pub fn stall_sentence_with(
    translate: &TranslateFn<'_>,
    rule: StallRule,
    details: &StallDetails,
) -> String {
    match rule {
        StallRule::NoProgress => match details.minutes {
            Some(minutes) => translate("ui.stall.no_progress", &[("minutes", minutes.to_string())]),
            None => translate("ui.stall.no_progress_plain", &[]),
        },
        StallRule::RepeatedError => {
            let count = details.count.unwrap_or(0).to_string();
            let excerpt = details.error.as_deref().map(error_excerpt);
            match excerpt.filter(|e| !e.is_empty()) {
                Some(error) => translate(
                    "ui.stall.repeated_error",
                    &[("count", count), ("error", error)],
                ),
                None => translate("ui.stall.repeated_error_plain", &[("count", count)]),
            }
        }
        StallRule::LoopNearMax => match (details.iteration, details.max_iterations) {
            (Some(iteration), Some(max)) => translate(
                "ui.stall.loop_near_max",
                &[
                    ("iteration", iteration.to_string()),
                    ("max", max.to_string()),
                ],
            ),
            _ => translate("ui.stall.loop_near_max_plain", &[]),
        },
    }
}

/// [`stall_sentence_with`] in the language of the UI.
pub fn stall_sentence(rule: StallRule, details: &StallDetails) -> String {
    stall_sentence_with(&honeypot_i18n::translate, rule, details)
}

/// The stall alert of a task, matched by project and task (the "stuck" badge of the lists).
pub fn stall_alert_of<'a>(
    inbox: &'a [Decision],
    project: &ProjectId,
    task: &TaskId,
) -> Option<&'a Decision> {
    inbox.iter().find(|d| {
        matches!(d.body, DecisionBody::StuckAlert { .. })
            && &d.project == project
            && &d.task == task
    })
}

/// The one-line reason a task is stuck, when it has a stall alert.
pub fn stall_reason_of(inbox: &[Decision], project: &ProjectId, task: &TaskId) -> Option<String> {
    match &stall_alert_of(inbox, project, task)?.body {
        DecisionBody::StuckAlert { rule, details, .. } => Some(stall_sentence(*rule, details)),
        _ => None,
    }
}

/// "Site web · agent dev": where a workstream decision comes from.
pub fn decision_origin(decision: &Decision) -> Option<String> {
    let link = decision.link.as_ref()?;
    let project = project_label(&decision.project, &decision.project_name);
    Some(match link.agent.as_deref().filter(|a| !a.is_empty()) {
        Some(agent) => join_meta([
            project,
            trf("ui.workstream.agent", &[("agent", agent.to_owned())]).to_string(),
        ]),
        None => project,
    })
}

/// The questions the parent supervisor settled (answered by an agent), for the activity tab.
pub fn settled_questions(questions: &[RoutedQuestion]) -> Vec<&RoutedQuestion> {
    questions
        .iter()
        .filter(|q| q.answer.is_some() && q.answered_by.as_deref().is_some_and(|a| !a.is_empty()))
        .collect()
}

/// "9 h 10" (FR) or "9:10" (EN): a time of day.
pub fn clock_text(hour: i8, minute: i8) -> String {
    trf(
        "ui.time.clock",
        &[("h", hour.to_string()), ("m", format!("{minute:02}"))],
    )
    .to_string()
}

/// A planned launch worded for a card, in the local time zone ("today 9:00").
pub fn scheduled_when(at: jiff::Timestamp) -> String {
    relative_when(at, jiff::Timestamp::now(), &jiff::tz::TimeZone::system())
}

/// `at` relative to `now` in `tz`: "today 9:00", "tomorrow 14:30", then "Mon Dec 8, 9:00" (the
/// wording and the clock style come from the catalog). Minutes are dropped on the hour in French.
pub fn relative_when(at: jiff::Timestamp, now: jiff::Timestamp, tz: &jiff::tz::TimeZone) -> String {
    let at = at.to_zoned_datetime(tz.clone());
    let today = now.to_zoned_datetime(tz.clone()).date();
    let date = at.date();
    let time = if at.minute() == 0 {
        trf("ui.time.clock_round", &[("h", at.hour().to_string())]).to_string()
    } else {
        clock_text(at.hour(), at.minute())
    };
    if date == today {
        return trf("ui.time.when.today", &[("time", time)]).to_string();
    }
    if today.tomorrow().is_ok_and(|t| t == date) {
        return trf("ui.time.when.tomorrow", &[("time", time)]).to_string();
    }
    let weekday = format!("ui.time.weekday.{}", date.weekday().to_monday_one_offset());
    let month = format!("ui.time.month.{}", date.month());
    trf(
        "ui.time.when.date",
        &[
            ("weekday", tr(&weekday).to_string()),
            ("day", date.day().to_string()),
            ("month", tr(&month).to_string()),
            ("time", time),
        ],
    )
    .to_string()
}

/// A time of day in the local time zone.
pub fn local_clock(at: jiff::Timestamp) -> String {
    let zoned = at.to_zoned_datetime(jiff::tz::TimeZone::system());
    clock_text(zoned.hour(), zoned.minute())
}

/// Start of the local day of `now`.
pub fn local_day_start(now: jiff::Timestamp) -> jiff::Timestamp {
    now.to_zoned_datetime(jiff::tz::TimeZone::system())
        .start_of_day()
        .map_or(now, |z| z.timestamp())
}

/// "Depuis 9 h 10 : 2 terminées · 1 à reprendre · 3 t'attendent". `since` is the time already
/// written ([`local_clock`]). Zero parts are left out; `None` when every part is zero.
pub fn home_summary_text(vm: &HomeVm, since: Option<String>) -> Option<String> {
    let mut parts = Vec::new();
    if vm.done_today > 0 {
        parts.push(trn("ui.home.summary.done", vm.done_today).to_string());
    }
    if vm.to_resume > 0 {
        parts.push(trn("ui.home.summary.to_resume", vm.to_resume).to_string());
    }
    if vm.your_turn.tasks > 0 {
        parts.push(trn("ui.home.summary.your_turn", vm.your_turn.tasks).to_string());
    }
    if vm.live.running > 0 {
        parts.push(trn("ui.home.summary.running", vm.live.running).to_string());
    }
    if parts.is_empty() {
        return None;
    }
    let parts = join_meta(parts);
    Some(match since {
        Some(time) => trf("ui.home.summary.since", &[("time", time), ("parts", parts)]).to_string(),
        None => trf("ui.home.summary.today", &[("parts", parts)]).to_string(),
    })
}

/// The empty state of the Home: "Rien ne t'attend." then what runs.
pub fn home_calm_text(vm: &HomeVm) -> (String, String) {
    let detail = match (vm.live.running, vm.live.waiting_slot) {
        (0, 0) => tr("ui.home.calm.idle").to_string(),
        (running, 0) => trn("ui.home.calm.running", running).to_string(),
        (0, waiting) => trn("ui.home.calm.waiting", waiting).to_string(),
        (running, waiting) => format!(
            "{} {}",
            trn("ui.home.calm.running", running),
            trn("ui.home.calm.waiting", waiting)
        ),
    };
    (tr("ui.home.calm.title").to_string(), detail)
}

// ---------------------------------------------------------------- steps and lanes

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StepVisual {
    Done,
    Running,
    Human,
    Todo,
    Failed,
}

pub fn step_visual(step: &StepView) -> StepVisual {
    match (step.state, step.kind) {
        (StepState::Succeeded | StepState::Skipped, _) => StepVisual::Done,
        (StepState::Running, _) => StepVisual::Running,
        (StepState::Failed, _) => StepVisual::Failed,
        (StepState::WaitingHuman, _) | (StepState::Queued, StepKind::HumanGate) => {
            StepVisual::Human
        }
        (StepState::Queued, _) => StepVisual::Todo,
    }
}

pub fn step_kind_key(kind: StepKind) -> &'static str {
    match kind {
        StepKind::Agent => "ui.step.kind.agent",
        StepKind::Supervised => "ui.step.kind.supervised",
        StepKind::HumanGate => "ui.step.kind.human_gate",
        StepKind::Action => "ui.step.kind.action",
        StepKind::Loop => "ui.step.kind.loop",
    }
}

/// "supervised · 3 agents": the kind, then the technical detail. For a human gate the detail
/// starts with the raw YAML gate kind ("review", "question"): known kinds go through the catalog.
pub fn step_meta(step: &StepView) -> String {
    let kind = tr(step_kind_key(step.kind));
    if step.detail.is_empty() {
        return kind.to_string();
    }
    let detail = if step.kind == StepKind::HumanGate {
        let (gate, rest) = match step.detail.split_once(" · ") {
            Some((gate, rest)) => (gate, Some(rest)),
            None => (step.detail.as_str(), None),
        };
        let gate = match gate {
            "review" => tr("ui.step.gate.review").to_string(),
            "question" => tr("ui.step.gate.question").to_string(),
            other => other.to_owned(),
        };
        match rest {
            Some(rest) => format!("{gate} · {rest}"),
            None => gate,
        }
    } else {
        step.detail.clone()
    };
    format!("{kind} · {detail}")
}

/// "started 5 min ago" for the step that runs or waits for the human, when its start is known.
pub fn step_started_text(step: &StepView, now: jiff::Timestamp) -> Option<String> {
    if !matches!(step.state, StepState::Running | StepState::WaitingHuman) {
        return None;
    }
    let started = step.started_at?;
    Some(
        trf(
            "ui.cockpit.step_started",
            &[("age", format_age_seconds(seconds_since(started, now)))],
        )
        .to_string(),
    )
}

/// How long an ended step ran ("4 min"), when both ends are known.
pub fn step_duration(step: &StepView) -> Option<String> {
    let (started, ended) = (step.started_at?, step.ended_at?);
    Some(format_span(seconds_since(started, ended)))
}

/// An agent silent for this long while it works is shown as idle (it may be stuck).
pub const LANE_IDLE_SECONDS: u64 = 5 * 60;

/// The last activity of a lane, as shown under its status.
#[derive(Debug, Clone, PartialEq)]
pub struct LaneActivity {
    /// "12 s ago", or "quiet for 7 min" when idle.
    pub text: String,
    /// Tooltip: the full sentence.
    pub tip: String,
    /// Working, but silent for [`LANE_IDLE_SECONDS`] or more.
    pub idle: bool,
}

pub fn lane_activity(lane: &LaneView, now: jiff::Timestamp) -> Option<LaneActivity> {
    let seconds = seconds_since(lane.last_activity?, now);
    let age = format_age_seconds(seconds);
    // Only an agent that should be working can be idle: one waiting (for a slot, an agent or
    // the human) or finished is silent on purpose.
    let working = matches!(
        lane.status,
        LaneStatus::Writing | LaneStatus::RunningTests | LaneStatus::Reading
    );
    let idle = working && seconds >= LANE_IDLE_SECONDS;
    let tip = trf("ui.lane.last_activity", &[("age", age.clone())]).to_string();
    if idle {
        let duration = format_span(seconds);
        Some(LaneActivity {
            text: trf("ui.lane.idle_for", &[("duration", duration.clone())]).to_string(),
            tip: format!(
                "{tip}\n{}",
                trf("ui.lane.idle_help", &[("duration", duration)])
            ),
            idle,
        })
    } else {
        Some(LaneActivity {
            text: age,
            tip,
            idle,
        })
    }
}

pub fn lane_status_text(status: &LaneStatus) -> (String, u32) {
    match status {
        LaneStatus::WaitingFor(name) => (
            trf("ui.lane.waiting_for", &[("name", name.clone())]).to_string(),
            theme::TEXT_SUBTLE,
        ),
        LaneStatus::Writing => (tr("ui.lane.writing").to_string(), theme::WRITE),
        LaneStatus::RunningTests => (tr("ui.lane.running_tests").to_string(), theme::TEXT),
        LaneStatus::Finished => (tr("ui.lane.finished").to_string(), theme::SUCCESS),
        LaneStatus::Reading => (tr("ui.lane.reading").to_string(), theme::TEXT_SUBTLE),
    }
}

pub fn checkpoint_label(label: &CheckpointLabel) -> String {
    match label {
        CheckpointLabel::AfterStep(step) => {
            trf("ui.checkpoint.after_step", &[("step", step.to_string())]).to_string()
        }
        CheckpointLabel::BeforeStep(step) => {
            trf("ui.checkpoint.before_step", &[("step", step.to_string())]).to_string()
        }
        CheckpointLabel::AgentFinished(agent) => {
            trf("ui.checkpoint.agent_finished", &[("agent", agent.clone())]).to_string()
        }
        CheckpointLabel::TestsGreen => tr("ui.checkpoint.tests_green").to_string(),
    }
}

pub fn producer_label(producer: &Producer) -> String {
    match producer {
        Producer::You => tr("ui.artifact.by_you").to_string(),
        Producer::Agent(name) => name.clone(),
        Producer::Engine => tr("ui.artifact.by_engine").to_string(),
    }
}

pub fn status_label_key(status: ExecutionStatus) -> &'static str {
    match status {
        ExecutionStatus::Queued => "ui.status.queued",
        ExecutionStatus::Running => "ui.status.running",
        ExecutionStatus::WaitingAnswer => "ui.status.waiting_answer",
        ExecutionStatus::WaitingReview => "ui.status.waiting_review",
        ExecutionStatus::PausedQuota => "ui.status.paused_quota",
        ExecutionStatus::Paused => "ui.status.paused",
        ExecutionStatus::Interrupted => "ui.status.interrupted",
        ExecutionStatus::Succeeded => "ui.status.succeeded",
        ExecutionStatus::Failed => "ui.status.failed",
        ExecutionStatus::Cancelled => "ui.status.cancelled",
    }
}

/// `(background, text, dot)` tokens of the state chip (DESIGN.md "States to colors").
pub fn status_colors(status: ExecutionStatus) -> (u32, u32, u32) {
    let family = TaskState::of_status(Some(status), false).family();
    let (bg, fg) = family.chip();
    (bg, fg, family.color())
}

// ---------------------------------------------------------------- inbox

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DecisionGroup {
    /// Stuck tasks (stall alerts): urgent, above everything.
    Stuck,
    BlocksAgent,
    Validation,
    Proposals,
}

impl DecisionGroup {
    pub fn title_key(self) -> &'static str {
        match self {
            Self::Stuck => "ui.inbox.group.stuck",
            Self::BlocksAgent => "ui.inbox.group.blocks_agent",
            Self::Validation => "ui.inbox.group.validations",
            Self::Proposals => "ui.inbox.group.proposals",
        }
    }
}

pub fn decision_group(decision: &Decision) -> DecisionGroup {
    match decision.body {
        DecisionBody::Permission { .. }
        | DecisionBody::Question { .. }
        | DecisionBody::StepFailure { .. } => DecisionGroup::BlocksAgent,
        DecisionBody::PlanReview { .. }
        | DecisionBody::DiffReview { .. }
        | DecisionBody::LaunchApproval { .. } => DecisionGroup::Validation,
        DecisionBody::TaskProposal { .. } => DecisionGroup::Proposals,
        DecisionBody::StuckAlert { .. } => DecisionGroup::Stuck,
    }
}

/// Blocked agents come first; inside a group the oldest... the most recent request first, as in
/// the mockup (the service already sorts, this only groups).
pub fn group_decisions(inbox: &[Decision]) -> Vec<(DecisionGroup, Vec<Decision>)> {
    [
        DecisionGroup::Stuck,
        DecisionGroup::BlocksAgent,
        DecisionGroup::Validation,
        DecisionGroup::Proposals,
    ]
    .into_iter()
    .map(|g| {
        (
            g,
            inbox
                .iter()
                .filter(|d| decision_group(d) == g)
                .cloned()
                .collect::<Vec<_>>(),
        )
    })
    .filter(|(_, items)| !items.is_empty())
    .collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DecisionKind {
    Permission,
    Question,
    Plan,
    Diff,
    Failure,
    Proposal,
    Launch,
    Stuck,
}

pub fn decision_kind(decision: &Decision) -> DecisionKind {
    match decision.body {
        DecisionBody::Permission { .. } => DecisionKind::Permission,
        DecisionBody::Question { .. } => DecisionKind::Question,
        DecisionBody::PlanReview { .. } => DecisionKind::Plan,
        DecisionBody::DiffReview { .. } => DecisionKind::Diff,
        DecisionBody::StepFailure { .. } => DecisionKind::Failure,
        DecisionBody::TaskProposal { .. } => DecisionKind::Proposal,
        DecisionBody::LaunchApproval { .. } => DecisionKind::Launch,
        DecisionBody::StuckAlert { .. } => DecisionKind::Stuck,
    }
}

impl DecisionKind {
    pub fn label_key(self) -> &'static str {
        match self {
            Self::Permission => "ui.inbox.kind.permission",
            Self::Question => "ui.inbox.kind.question",
            Self::Plan => "ui.inbox.kind.plan",
            Self::Diff => "ui.inbox.kind.diff",
            Self::Failure => "ui.inbox.kind.failure",
            Self::Proposal => "ui.inbox.kind.proposal",
            Self::Launch => "ui.inbox.kind.launch",
            Self::Stuck => "ui.inbox.kind.stuck",
        }
    }
}

// ------------------------------------------------------- answer choices

/// One answer the human can give to a decision, in the order the card shows them. The digit
/// keys 1, 2, 3… pick them in that order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Choice {
    AllowOnce,
    AllowProject,
    AllowAgent,
    Deny,
    /// One of the options of a question, by index.
    Option(usize),
    PauseTask,
    ApprovePlan,
    PlanChanges,
    OpenReview,
    /// "Have the agents fix it": the failure (and the human's message) goes back to the run.
    FixIt,
    Retry,
    Skip,
    Abort,
    AcceptProposal,
    EditProposal,
    DismissProposal,
    /// Launch a workstream (opens the launch dialog, prefilled from the request).
    Launch,
    /// Dismiss a stall alert until the situation changes.
    DismissAlert,
    /// Refuse that launch (the optional reason goes to the parent supervisor).
    RefuseLaunch,
}

/// The answers of a decision, in display order.
pub fn decision_choices(body: &DecisionBody) -> Vec<Choice> {
    match body {
        DecisionBody::Permission { .. } => vec![
            Choice::AllowOnce,
            Choice::AllowProject,
            Choice::AllowAgent,
            Choice::Deny,
        ],
        DecisionBody::Question { options, .. } => (0..options.len())
            .map(Choice::Option)
            .chain([Choice::PauseTask])
            .collect(),
        DecisionBody::PlanReview { .. } => vec![Choice::ApprovePlan, Choice::PlanChanges],
        DecisionBody::DiffReview { .. } => vec![Choice::OpenReview],
        DecisionBody::StepFailure { .. } => {
            vec![Choice::FixIt, Choice::Retry, Choice::Skip, Choice::Abort]
        }
        DecisionBody::TaskProposal { .. } => vec![
            Choice::AcceptProposal,
            Choice::EditProposal,
            Choice::DismissProposal,
        ],
        DecisionBody::LaunchApproval { .. } => vec![Choice::Launch, Choice::RefuseLaunch],
        DecisionBody::StuckAlert { .. } => vec![Choice::DismissAlert],
    }
}

/// How the button of a choice looks. The answer that moves the work on is Primary (dark), never
/// the amber accent: amber only marks what waits for the human.
pub fn choice_style(choice: Choice) -> crate::components::BtnKind {
    use crate::components::BtnKind;
    match choice {
        Choice::AllowOnce
        | Choice::ApprovePlan
        | Choice::OpenReview
        | Choice::FixIt
        | Choice::AcceptProposal
        | Choice::Launch => BtnKind::Primary,
        Choice::Deny | Choice::Abort => BtnKind::Danger,
        Choice::PauseTask | Choice::DismissProposal | Choice::DismissAlert => BtnKind::Ghost,
        _ => BtnKind::Secondary,
    }
}

/// The digit key of the choice at `index` (1 to 9), `None` past the ninth.
pub fn choice_digit(index: usize) -> Option<usize> {
    (index < 9).then_some(index + 1)
}

/// The choice picked by the digit `digit` (1-based) on a decision.
pub fn choice_for_digit(body: &DecisionBody, digit: usize) -> Option<Choice> {
    digit
        .checked_sub(1)
        .and_then(|ix| decision_choices(body).get(ix).copied())
        .filter(|_| digit <= 9)
}

/// Where the selection goes once `answered` leaves the list: the decision after it, or the one
/// before it when it was the last. `None` when nothing else waits.
pub fn next_selection(
    ids: &[honeypot_core::RequestId],
    answered: &honeypot_core::RequestId,
) -> Option<honeypot_core::RequestId> {
    let ix = ids.iter().position(|id| id == answered)?;
    ids.get(ix + 1)
        .or_else(|| ix.checked_sub(1).and_then(|p| ids.get(p)))
        .cloned()
}

// ----------------------------------------------------- permission facts

/// A permission category of the policy (spec §5), as the engine sorts tool calls.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PermissionCategory {
    EditFiles,
    RunCommands,
    Network,
    DeleteFiles,
    GitPush,
}

impl PermissionCategory {
    /// Field of the YAML policy.
    pub fn name(self) -> &'static str {
        match self {
            Self::EditFiles => "edit_files",
            Self::RunCommands => "run_commands",
            Self::Network => "network",
            Self::DeleteFiles => "delete_files",
            Self::GitPush => "git_push",
        }
    }

    pub fn label_key(self) -> &'static str {
        match self {
            Self::EditFiles => "ui.permission.category.edit_files",
            Self::RunCommands => "ui.permission.category.run_commands",
            Self::Network => "ui.permission.category.network",
            Self::DeleteFiles => "ui.permission.category.delete_files",
            Self::GitPush => "ui.permission.category.git_push",
        }
    }

    /// Deleting files and pushing cannot be undone by a checkpoint.
    pub fn irreversible(self) -> bool {
        matches!(self, Self::DeleteFiles | Self::GitPush)
    }
}

/// What a permission request is about, derived only from the tool call the service sent.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PermissionFacts {
    pub categories: Vec<PermissionCategory>,
    /// The exact command, file or URL.
    pub target: Option<String>,
    /// The folder the agent works in, when known.
    pub workdir: Option<String>,
    /// The file lies outside the working folder.
    pub outside: bool,
    /// A delete or a push: a checkpoint cannot undo it.
    pub irreversible: bool,
    /// The rules "Always" writes to the policy, one per category (`run_commands: ["npm test"]`).
    pub rules: Vec<String>,
}

const EDIT_TOOLS: &[&str] = &["Edit", "Write", "MultiEdit", "NotebookEdit"];
const NETWORK_TOOLS: &[&str] = &["WebFetch", "WebSearch"];
const DELETE_COMMANDS: &[&str] = &[
    "rm",
    "rmdir",
    "del",
    "erase",
    "rd",
    "remove-item",
    "ri",
    "unlink",
];
const SHELLS: &[&str] = &[
    "bash",
    "sh",
    "zsh",
    "pwsh",
    "powershell",
    "powershell.exe",
    "pwsh.exe",
    "cmd",
    "cmd.exe",
];
const SHELL_FLAGS: &[&str] = &["-c", "-lc", "-Command", "-command", "/C", "/c"];

/// The command line of a shell tool call, read like the engine does: a `command` string, or an
/// argv array (`[shell, -c, line]`, or plain words).
fn command_line(input: &serde_json::Value) -> Option<String> {
    use serde_json::Value;
    match input.get("command")? {
        Value::String(s) => Some(s.clone()),
        Value::Array(items) => {
            let argv: Vec<&str> = items.iter().map(Value::as_str).collect::<Option<_>>()?;
            match argv.as_slice() {
                [shell, flag, line]
                    if SHELLS.contains(
                        &shell
                            .rsplit(['/', '\\'])
                            .next()
                            .unwrap_or(shell)
                            .to_ascii_lowercase()
                            .as_str(),
                    ) && SHELL_FLAGS.contains(flag) =>
                {
                    Some((*line).to_owned())
                }
                [] => None,
                words
                    if words.iter().all(|w| {
                        !w.is_empty()
                            && w.chars()
                                .all(|c| c.is_ascii_alphanumeric() || "-_./:=,@+%".contains(c))
                    }) =>
                {
                    Some(words.join(" "))
                }
                _ => None,
            }
        }
        _ => None,
    }
}

/// `(git push, delete)` in a command line, one simple command at a time.
fn command_effects(command: &str) -> (bool, bool) {
    let parts = command.split(['&', '|', ';', '\n']);
    let mut push = false;
    let mut delete = false;
    for part in parts {
        let words: Vec<&str> = part.split_whitespace().collect();
        let Some(first) = words.first() else { continue };
        if DELETE_COMMANDS.contains(&first.to_ascii_lowercase().as_str()) {
            delete = true;
        }
        if *first == "git" {
            // The sub-command, global options skipped.
            let mut i = 1;
            while let Some(word) = words.get(i) {
                match *word {
                    "-C" | "-c" => i += 2,
                    w if w.starts_with('-') => i += 1,
                    "push" => {
                        push = true;
                        break;
                    }
                    "rm" => {
                        delete = true;
                        break;
                    }
                    _ => break,
                }
            }
        }
    }
    (push, delete)
}

/// True when `path` leaves `workdir`: it climbs with `..`, or it is absolute and not under it.
fn outside_of(path: &str, workdir: Option<&str>) -> bool {
    let p = slashed(path);
    if p.split('/').any(|part| part == "..") {
        return true;
    }
    let absolute = p.starts_with('/') || p.as_bytes().get(1) == Some(&b':');
    match workdir.map(slashed).filter(|w| !w.is_empty()) {
        Some(root) if absolute => {
            let (p, root) = (p.to_ascii_lowercase(), root.to_ascii_lowercase());
            p != root && !p.starts_with(&format!("{root}/"))
        }
        _ => false,
    }
}

/// The facts of a permission request: its categories, exact target, working folder, the
/// "outside the worktree" and "irreversible" hints and the rule "Always" would save. Same
/// sorting as the engine (`honeypot_engine::permissions::categorize`).
pub fn permission_facts(
    tool: &str,
    input: &serde_json::Value,
    workdir: Option<&str>,
) -> PermissionFacts {
    let mut facts = PermissionFacts {
        workdir: workdir.filter(|w| !w.is_empty()).map(str::to_owned),
        ..PermissionFacts::default()
    };
    if EDIT_TOOLS.contains(&tool) {
        facts.categories.push(PermissionCategory::EditFiles);
        facts.target = tool_path(input).map(str::to_owned);
        facts.outside = facts
            .target
            .as_deref()
            .is_some_and(|p| outside_of(p, workdir));
    } else if NETWORK_TOOLS.contains(&tool) {
        facts.categories.push(PermissionCategory::Network);
        facts.target = ["url", "query"]
            .iter()
            .find_map(|f| input.get(*f).and_then(serde_json::Value::as_str))
            .map(str::to_owned);
    } else if let Some(command) = command_line(input) {
        facts.categories.push(PermissionCategory::RunCommands);
        let (push, delete) = command_effects(&command);
        if push {
            facts.categories.push(PermissionCategory::GitPush);
        }
        if delete {
            facts.categories.push(PermissionCategory::DeleteFiles);
        }
        facts.target = Some(command.trim().to_owned());
    }
    facts.irreversible = facts.categories.iter().any(|c| c.irreversible());
    facts.rules = facts
        .categories
        .iter()
        .map(|category| match &facts.target {
            Some(subject) => format!("{}: [{}]", category.name(), yaml_quoted(subject)),
            None => format!("{}: allow", category.name()),
        })
        .collect();
    if facts.rules.is_empty() && !tool.is_empty() {
        // An unknown tool: the engine remembers the tool itself.
        facts.rules.push(format!("tools: [{tool}]"));
    }
    facts
}

/// The changed file a permission is about, matched on its path: the diff lists paths relative
/// to the worktree, the agent may ask with an absolute one.
pub fn diff_file_for<'a>(diff: &'a DiffData, path: &str) -> Option<&'a DiffFile> {
    let path = slashed(path).to_ascii_lowercase();
    if path.is_empty() {
        return None;
    }
    diff.files.iter().find(|file| {
        let file_path = slashed(&file.path).to_ascii_lowercase();
        !file_path.is_empty() && (file_path == path || path.ends_with(&format!("/{file_path}")))
    })
}

/// A YAML double-quoted scalar.
fn yaml_quoted(text: &str) -> String {
    format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\""))
}

// ------------------------------------------------------------- review

/// A button of the review's action bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReviewButton {
    Approve,
    /// "Approve anyway": the agent reviewer asked for changes.
    ApproveAnyway,
    RequestChanges,
}

/// The review's two answers, main one first: "Approve" unless the agent reviewer asked for
/// changes, then "Ask for changes" leads and approving becomes secondary.
pub fn review_buttons(changes_requested: bool) -> [(ReviewButton, crate::components::BtnKind); 2] {
    use crate::components::BtnKind;
    if changes_requested {
        [
            (ReviewButton::RequestChanges, BtnKind::Primary),
            (ReviewButton::ApproveAnyway, BtnKind::Secondary),
        ]
    } else {
        [
            (ReviewButton::Approve, BtnKind::Primary),
            (ReviewButton::RequestChanges, BtnKind::Secondary),
        ]
    }
}

/// The message "Ask for changes" starts with: the blocking points of the agent reviewer, one
/// per line.
pub fn changes_message(points: &[String]) -> String {
    points
        .iter()
        .map(|p| p.trim())
        .filter(|p| !p.is_empty())
        .map(|p| format!("- {p}"))
        .collect::<Vec<_>>()
        .join("\n")
}

/// Local wall-clock time `HH:MM` of an instant.
pub fn clock_time(at: jiff::Timestamp) -> String {
    at.to_zoned_datetime(jiff::tz::TimeZone::system())
        .strftime("%H:%M")
        .to_string()
}

pub fn harness_usage_text(counters: &Counters) -> String {
    counters
        .harnesses
        .iter()
        .map(|h| format!("{} {}/{}", h.name, h.used, h.total))
        .collect::<Vec<_>>()
        .join(" · ")
}

// ---------------------------------------------------------------- log

pub fn log_kind_key(kind: LogKind) -> &'static str {
    match kind {
        LogKind::Read => "ui.log.kind.read",
        LogKind::Write => "ui.log.kind.write",
        LogKind::Command => "ui.log.kind.command",
        LogKind::Mcp => "ui.log.kind.mcp",
        LogKind::You => "ui.log.kind.you",
        LogKind::Message => "ui.log.kind.message",
        LogKind::Event => "ui.log.kind.event",
    }
}

pub fn log_kind_color(kind: LogKind) -> u32 {
    match kind {
        LogKind::Read => theme::TEXT_SUBTLE,
        LogKind::Write => theme::WRITE,
        LogKind::Command => theme::TEXT,
        LogKind::Mcp => theme::LINK,
        LogKind::You => theme::SUCCESS,
        LogKind::Message => theme::TEXT,
        LogKind::Event => theme::TEXT_SUBTLE,
    }
}

/// Width of the kind column, in characters.
const KIND_WIDTH: usize = 10;

/// One log line as a single selectable string, with the byte ranges to color.
#[derive(Debug, Clone, PartialEq)]
pub struct LogRow {
    pub text: String,
    pub time: Range<usize>,
    pub kind: Range<usize>,
    pub kind_color: u32,
    /// The agent column (empty range when the line names no agent).
    pub agent: Range<usize>,
}

/// Width of the agent column, in characters.
const AGENT_WIDTH: usize = 12;

pub fn log_row(entry: &LogEntry) -> LogRow {
    let label = tr(log_kind_key(entry.kind)).to_string();
    let padded = format!("{label:<KIND_WIDTH$}");
    let time = 0..entry.time.len();
    let kind_start = entry.time.len() + 2;
    let agent = entry.agent.as_deref().unwrap_or("");
    let agent_start = kind_start + padded.len();
    let text = format!(
        "{}  {}{:<AGENT_WIDTH$} {}",
        entry.time, padded, agent, entry.text
    );
    LogRow {
        text,
        time,
        kind: kind_start..kind_start + label.len(),
        kind_color: if entry.is_error() {
            theme::DANGER
        } else {
            log_kind_color(entry.kind)
        },
        agent: agent_start..agent_start + agent.len(),
    }
}

/// The whole log as plain text, one line per entry (what "Copy all" puts in the clipboard).
pub fn log_to_text(entries: &[LogEntry]) -> String {
    let mut out = String::with_capacity(entries.len() * 64);
    for entry in entries {
        out.push_str(&log_row(entry).text);
        out.push('\n');
    }
    out
}

// ---------------------------------------------------------------- diff

/// `(background, foreground)` tokens of a diff line.
pub fn diff_colors(kind: DiffKind) -> (u32, u32) {
    match kind {
        DiffKind::Added => (theme::DIFF_ADD_BG, theme::DIFF_ADD_FG),
        DiffKind::Removed => (theme::DIFF_DEL_BG, theme::DIFF_DEL_FG),
        DiffKind::Hunk => (theme::SURFACE_MUTED, theme::TEXT_SUBTLE),
        DiffKind::Context => (theme::SURFACE, theme::TEXT),
    }
}

pub fn diff_sign(kind: DiffKind) -> &'static str {
    match kind {
        DiffKind::Added => "+",
        DiffKind::Removed => "−",
        _ => " ",
    }
}

/// All lines of all files, with a header line (`Hunk` kind, file path) before each file.
pub fn flatten_diff(diff: &DiffData) -> Vec<DiffLine> {
    let mut lines = Vec::new();
    for file in &diff.files {
        lines.push(DiffLine {
            kind: DiffKind::Hunk,
            old_no: None,
            new_no: None,
            text: file.path.clone(),
        });
        lines.extend(file.lines.iter().cloned());
    }
    lines
}

pub fn diff_totals(diff: &DiffData) -> DiffStats {
    DiffStats {
        files: diff.files.len() as u32,
        added: diff.files.iter().map(|f| f.added).sum(),
        removed: diff.files.iter().map(|f| f.removed).sum(),
    }
}

// ---------------------------------------------------------------- markdown (summary.md)

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MdLine {
    pub bullet: bool,
    pub text: String,
}

/// A deliberately tiny reading of `summary.md`: paragraphs and `-` / `1.` bullets. No inline
/// formatting. Blank lines separate paragraphs and are dropped.
pub fn markdown_lines(md: &str) -> Vec<MdLine> {
    md.lines()
        .filter(|l| !l.trim().is_empty())
        .map(|line| {
            let line = line.trim_end();
            let stripped = line.trim_start().trim_start_matches('#').trim_start();
            if let Some(item) = line.trim_start().strip_prefix("- ") {
                MdLine {
                    bullet: true,
                    text: item.to_owned(),
                }
            } else {
                MdLine {
                    bullet: false,
                    text: stripped.to_owned(),
                }
            }
        })
        .collect()
}

pub fn proof_text(proof: &Proof) -> String {
    match proof {
        Proof::VerifiedBy(who) => {
            trf("ui.review.proof.verified_by", &[("who", who.clone())]).to_string()
        }
        Proof::AutoTest(name) => {
            trf("ui.review.proof.auto_test", &[("name", name.clone())]).to_string()
        }
        Proof::NotMet(who) => trf("ui.review.proof.not_met", &[("who", who.clone())]).to_string(),
        Proof::ToVerify => tr("ui.review.proof.to_verify").to_string(),
    }
}

// ---------------------------------------------------------------- settings, chats

pub fn scope_key(scope: Scope) -> &'static str {
    match scope {
        Scope::Global => "ui.scope.global",
        Scope::Project => "ui.scope.project",
    }
}

// ---------------------------------------------------------------- conversations (§6 "Mode chat", §9)

/// What an agent did, in one line of its chat bubble.
#[derive(Debug, Clone, PartialEq)]
pub enum ToolUse {
    Read(String),
    Write(String),
    Command(String),
    Web(String),
    /// Any other tool (MCP...): its name and a short input.
    Other {
        tool: String,
        detail: String,
    },
}

/// An image of a human message: its file in the conversation's `attachments/` folder.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ImageRef {
    pub file: String,
    pub media_type: String,
}

/// One bubble of a conversation with an agent, folded from its transcript.
#[derive(Debug, Clone, PartialEq)]
pub enum ChatMessage {
    User {
        text: String,
        /// Images sent with it, to fetch and show as thumbnails.
        images: Vec<ImageRef>,
        /// Written during a turn of a harness that cannot read it then: waits for the turn end.
        waiting: bool,
    },
    /// What the agent said and did during (part of) a turn.
    Agent {
        text: Vec<String>,
        tools: Vec<ToolUse>,
    },
    /// The agent asked to run a tool; `decision` is `None` while nobody answered.
    Permission {
        request: honeypot_core::RequestId,
        tool: ToolUse,
        /// What the request is about (category, exact target, hints).
        facts: PermissionFacts,
        decision: Option<bool>,
        /// When it was answered.
        answered_at: Option<jiff::Timestamp>,
    },
    Error(String),
}

/// The tool line of a call: the kind of action and its main argument.
pub fn tool_use(tool: &str, input: &serde_json::Value) -> ToolUse {
    let detail = crate::client::api::input_summary(Some(input));
    let lower = tool.to_ascii_lowercase();
    match lower.as_str() {
        "read" | "glob" | "grep" | "ls" | "read_file" | "read_artifact" | "notebookread" => {
            ToolUse::Read(detail)
        }
        "write" | "edit" | "multiedit" | "notebookedit" | "write_file" | "write_artifact" => {
            ToolUse::Write(detail)
        }
        "bash" | "shell" | "exec" | "run_check" | "run_command" => ToolUse::Command(detail),
        "webfetch" | "websearch" | "web_fetch" | "web_search" => ToolUse::Web(detail),
        _ => ToolUse::Other {
            tool: tool.to_owned(),
            detail,
        },
    }
}

pub fn tool_use_text(tool: &ToolUse) -> String {
    let line = |key: &str, what: &String| trf(key, &[("what", what.clone())]).to_string();
    match tool {
        ToolUse::Read(what) => line("ui.chats.tool.read", what),
        ToolUse::Write(what) => line("ui.chats.tool.write", what),
        ToolUse::Command(what) => line("ui.chats.tool.command", what),
        ToolUse::Web(what) => line("ui.chats.tool.web", what),
        ToolUse::Other { tool, detail } if detail.is_empty() => tool.clone(),
        ToolUse::Other { tool, detail } => format!("{tool} · {detail}"),
    }
}

/// The chip of a tool call under an agent message: `lu · notes/plan.md`, `commande · ls`.
pub fn tool_chip_text(tool: &ToolUse) -> String {
    let line = |key: &str, what: &String| trf(key, &[("what", what.clone())]).to_string();
    match tool {
        ToolUse::Read(what) => line("ui.chats.chip.read", what),
        ToolUse::Write(what) => line("ui.chats.chip.write", what),
        ToolUse::Command(what) => line("ui.chats.chip.command", what),
        ToolUse::Web(what) => line("ui.chats.chip.web", what),
        other => tool_use_text(other),
    }
}

/// Folds a transcript into bubbles: the messages and tool calls of the agent between two human
/// messages (or turn ends) share one bubble; permissions and errors stand alone.
pub fn chat_messages(entries: &[TranscriptEntry]) -> Vec<ChatMessage> {
    let mut out: Vec<ChatMessage> = Vec::new();
    // The last bubble still takes what the agent says.
    let mut open = false;
    for entry in entries {
        match &entry.item {
            TranscriptItem::AgentMessage { text } => {
                if text.trim().is_empty() {
                    continue;
                }
                agent_bubble(&mut out, &mut open)
                    .0
                    .push(text.trim().to_owned());
            }
            TranscriptItem::ToolCall { tool, input, .. } => {
                agent_bubble(&mut out, &mut open)
                    .1
                    .push(tool_use(tool, input));
            }
            TranscriptItem::Permission {
                request,
                tool,
                input,
                decision,
                answered_at,
            } => {
                open = false;
                out.push(ChatMessage::Permission {
                    request: request.clone(),
                    tool: tool_use(tool, input),
                    facts: permission_facts(tool, input, None),
                    decision: decision.map(|d| d != honeypot_core::PermissionDecision::Deny),
                    answered_at: *answered_at,
                });
            }
            TranscriptItem::HumanMessage {
                text,
                attachments,
                delivered,
                ..
            } => {
                open = false;
                out.push(ChatMessage::User {
                    text: text.clone(),
                    images: attachments
                        .iter()
                        .map(|a| ImageRef {
                            file: a.file.clone(),
                            media_type: a.media_type.clone(),
                        })
                        .collect(),
                    waiting: !delivered,
                });
            }
            TranscriptItem::TurnCompleted | TranscriptItem::SessionStarted { .. } => open = false,
            TranscriptItem::Error { message } => {
                open = false;
                out.push(ChatMessage::Error(message.clone()));
            }
        }
    }
    out
}

/// Tool names that write a file.
fn is_write_tool(lower: &str) -> bool {
    matches!(
        lower,
        "write" | "edit" | "multiedit" | "notebookedit" | "write_file"
    )
}

/// The path a tool call acts on (`file_path` or `path`).
fn tool_path(input: &serde_json::Value) -> Option<&str> {
    ["file_path", "path", "notebook_path"]
        .iter()
        .find_map(|key| input.get(*key).and_then(serde_json::Value::as_str))
        .filter(|p| !p.is_empty())
}

/// `/` separators, no Windows verbatim prefix, no doubled separators, no trailing one.
fn slashed(path: &str) -> String {
    let path = path.trim().replace('\\', "/");
    let path = path.strip_prefix("//?/").unwrap_or(&path);
    let mut out = String::with_capacity(path.len());
    for ch in path.chars() {
        if ch == '/' && out.ends_with('/') {
            continue;
        }
        out.push(ch);
    }
    while out.len() > 1 && out.ends_with('/') {
        out.pop();
    }
    out
}

/// A path for display: one separator style, and the user's own home shown as `~`.
pub fn display_path(path: &str, user_home: Option<&str>) -> String {
    let path = slashed(path);
    if let Some(home) = user_home.map(slashed).filter(|h| !h.is_empty()) {
        // Drive letters compare without case.
        let (p, h) = (path.to_ascii_lowercase(), home.to_ascii_lowercase());
        if p == h {
            return "~".to_owned();
        }
        if p.starts_with(&format!("{h}/")) {
            return format!("~{}", &path[home.len()..]);
        }
    }
    path
}

/// The current user's home folder, to shorten paths with `~`.
pub fn user_home() -> Option<String> {
    std::env::var("USERPROFILE")
        .or_else(|_| std::env::var("HOME"))
        .ok()
}

/// A file path relative to the chat's home folder when it lies inside it.
fn relative_to_home(path: &str, home: &str) -> String {
    let (path, home) = (slashed(path), slashed(home));
    if !home.is_empty() {
        let (p, h) = (path.to_ascii_lowercase(), home.to_ascii_lowercase());
        if p.starts_with(&format!("{h}/")) {
            return path[home.len() + 1..].to_owned();
        }
    }
    path
}

/// The files the agent of a chat wrote, in first-touch order. A file is "created" when it was
/// written without having been read or edited before in the conversation, else "modified".
/// The engine does not track files: this reads the tool calls.
pub fn chat_changed(entries: &[TranscriptEntry], home: &str) -> Vec<(String, FileChange)> {
    let mut seen: Vec<String> = Vec::new();
    let mut out: Vec<(String, FileChange)> = Vec::new();
    for entry in entries {
        let TranscriptItem::ToolCall {
            tool,
            input,
            is_error,
            ..
        } = &entry.item
        else {
            continue;
        };
        let Some(path) = tool_path(input) else {
            continue;
        };
        let lower = tool.to_ascii_lowercase();
        let path = relative_to_home(path, home);
        let known = seen.contains(&path);
        if !is_write_tool(&lower) {
            if matches!(tool_use(tool, input), ToolUse::Read(_)) && !known {
                seen.push(path);
            }
            continue;
        }
        if *is_error {
            continue;
        }
        let change = if lower == "write" && !known {
            FileChange::Created
        } else {
            FileChange::Modified
        };
        if !known {
            seen.push(path.clone());
        }
        if !out.iter().any(|(name, _)| *name == path) {
            out.push((path, change));
        }
    }
    out
}

/// The file the agent is writing right now: the last tool call, still without result, of a
/// running turn.
pub fn chat_writing(entries: &[TranscriptEntry], busy: bool) -> Option<String> {
    if !busy {
        return None;
    }
    match &entries.last()?.item {
        TranscriptItem::ToolCall {
            tool,
            input,
            output: None,
            ..
        } if is_write_tool(&tool.to_ascii_lowercase()) => tool_path(input).map(slashed),
        _ => None,
    }
}

/// Lines (i18n keys) summarising what an agent with this permission profile may do.
pub fn permission_lines(profile: PermissionProfile) -> &'static [&'static str] {
    match profile {
        PermissionProfile::ReadOnly => &["ui.chats.perm.read_home", "ui.chats.perm.no_write"],
        PermissionProfile::ReadPlusTools => &[
            "ui.chats.perm.read_home",
            "ui.chats.perm.read_repos",
            "ui.chats.perm.ask_write",
        ],
        PermissionProfile::WriteWorktree => &[
            "ui.chats.perm.write_repos",
            "ui.chats.perm.read_home",
            "ui.chats.perm.ask_other",
        ],
        PermissionProfile::WriteHome => &[
            "ui.chats.perm.write_home",
            "ui.chats.perm.read_repos",
            "ui.chats.perm.ask_other",
        ],
    }
}

/// The agent of the root folder that runs free chats by default (§9).
pub const CHAT_AGENT: &str = "chat";

/// Harnesses offered when opening a chat when the service lists none (V1 harnesses).
const DEFAULT_HARNESSES: [&str; 2] = ["claude", "codex"];

/// The harnesses to choose from: those the scheduler knows (`GET /harnesses`; a quota is
/// `codex/work`, the harness is the part before the slash), else the V1 ones.
pub fn chat_harnesses(usage: &[HarnessUsage]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for u in usage {
        let harness = u.name.split('/').next().unwrap_or_default();
        if !harness.is_empty() && !out.iter().any(|h| h == harness) {
            out.push(harness.to_owned());
        }
    }
    if out.is_empty() {
        out = DEFAULT_HARNESSES.map(str::to_owned).to_vec();
    }
    out
}

/// What to ask the service when opening a chat. The agent (default `chat`) brings its harness
/// and model; the human can override both. Without a `chat` agent and without an agent chosen,
/// the first harness is taken (the service would refuse with `harness_required`).
pub fn new_chat(
    agent: Option<&str>,
    harness: Option<&str>,
    model: &str,
    has_chat_agent: bool,
    harnesses: &[String],
) -> NewChat {
    let harness = harness.map(str::to_owned).or_else(|| {
        (agent.is_none() && !has_chat_agent)
            .then(|| harnesses.first().cloned())
            .flatten()
    });
    let model = model.trim();
    NewChat {
        agent: agent.map(str::to_owned),
        harness,
        model: (!model.is_empty()).then(|| model.to_owned()),
    }
}

/// State of a chat session: the i18n key of its label and the tag colour. A chat that never
/// ran is "ready", not "stopped".
pub fn chat_state(live: Option<&LiveSession>, started: bool) -> (&'static str, TagKind) {
    match live {
        None if !started => ("ui.chats.state_ready", TagKind::Info),
        None => ("ui.chats.state_stopped", TagKind::Info),
        Some(live) if live.busy => ("ui.chats.state_running", TagKind::Run),
        Some(_) => ("ui.chats.state_idle", TagKind::Wait),
    }
}

/// The task a chat suggests (§9 "Créer une tâche"): the human reads, corrects and saves it in
/// the new-task screen.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TaskDraft {
    pub title: String,
    pub description: String,
}

/// Longest title of a task drafted from a chat, in characters.
const DRAFT_TITLE_CHARS: usize = 80;

/// Drafts a task from a conversation: the first line of the first human message names it; the
/// human messages make its description, followed by the agent's last answer quoted (that is
/// where it usually sums the work up).
pub fn task_draft(entries: &[TranscriptEntry]) -> TaskDraft {
    let humans: Vec<&str> = entries
        .iter()
        .filter_map(|e| match &e.item {
            TranscriptItem::HumanMessage { text, .. } if !text.trim().is_empty() => {
                Some(text.trim())
            }
            _ => None,
        })
        .collect();
    let title = humans
        .first()
        .and_then(|text| text.lines().map(str::trim).find(|l| !l.is_empty()))
        .map(|line| {
            let mut title: String = line.chars().take(DRAFT_TITLE_CHARS).collect();
            if line.chars().count() > DRAFT_TITLE_CHARS {
                title.push('…');
            }
            title
        })
        .unwrap_or_default();
    let mut description = humans.join("\n\n");
    let last_answer = entries.iter().rev().find_map(|e| match &e.item {
        TranscriptItem::AgentMessage { text } if !text.trim().is_empty() => Some(text.trim()),
        _ => None,
    });
    if let Some(answer) = last_answer {
        if !description.is_empty() {
            description.push_str("\n\n");
        }
        let quoted: Vec<String> = answer.lines().map(|l| format!("> {l}")).collect();
        description.push_str(&quoted.join("\n"));
    }
    TaskDraft { title, description }
}

fn agent_bubble<'a>(
    out: &'a mut Vec<ChatMessage>,
    open: &mut bool,
) -> (&'a mut Vec<String>, &'a mut Vec<ToolUse>) {
    if !*open || !matches!(out.last(), Some(ChatMessage::Agent { .. })) {
        out.push(ChatMessage::Agent {
            text: Vec::new(),
            tools: Vec::new(),
        });
    }
    *open = true;
    match out.last_mut() {
        Some(ChatMessage::Agent { text, tools }) => (text, tools),
        _ => unreachable!("an agent bubble was just pushed"),
    }
}

/// Images per message and bytes per image the service accepts.
pub const MAX_IMAGES: usize = 4;
pub const MAX_IMAGE_BYTES: usize = 5 * 1024 * 1024;

/// Media type of an image file the agents can read, from its name.
pub fn image_media_type(name: &str) -> Option<&'static str> {
    let ext = name.rsplit_once('.')?.1.to_ascii_lowercase();
    match ext.as_str() {
        "png" => Some("image/png"),
        "jpg" | "jpeg" => Some("image/jpeg"),
        "gif" => Some("image/gif"),
        "webp" => Some("image/webp"),
        _ => None,
    }
}

/// Adds an image to the message being written. On refusal, the i18n key of the reason.
pub fn attach_image(
    images: &mut Vec<ImageAttachment>,
    image: ImageAttachment,
) -> Result<(), &'static str> {
    if !matches!(
        image.media_type.as_str(),
        "image/png" | "image/jpeg" | "image/gif" | "image/webp"
    ) {
        return Err("ui.message.image_type");
    }
    if image.bytes.len() > MAX_IMAGE_BYTES {
        return Err("ui.message.image_too_large");
    }
    if images.len() >= MAX_IMAGES {
        return Err("ui.message.too_many_images");
    }
    images.push(image);
    Ok(())
}

/// Name of the `n`-th pasted image (1-based) of a message.
pub fn pasted_image_name(n: usize, media_type: &str) -> String {
    let ext = media_type.strip_prefix("image/").unwrap_or("png");
    let ext = if ext == "jpeg" { "jpg" } else { ext };
    format!("image-{n}.{ext}")
}

/// What to tell before sending, as an i18n key: the agent stopped, cannot see images, or will
/// read the message only at the end of its turn. `chat` sessions start on the first message.
pub fn message_hint(
    live: Option<&LiveSession>,
    chat: bool,
    has_images: bool,
) -> Option<&'static str> {
    match live {
        None if chat => None,
        None => Some("ui.message.not_running"),
        Some(live) if has_images && !live.accepts_images => Some("ui.message.no_images"),
        Some(live) if live.busy && live.queues_mid_turn => Some("ui.message.queued"),
        Some(_) => None,
    }
}

/// A message can go: text or at least one image.
pub fn can_send(text: &str, images: &[ImageAttachment]) -> bool {
    !text.trim().is_empty() || !images.is_empty()
}

// ---------------------------------------------------------------- execution lifecycle (cockpit)

/// "12 min", "3 h", "2 d".
pub fn format_duration(minutes: u32) -> String {
    match minutes {
        0..=59 => trn("ui.lifecycle.duration.minutes", minutes).to_string(),
        60..=1439 => trn("ui.lifecycle.duration.hours", minutes / 60).to_string(),
        _ => trn("ui.lifecycle.duration.days", minutes / 1440).to_string(),
    }
}

/// The main action of the cockpit action bar: what the human most likely wants next.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PrimaryAction {
    /// Paused, interrupted or paused on a quota: run it again.
    Resume,
    /// Requests of this execution wait in the inbox.
    Answer(usize),
    OpenReview,
    /// Ended: launch a new execution of the task.
    Relaunch,
}

pub fn primary_action(status: ExecutionStatus, waiting: usize) -> Option<PrimaryAction> {
    match status {
        ExecutionStatus::Paused | ExecutionStatus::Interrupted | ExecutionStatus::PausedQuota => {
            Some(PrimaryAction::Resume)
        }
        ExecutionStatus::WaitingReview => Some(PrimaryAction::OpenReview),
        _ if waiting > 0 => Some(PrimaryAction::Answer(waiting)),
        ExecutionStatus::Succeeded | ExecutionStatus::Failed | ExecutionStatus::Cancelled => {
            Some(PrimaryAction::Relaunch)
        }
        _ => None,
    }
}

/// The engine holds the execution in memory (pause, cancel the step): it runs or waits.
pub fn is_live(status: ExecutionStatus) -> bool {
    matches!(
        status,
        ExecutionStatus::Queued
            | ExecutionStatus::Running
            | ExecutionStatus::WaitingAnswer
            | ExecutionStatus::WaitingReview
            | ExecutionStatus::Paused
            | ExecutionStatus::PausedQuota
    )
}

/// A step runs now and can be cancelled.
pub fn can_cancel_step(status: ExecutionStatus) -> bool {
    matches!(
        status,
        ExecutionStatus::Running | ExecutionStatus::WaitingAnswer | ExecutionStatus::WaitingReview
    )
}

/// The whole execution can be cancelled (an interrupted one too: it then ends for good).
pub fn can_cancel_execution(status: ExecutionStatus) -> bool {
    is_live(status) || status == ExecutionStatus::Interrupted
}

/// The edit form makes sense: before the start, or when a new run would read the task again.
pub fn can_edit_task(status: Option<ExecutionStatus>) -> bool {
    status.is_none_or(|s| !is_live(s))
}

/// The explanation panel under the header: `(title key, help key)`.
pub fn reason_keys(status: ExecutionStatus) -> Option<(&'static str, Option<&'static str>)> {
    Some(match status {
        ExecutionStatus::Failed => (
            "ui.lifecycle.reason.failed_title",
            Some("ui.lifecycle.reason.failed_help"),
        ),
        ExecutionStatus::Interrupted => (
            "ui.lifecycle.reason.interrupted_title",
            Some("ui.lifecycle.reason.interrupted_help"),
        ),
        ExecutionStatus::PausedQuota => (
            "ui.lifecycle.reason.paused_title",
            Some("ui.lifecycle.reason.paused_help"),
        ),
        ExecutionStatus::Cancelled => ("ui.lifecycle.reason.cancelled_title", None),
        _ => return None,
    })
}

/// Why an agent of a step waits for a slot.
pub fn queue_text(queued: &QueuedStep) -> String {
    let quota = || ("quota", queued.quota.clone());
    match queued.reason {
        QueueReason::QuotaPaused => trf("ui.lifecycle.queue.quota_paused", &[quota()]),
        QueueReason::HarnessLimit(limit) => trf(
            "ui.lifecycle.queue.harness_limit",
            &[quota(), ("limit", limit.to_string())],
        ),
        QueueReason::TaskLimit(limit) => trf(
            "ui.lifecycle.queue.task_limit",
            &[("limit", limit.to_string())],
        ),
        QueueReason::ProjectLimit(limit) => trf(
            "ui.lifecycle.queue.project_limit",
            &[("limit", limit.to_string())],
        ),
        QueueReason::TotalLimit(limit) => trf(
            "ui.lifecycle.queue.total_limit",
            &[("limit", limit.to_string())],
        ),
        QueueReason::Ready => tr("ui.lifecycle.queue.ready"),
    }
    .to_string()
}

/// "who works on this step, with what": `analyst · codex · gpt-5`, then the agents a
/// supervisor may call (`can call dev, dev-codex`).
pub fn step_agents_text(agents: &[StepAgent]) -> (Option<String>, Option<String>) {
    let line = |a: &StepAgent| match &a.model {
        Some(model) => format!("{} · {} · {}", a.name, a.harness, model),
        None => format!("{} · {}", a.name, a.harness),
    };
    let main = agents
        .iter()
        .filter(|a| a.role != AgentRole::SubAgent)
        .map(line)
        .collect::<Vec<_>>();
    let calls = agents
        .iter()
        .filter(|a| a.role == AgentRole::SubAgent)
        .map(|a| a.name.clone())
        .collect::<Vec<_>>();
    (
        (!main.is_empty()).then(|| main.join(", ")),
        (!calls.is_empty())
            .then(|| trf("ui.lifecycle.step.calls", &[("names", calls.join(", "))]).to_string()),
    )
}

/// What changed: `9 files · +214 −37`.
pub fn change_text(stats: &DiffStats) -> String {
    if stats.files == 0 {
        return tr("ui.lifecycle.meta.no_change").to_string();
    }
    trf(
        "ui.lifecycle.meta.changed",
        &[
            ("files", stats.files.to_string()),
            ("added", stats.added.to_string()),
            ("removed", stats.removed.to_string()),
        ],
    )
    .to_string()
}

/// The executions "Resume all" resumes: the stopped ones (interrupted, paused, paused on a
/// quota) of these tasks.
pub fn resumable(tasks: &[&TaskCard]) -> Vec<honeypot_core::ExecutionId> {
    tasks
        .iter()
        .filter(|t| {
            matches!(
                t.status,
                Some(
                    ExecutionStatus::Interrupted
                        | ExecutionStatus::Paused
                        | ExecutionStatus::PausedQuota
                )
            )
        })
        .filter_map(|t| t.activity.execution.clone())
        .collect()
}

// ---------------------------------------------------------------- calm task screen

/// The counts of a test run read from a command's output: `(passed, failed)`. Knows the cargo,
/// pytest and jest summaries; `None` when the text holds no test summary.
pub fn test_counts(text: &str) -> Option<(u32, u32)> {
    /// The number just before `word` in `line` ("11 passed" → 11), skipping the places where
    /// no number precedes it ("test result: failed. 2 failed").
    fn before(line: &str, word: &str) -> Option<u32> {
        line.match_indices(word).find_map(|(at, _)| {
            line[..at]
                .trim_end()
                .rsplit(|c: char| !c.is_ascii_digit())
                .next()
                .and_then(|n| n.parse().ok())
        })
    }
    let mut found: Option<(u32, u32)> = None;
    for line in text.lines() {
        let lower = line.to_ascii_lowercase();
        // cargo: "test result: ok. 11 passed; 0 failed; ...", jest: "Tests: 1 failed, 11 passed",
        // pytest: "=== 11 passed, 1 failed in 0.4s ===".
        if !(lower.contains("passed") || lower.contains("failed")) {
            continue;
        }
        if !(lower.contains("test") || lower.contains("===")) {
            continue;
        }
        let passed = before(&lower, "passed");
        let failed = before(&lower, "failed");
        if passed.is_none() && failed.is_none() {
            continue;
        }
        let (p, f) = found.unwrap_or((0, 0));
        found = Some((p + passed.unwrap_or(0), f + failed.unwrap_or(0)));
    }
    found
}

/// One line of the activity summary: what happened in a step, in words.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ActivityFact {
    /// An agent modified `files` distinct files.
    Wrote {
        agent: String,
        files: usize,
    },
    /// An agent ran `n` commands.
    Ran {
        agent: String,
        n: usize,
    },
    /// The latest test run of the step.
    Tests {
        passed: u32,
        failed: u32,
    },
    /// An agent asked `n` permissions.
    Permission {
        agent: String,
        n: usize,
    },
    Question,
    Review,
    /// `n` errors (failed tool calls, agent errors).
    Errors {
        n: usize,
    },
    Artifact {
        name: String,
    },
    Checkpoint,
    /// The human answered `n` decisions.
    Answered {
        n: usize,
    },
    /// The human sent `n` instructions.
    Instructions {
        n: usize,
    },
    StepSucceeded,
    StepFailed,
}

impl ActivityFact {
    pub fn text(&self) -> String {
        match self {
            ActivityFact::Wrote { agent, files } => trf(
                if *files == 1 {
                    "ui.activity.wrote.one"
                } else {
                    "ui.activity.wrote.other"
                },
                &[("agent", agent.clone()), ("n", files.to_string())],
            )
            .to_string(),
            ActivityFact::Ran { agent, n } => trf(
                if *n == 1 {
                    "ui.activity.ran.one"
                } else {
                    "ui.activity.ran.other"
                },
                &[("agent", agent.clone()), ("n", n.to_string())],
            )
            .to_string(),
            ActivityFact::Tests { passed, failed: 0 } => {
                trn("ui.activity.tests_ok", passed).to_string()
            }
            ActivityFact::Tests { passed, failed } => trf(
                "ui.activity.tests_failed",
                &[
                    ("passed", passed.to_string()),
                    ("failed", failed.to_string()),
                ],
            )
            .to_string(),
            ActivityFact::Permission { agent, n } => trf(
                if *n == 1 {
                    "ui.activity.permission.one"
                } else {
                    "ui.activity.permission.other"
                },
                &[("agent", agent.clone()), ("n", n.to_string())],
            )
            .to_string(),
            ActivityFact::Question => tr("ui.activity.question").to_string(),
            ActivityFact::Review => tr("ui.activity.review").to_string(),
            ActivityFact::Errors { n } => trn(
                if *n == 1 {
                    "ui.activity.errors.one"
                } else {
                    "ui.activity.errors.other"
                },
                n,
            )
            .to_string(),
            ActivityFact::Artifact { name } => {
                trf("ui.activity.artifact", &[("name", name.clone())]).to_string()
            }
            ActivityFact::Checkpoint => tr("ui.activity.checkpoint").to_string(),
            ActivityFact::Answered { n } => trn(
                if *n == 1 {
                    "ui.activity.answered.one"
                } else {
                    "ui.activity.answered.other"
                },
                n,
            )
            .to_string(),
            ActivityFact::Instructions { n } => trn(
                if *n == 1 {
                    "ui.activity.instructions.one"
                } else {
                    "ui.activity.instructions.other"
                },
                n,
            )
            .to_string(),
            ActivityFact::StepSucceeded => tr("ui.activity.step_succeeded").to_string(),
            ActivityFact::StepFailed => tr("ui.activity.step_failed").to_string(),
        }
    }

    pub fn icon(&self) -> AppIcon {
        match self {
            ActivityFact::Wrote { .. } => AppIcon::FileWrite,
            ActivityFact::Ran { .. } => AppIcon::Terminal,
            ActivityFact::Tests { failed: 0, .. } | ActivityFact::StepSucceeded => {
                AppIcon::CircleCheck
            }
            ActivityFact::Tests { .. } | ActivityFact::Errors { .. } | ActivityFact::StepFailed => {
                AppIcon::CircleAlert
            }
            ActivityFact::Permission { .. } => AppIcon::Permission,
            ActivityFact::Question | ActivityFact::Review => AppIcon::HumanGate,
            ActivityFact::Artifact { .. } => AppIcon::FileNew,
            ActivityFact::Checkpoint => AppIcon::Rollback,
            ActivityFact::Answered { .. } | ActivityFact::Instructions { .. } => AppIcon::Chat,
        }
    }

    /// Red for errors and failed tests, else calm.
    pub fn is_problem(&self) -> bool {
        matches!(self, ActivityFact::Errors { .. } | ActivityFact::StepFailed)
            || matches!(self, ActivityFact::Tests { failed, .. } if *failed > 0)
    }
}

/// The facts of one step, for the activity tab.
#[derive(Debug, Clone, PartialEq)]
pub struct ActivityStep {
    pub step: String,
    pub state: Option<StepState>,
    pub facts: Vec<ActivityFact>,
}

/// At most this many facts per step: the summary stays a summary.
pub const ACTIVITY_MAX_FACTS: usize = 10;

/// Adds `n` to the counter of `key` in a small ordered map (keeps the first-seen order).
fn bump<K: PartialEq>(list: &mut Vec<(K, usize)>, key: K, n: usize) {
    if let Some(entry) = list.iter_mut().find(|(k, _)| *k == key) {
        entry.1 += n;
    } else {
        list.push((key, n));
    }
}

/// The activity summary: a few facts per step, built from the log, newest step first. `steps`
/// gives the order and the states; log lines without a step (status changes) are left out.
pub fn activity_summary(entries: &[LogEntry], steps: &[StepView]) -> Vec<ActivityStep> {
    // Steps in log order, then sorted by the orchestration order.
    let mut seen: Vec<String> = Vec::new();
    for entry in entries {
        if let Some(step) = &entry.step
            && !seen.contains(step)
        {
            seen.push(step.clone());
        }
    }
    let position = |step: &str| {
        steps
            .iter()
            .position(|s| s.id.as_str() == step)
            .unwrap_or(usize::MAX)
    };
    seen.sort_by_key(|s| position(s));
    seen.reverse();
    seen.into_iter()
        .map(|step| {
            let facts = step_facts(entries.iter().filter(|e| e.step.as_deref() == Some(&step)));
            let state = steps
                .iter()
                .find(|s| s.id.as_str() == step)
                .map(|s| s.state);
            ActivityStep { step, state, facts }
        })
        .filter(|s| !s.facts.is_empty())
        .collect()
}

fn step_facts<'a>(entries: impl Iterator<Item = &'a LogEntry>) -> Vec<ActivityFact> {
    let mut wrote: Vec<(String, Vec<String>)> = Vec::new();
    let mut ran: Vec<(String, usize)> = Vec::new();
    let mut permissions: Vec<(String, usize)> = Vec::new();
    let mut tests: Option<(u32, u32)> = None;
    let (mut errors, mut answered, mut instructions) = (0, 0, 0);
    let (mut question, mut review, mut checkpoint) = (false, false, false);
    let mut artifacts: Vec<String> = Vec::new();
    let mut end: Option<ActivityFact> = None;
    for entry in entries {
        let agent = entry.agent.clone().unwrap_or_default();
        match &entry.fact {
            LogFact::Wrote(path) => {
                let base = path.split("  ").next().unwrap_or(path).to_owned();
                match wrote.iter_mut().find(|(a, _)| *a == agent) {
                    Some((_, files)) => {
                        if !files.contains(&base) {
                            files.push(base);
                        }
                    }
                    None => wrote.push((agent, vec![base])),
                }
            }
            LogFact::Ran(_) => bump(&mut ran, agent, 1),
            LogFact::Tests { passed, failed } => tests = Some((*passed, *failed)),
            LogFact::Permission => bump(&mut permissions, agent, 1),
            LogFact::Question => question = true,
            LogFact::Review => review = true,
            LogFact::Error => errors += 1,
            LogFact::Artifact(name) => {
                if !artifacts.contains(name) {
                    artifacts.push(name.clone());
                }
            }
            LogFact::Checkpoint => checkpoint = true,
            LogFact::Answered => answered += 1,
            LogFact::Instruction => instructions += 1,
            LogFact::StepSucceeded => end = Some(ActivityFact::StepSucceeded),
            LogFact::StepFailed => end = Some(ActivityFact::StepFailed),
            LogFact::Message | LogFact::None => {}
        }
    }
    let mut facts = Vec::new();
    facts.extend(end);
    facts.extend(tests.map(|(passed, failed)| ActivityFact::Tests { passed, failed }));
    if errors > 0 {
        facts.push(ActivityFact::Errors { n: errors });
    }
    if review {
        facts.push(ActivityFact::Review);
    }
    if question {
        facts.push(ActivityFact::Question);
    }
    facts.extend(
        permissions
            .into_iter()
            .map(|(agent, n)| ActivityFact::Permission { agent, n }),
    );
    facts.extend(wrote.into_iter().map(|(agent, files)| ActivityFact::Wrote {
        agent,
        files: files.len(),
    }));
    facts.extend(
        ran.into_iter()
            .map(|(agent, n)| ActivityFact::Ran { agent, n }),
    );
    facts.extend(
        artifacts
            .into_iter()
            .map(|name| ActivityFact::Artifact { name }),
    );
    if answered > 0 {
        facts.push(ActivityFact::Answered { n: answered });
    }
    if instructions > 0 {
        facts.push(ActivityFact::Instructions { n: instructions });
    }
    if checkpoint {
        facts.push(ActivityFact::Checkpoint);
    }
    facts.truncate(ACTIVITY_MAX_FACTS);
    facts
}

/// What the raw log shows: the kinds picked (none picked = all), reads hidden by default, and
/// a search text.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct LogFilter {
    pub writes: bool,
    pub commands: bool,
    pub errors: bool,
    pub show_reads: bool,
    pub search: String,
}

impl LogFilter {
    pub fn any_kind(&self) -> bool {
        self.writes || self.commands || self.errors
    }

    pub fn keeps(&self, entry: &LogEntry) -> bool {
        if entry.kind == LogKind::Read && !self.show_reads {
            return false;
        }
        if self.any_kind() {
            let kept = (self.writes && entry.kind == LogKind::Write)
                || (self.commands && entry.kind == LogKind::Command)
                || (self.errors && entry.is_error());
            if !kept {
                return false;
            }
        }
        let needle = self.search.trim().to_lowercase();
        needle.is_empty()
            || entry.text.to_lowercase().contains(&needle)
            || entry
                .agent
                .as_deref()
                .is_some_and(|a| a.to_lowercase().contains(&needle))
    }
}

/// The indexes of the log lines the filter keeps.
pub fn filter_log(entries: &[LogEntry], filter: &LogFilter) -> Vec<usize> {
    entries
        .iter()
        .enumerate()
        .filter(|(_, e)| filter.keeps(e))
        .map(|(i, _)| i)
        .collect()
}

/// Why no agent works right now, in one line; `None` when the lanes should simply hide (the
/// execution ended, or agents do work).
pub fn idle_reason(exec: &ExecutionView, decisions: usize) -> Option<String> {
    if !exec.lanes.is_empty() {
        return None;
    }
    if let Some(queued) = exec.queue.first() {
        return Some(trf("ui.calm.idle.slot", &[("quota", queued.quota.clone())]).to_string());
    }
    match exec.status {
        ExecutionStatus::WaitingAnswer | ExecutionStatus::WaitingReview => {
            Some(tr("ui.calm.idle.decision").to_string())
        }
        _ if decisions > 0 => Some(tr("ui.calm.idle.decision").to_string()),
        ExecutionStatus::Paused | ExecutionStatus::PausedQuota => {
            Some(tr("ui.calm.idle.paused").to_string())
        }
        ExecutionStatus::Interrupted => Some(tr("ui.calm.idle.interrupted").to_string()),
        ExecutionStatus::Queued => Some(tr("ui.calm.idle.queued").to_string()),
        _ => None,
    }
}

/// One agent of the task screen: one row, no chart.
#[derive(Debug, Clone, PartialEq)]
pub struct AgentRow {
    pub name: String,
    pub harness: String,
    /// What it does ("écrit", "attend dev-2") and its color token.
    pub state: (String, u32),
    /// The file it last touched, from the log.
    pub file: Option<String>,
    /// "12 s ago", or "quiet for 7 min".
    pub activity: Option<LaneActivity>,
    pub finished: bool,
}

pub fn agent_rows(
    exec: &ExecutionView,
    entries: &[LogEntry],
    now: jiff::Timestamp,
) -> Vec<AgentRow> {
    exec.lanes
        .iter()
        .map(|lane| {
            let file = entries
                .iter()
                .rev()
                .filter(|e| e.agent.as_deref() == Some(lane.name.as_str()))
                .find_map(|e| match &e.fact {
                    LogFact::Wrote(path) => Some(path.clone()),
                    _ if e.kind == LogKind::Read => Some(e.text.clone()),
                    _ => None,
                })
                .map(|p| p.split("  ").next().unwrap_or(&p).to_owned());
            AgentRow {
                name: lane.name.clone(),
                harness: lane.harness.clone(),
                state: lane_status_text(&lane.status),
                file,
                activity: lane_activity(lane, now),
                finished: lane.status == LaneStatus::Finished,
            }
        })
        .collect()
}

/// What going back to a checkpoint undoes: `(steps, files)`, each `None` when it cannot be known.
pub fn rewind_cost(
    label: &CheckpointLabel,
    steps: &[StepView],
    entries: &[LogEntry],
) -> (Option<usize>, Option<usize>) {
    let first = match label {
        CheckpointLabel::AfterStep(step) => steps.iter().position(|s| &s.id == step).map(|i| i + 1),
        CheckpointLabel::BeforeStep(step) => steps.iter().position(|s| &s.id == step),
        CheckpointLabel::AgentFinished(_) | CheckpointLabel::TestsGreen => None,
    };
    let Some(first) = first else {
        return (None, None);
    };
    let undone: Vec<&str> = steps[first.min(steps.len())..]
        .iter()
        .filter(|s| s.state != StepState::Queued || s.started_at.is_some())
        .map(|s| s.id.as_str())
        .collect();
    // The log tells files only when its lines carry their step.
    let files = entries.iter().any(|e| e.step.is_some()).then(|| {
        let mut files: Vec<&str> = Vec::new();
        for entry in entries {
            if let (Some(step), LogFact::Wrote(path)) = (&entry.step, &entry.fact)
                && undone.contains(&step.as_str())
            {
                let path = path.split("  ").next().unwrap_or(path);
                if !files.contains(&path) {
                    files.push(path);
                }
            }
        }
        files.len()
    });
    (Some(undone.len()), files)
}

/// "Revenir ici · annule 3 étapes, 7 fichiers", leaving out what cannot be known.
pub fn rewind_text(steps: Option<usize>, files: Option<usize>) -> String {
    match rewind_undoes(steps, files) {
        Some(what) => trf("ui.calm.rewind.undoes", &[("what", what)]).to_string(),
        None => tr("ui.calm.rewind.here").to_string(),
    }
}

/// "annule 3 étapes, 7 fichiers"; `None` when nothing is known.
pub fn rewind_undoes(steps: Option<usize>, files: Option<usize>) -> Option<String> {
    let mut parts = Vec::new();
    if let Some(n) = steps.filter(|n| *n > 0) {
        parts.push(
            trn(
                if n == 1 {
                    "ui.calm.rewind.steps.one"
                } else {
                    "ui.calm.rewind.steps.other"
                },
                n,
            )
            .to_string(),
        );
    }
    if let Some(n) = files.filter(|n| *n > 0) {
        parts.push(
            trn(
                if n == 1 {
                    "ui.calm.rewind.files.one"
                } else {
                    "ui.calm.rewind.files.other"
                },
                n,
            )
            .to_string(),
        );
    }
    (!parts.is_empty()).then(|| parts.join(", "))
}

#[cfg(test)]
mod tests {
    use super::*;
    use honeypot_core::ProjectId;

    fn stuck(id: &str, task: &str, rule: StallRule, details: StallDetails) -> Decision {
        Decision {
            body: DecisionBody::StuckAlert {
                rule,
                agent: Some("dev".into()),
                details,
            },
            id: id.into(),
            task: task.into(),
            ..question(task, 1)
        }
    }

    #[test]
    fn each_stall_rule_reads_as_one_sentence_in_both_languages() {
        let say = |lang: &str, rule, details: &StallDetails| {
            stall_sentence_with(
                &|k, a| honeypot_i18n::translate_in(lang, k, a),
                rule,
                details,
            )
        };
        let minutes = StallDetails {
            minutes: Some(25),
            ..Default::default()
        };
        assert_eq!(
            say("fr", StallRule::NoProgress, &minutes),
            "Aucun progrès depuis 25 min"
        );
        assert_eq!(
            say("en", StallRule::NoProgress, &minutes),
            "No progress for 25 min"
        );
        let error = StallDetails {
            count: Some(4),
            error: Some("\n  test x failed\nsecond line".into()),
            ..Default::default()
        };
        assert_eq!(
            say("fr", StallRule::RepeatedError, &error),
            "Même erreur 4 fois : test x failed"
        );
        let long = StallDetails {
            count: Some(3),
            error: Some("e".repeat(300)),
            ..Default::default()
        };
        let sentence = say("en", StallRule::RepeatedError, &long);
        assert!(sentence.starts_with("Same error 3 times: eee"));
        assert!(sentence.ends_with('…') && sentence.chars().count() < 140);
        let turn = StallDetails {
            iteration: Some(3),
            max_iterations: Some(3),
            ..Default::default()
        };
        assert_eq!(
            say("fr", StallRule::LoopNearMax, &turn),
            "Dernier tour de boucle (3/3) sans approbation"
        );
        assert_eq!(
            say("en", StallRule::LoopNearMax, &turn),
            "Last loop turn (3/3) without approval"
        );
        // Details the service left out: a sentence without them, never a broken one.
        let none = StallDetails::default();
        assert_eq!(
            say("en", StallRule::NoProgress, &none),
            "No progress for a while"
        );
        assert_eq!(
            say("en", StallRule::LoopNearMax, &none),
            "Last loop turn without approval"
        );
    }

    #[test]
    fn stuck_alerts_come_first_and_dismiss_is_their_only_choice() {
        let alert = stuck("a", "t1", StallRule::NoProgress, StallDetails::default());
        let inbox = vec![question("t2", 1), alert.clone()];
        let groups = group_decisions(&inbox);
        assert_eq!(groups[0].0, DecisionGroup::Stuck);
        assert_eq!(decision_kind(&alert), DecisionKind::Stuck);
        assert_eq!(decision_choices(&alert.body), vec![Choice::DismissAlert]);
    }

    #[test]
    fn a_task_is_matched_to_its_alert_by_project_and_task() {
        let mut alert = stuck(
            "a",
            "t1",
            StallRule::NoProgress,
            StallDetails {
                minutes: Some(30),
                ..Default::default()
            },
        );
        alert.project = "demo".into();
        let inbox = vec![question("t1", 1), alert];
        let (demo, other): (ProjectId, ProjectId) = ("demo".into(), "other".into());
        assert!(stall_alert_of(&inbox, &demo, &"t1".into()).is_some());
        assert!(stall_alert_of(&inbox, &demo, &"t2".into()).is_none());
        assert!(stall_alert_of(&inbox, &other, &"t1".into()).is_none());
        // A plain question on the task is not an alert.
        let plain = vec![question("t1", 1)];
        assert!(stall_reason_of(&plain, &demo, &"t1".into()).is_none());
    }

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
    fn human_gate_kinds_go_through_the_catalog() {
        honeypot_i18n::set_locale("en");
        let gate = |detail: &str| StepView {
            id: "g".into(),
            kind: StepKind::HumanGate,
            state: StepState::Queued,
            detail: detail.into(),
            started_at: None,
            ended_at: None,
        };
        assert_eq!(step_meta(&gate("review")), "your turn \u{b7} review");
        assert_eq!(step_meta(&gate("signoff")), "your turn \u{b7} signoff");
        assert_eq!(step_meta(&gate("")), "your turn");
        assert_eq!(
            honeypot_i18n::translate_in("fr", "ui.step.gate.review", &[]),
            "relecture"
        );
    }

    #[test]
    fn meta_lines_drop_empty_parts() {
        assert_eq!(join_meta(["honeypot", ""]), "honeypot");
        assert_eq!(join_meta(["a", " ", "b"]), "a \u{b7} b");
        assert_eq!(join_meta(Vec::<String>::new()), "");
    }

    fn card(id: &str, status: Option<ExecutionStatus>) -> TaskCard {
        TaskCard {
            id: TaskId::from(id),
            project: ProjectId::from("honeypot"),
            project_name: String::new(),
            title: format!("Task {id}"),
            orchestration: "feature-standard".into(),
            status,
            steps_total: 7,
            steps_done: 0,
            human_step: None,
            current_step: None,
            minutes: None,
            badges: vec![],
            ticket: None,
            depends_on: vec![],
            depends_on_title: None,
            activity: Default::default(),
            parent: None,
            workstreams: None,
        }
    }

    #[test]
    fn running_executions_count_only_live_ones_of_the_project() {
        let mut other = card("z", Some(ExecutionStatus::Running));
        other.project = ProjectId::from("other");
        let tasks = vec![
            card("a", None),
            card("b", Some(ExecutionStatus::Running)),
            card("c", Some(ExecutionStatus::WaitingReview)),
            card("d", Some(ExecutionStatus::Paused)),
            card("e", Some(ExecutionStatus::Succeeded)),
            card("f", Some(ExecutionStatus::Interrupted)),
            card("g", Some(ExecutionStatus::Failed)),
            other,
        ];
        assert_eq!(running_executions(&tasks, &ProjectId::from("honeypot")), 3);
        assert_eq!(running_executions(&tasks, &ProjectId::from("other")), 1);
        assert_eq!(running_executions(&tasks, &ProjectId::from("none")), 0);
    }

    #[test]
    fn columns_are_computed_from_the_execution_status() {
        let tasks = vec![
            card("a", None),
            card("b", Some(ExecutionStatus::Running)),
            card("c", Some(ExecutionStatus::WaitingAnswer)),
            card("d", Some(ExecutionStatus::WaitingReview)),
            card("e", Some(ExecutionStatus::Succeeded)),
        ];
        let columns = kanban_columns(&tasks, None, "");
        let ids = |ix: usize| {
            columns[ix]
                .cards
                .iter()
                .map(|c| c.id.to_string())
                .collect::<Vec<_>>()
        };
        assert_eq!(columns.len(), 5, "no exceptional column when it is empty");
        assert_eq!(ids(0), ["a"]);
        assert_eq!(ids(1), ["b"]);
        assert_eq!(ids(2), ["c"]);
        assert_eq!(ids(3), ["d"]);
        assert_eq!(ids(4), ["e"]);
    }

    #[test]
    fn exceptional_columns_appear_only_when_used() {
        let tasks = vec![
            card("a", Some(ExecutionStatus::Failed)),
            card("b", Some(ExecutionStatus::PausedQuota)),
        ];
        let columns: Vec<KanbanColumn> = kanban_columns(&tasks, None, "")
            .into_iter()
            .map(|c| c.column)
            .collect();
        assert_eq!(
            &columns[5..],
            [KanbanColumn::Failed, KanbanColumn::PausedQuota]
        );
    }

    #[test]
    fn project_filter_and_search_narrow_the_cards() {
        let mut other = card("x", None);
        other.project = ProjectId::from("api-events");
        other.title = "Migrer l'API".into();
        let tasks = vec![card("a", None), other];
        let total = |cols: Vec<ColumnVm>| cols.iter().map(|c| c.cards.len()).sum::<usize>();
        assert_eq!(total(kanban_columns(&tasks, Some("api-events"), "")), 1);
        assert_eq!(total(kanban_columns(&tasks, None, "MIGRER")), 1);
        assert_eq!(total(kanban_columns(&tasks, None, "")), 2);
    }

    #[test]
    fn drag_and_drop_only_sorts_todo_and_launches() {
        let todo = card("a", None);
        let running = card("b", Some(ExecutionStatus::Running));
        let all = vec![todo.clone(), running.clone()];
        assert_eq!(
            drop_action(&todo, KanbanColumn::Todo, &all),
            DropAction::Reorder
        );
        assert_eq!(
            drop_action(&todo, KanbanColumn::InProgress, &all),
            DropAction::OpenLaunch
        );
        assert_eq!(
            drop_action(&todo, KanbanColumn::Done, &all),
            DropAction::Refuse
        );
        assert_eq!(
            drop_action(&running, KanbanColumn::Todo, &all),
            DropAction::Refuse
        );
        assert_eq!(
            drop_action(&running, KanbanColumn::Done, &all),
            DropAction::Refuse
        );
    }

    #[test]
    fn a_blocked_task_cannot_be_launched() {
        let dep = card("dep", Some(ExecutionStatus::Running));
        let mut blocked = card("b", None);
        blocked.depends_on = vec![dep.id.clone()];
        let mut all = vec![dep, blocked.clone()];
        assert!(is_blocked(&blocked, &all));
        assert_eq!(
            drop_action(&blocked, KanbanColumn::InProgress, &all),
            DropAction::Refuse
        );
        all[0].status = Some(ExecutionStatus::Succeeded);
        assert!(!is_blocked(&blocked, &all));
    }

    #[test]
    fn reorder_moves_in_front_of_a_card_or_to_the_end() {
        let ids: Vec<TaskId> = ["a", "b", "c"].iter().map(|s| TaskId::from(*s)).collect();
        let to_strings = |v: Vec<TaskId>| v.into_iter().map(|i| i.to_string()).collect::<Vec<_>>();
        assert_eq!(
            to_strings(reorder(&ids, &ids[2], Some(&ids[0]))),
            ["c", "a", "b"]
        );
        assert_eq!(to_strings(reorder(&ids, &ids[0], None)), ["b", "c", "a"]);
        assert_eq!(
            to_strings(reorder(&ids, &ids[1], Some(&ids[1]))),
            ["a", "b", "c"]
        );
    }

    #[test]
    fn progress_segments_follow_the_state() {
        let mut running = card("a", Some(ExecutionStatus::Running));
        running.steps_done = 2;
        running.human_step = Some(4);
        let s = segments(&running);
        assert_eq!(s.len(), 7);
        assert_eq!(
            s[..5],
            [
                Segment::Done,
                Segment::Done,
                Segment::Running,
                Segment::Todo,
                Segment::Human
            ]
        );
        let mut done = card("b", Some(ExecutionStatus::Succeeded));
        done.steps_done = 7;
        assert!(segments(&done).iter().all(|s| *s == Segment::Done));
    }

    #[test]
    fn step_visuals() {
        let step = |kind, state| StepView {
            id: "s".into(),
            kind,
            state,
            detail: String::new(),
            started_at: None,
            ended_at: None,
        };
        assert_eq!(
            step_visual(&step(StepKind::Agent, StepState::Succeeded)),
            StepVisual::Done
        );
        assert_eq!(
            step_visual(&step(StepKind::Supervised, StepState::Running)),
            StepVisual::Running
        );
        assert_eq!(
            step_visual(&step(StepKind::HumanGate, StepState::Queued)),
            StepVisual::Human
        );
        assert_eq!(
            step_visual(&step(StepKind::Action, StepState::Queued)),
            StepVisual::Todo
        );
        assert_eq!(
            step_visual(&step(StepKind::Agent, StepState::Failed)),
            StepVisual::Failed
        );
    }

    #[test]
    fn tasks_are_grouped_like_the_cockpit_list() {
        let tasks = vec![
            card("a", None),
            card("b", Some(ExecutionStatus::Running)),
            card("c", Some(ExecutionStatus::WaitingReview)),
            card("d", Some(ExecutionStatus::Failed)),
        ];
        let groups: Vec<TaskGroup> = group_tasks(&tasks, &[], None)
            .into_iter()
            .map(|(g, _)| g)
            .collect();
        assert_eq!(
            groups,
            [
                TaskGroup::WaitingForYou,
                TaskGroup::Attention,
                TaskGroup::InProgress,
                TaskGroup::Todo,
            ]
        );
        let tasks = vec![
            card("a", Some(ExecutionStatus::Running)),
            card("b", Some(ExecutionStatus::Succeeded)),
            card("c", Some(ExecutionStatus::Interrupted)),
            card("d", Some(ExecutionStatus::PausedQuota)),
        ];
        let groups: Vec<(TaskGroup, usize)> = group_tasks(&tasks, &[], None)
            .into_iter()
            .map(|(g, cards)| (g, cards.len()))
            .collect();
        assert_eq!(
            groups,
            [
                (TaskGroup::Attention, 2),
                (TaskGroup::InProgress, 1),
                (TaskGroup::Other, 1)
            ]
        );
    }

    #[test]
    fn the_action_bar_puts_the_likely_next_action_first() {
        use ExecutionStatus::*;
        assert_eq!(primary_action(Interrupted, 0), Some(PrimaryAction::Resume));
        assert_eq!(primary_action(PausedQuota, 0), Some(PrimaryAction::Resume));
        assert_eq!(primary_action(Paused, 2), Some(PrimaryAction::Resume));
        assert_eq!(
            primary_action(WaitingReview, 1),
            Some(PrimaryAction::OpenReview)
        );
        assert_eq!(
            primary_action(WaitingAnswer, 2),
            Some(PrimaryAction::Answer(2))
        );
        assert_eq!(primary_action(Running, 0), None);
        assert_eq!(primary_action(Failed, 0), Some(PrimaryAction::Relaunch));
        assert_eq!(primary_action(Succeeded, 0), Some(PrimaryAction::Relaunch));
        assert!(can_cancel_execution(Interrupted));
        assert!(!can_cancel_execution(Failed));
        assert!(can_cancel_step(Running));
        assert!(!can_cancel_step(Paused));
        assert!(can_edit_task(None));
        assert!(can_edit_task(Some(Failed)));
        assert!(!can_edit_task(Some(Running)));
    }

    #[test]
    fn steps_say_who_works_on_them_and_why_they_wait() {
        let agent = |name: &str, model: Option<&str>, role| StepAgent {
            name: name.into(),
            harness: "claude".into(),
            model: model.map(Into::into),
            role,
        };
        let (main, calls) = step_agents_text(&[
            agent("sup", Some("opus"), AgentRole::Supervisor),
            agent("dev", None, AgentRole::SubAgent),
        ]);
        assert_eq!(main.as_deref(), Some("sup · claude · opus"));
        assert!(calls.unwrap().contains("dev"));
        assert_eq!(step_agents_text(&[]), (None, None));
        let text = queue_text(&QueuedStep {
            step: None,
            quota: "codex".into(),
            reason: QueueReason::HarnessLimit(3),
        });
        assert!(text.contains("codex") && text.contains('3'), "{text}");
        assert!(format_duration(130).contains('2'));
    }

    #[test]
    fn decisions_are_grouped_blocking_first() {
        let decision = |body| Decision {
            id: "r".into(),
            execution: "e".into(),
            task: "t".into(),
            task_title: "T".into(),
            project: "p".into(),
            project_name: "P".into(),
            step: "s".into(),
            minutes_ago: 1,
            body,
            link: None,
            overdue: false,
        };
        let inbox = vec![
            decision(DecisionBody::DiffReview {
                summary: String::new(),
                files: 1,
            }),
            decision(DecisionBody::StepFailure {
                agent: None,
                error: String::new(),
            }),
            decision(DecisionBody::Question {
                text: String::new(),
                options: vec![],
            }),
            decision(DecisionBody::TaskProposal {
                title: String::new(),
                description: String::new(),
                criteria: vec![],
                proposed_by: "dev".into(),
            }),
        ];
        let groups = group_decisions(&inbox);
        assert_eq!(groups[0].0, DecisionGroup::BlocksAgent);
        assert_eq!(groups[0].1.len(), 2);
        assert_eq!(groups[1].0, DecisionGroup::Validation);
        assert_eq!(groups[2].0, DecisionGroup::Proposals);
    }

    /// An open question of `task`, asked `minutes_ago`.
    fn question(task: &str, minutes_ago: u32) -> Decision {
        Decision {
            id: format!("r-{task}-{minutes_ago}").into(),
            execution: "e".into(),
            task: task.into(),
            task_title: "T".into(),
            project: "honeypot".into(),
            project_name: "HoneyPot".into(),
            step: "s".into(),
            minutes_ago,
            body: DecisionBody::Question {
                text: String::new(),
                options: vec![],
            },
            link: None,
            overdue: false,
        }
    }

    // ------------------------------------------------------------ workstreams

    fn parent_ref(task: &str) -> ParentRef {
        ParentRef {
            project: ProjectId::from("api"),
            task: TaskId::from(task),
            found: true,
            title: Some("Parent".into()),
            project_name: Some("API".into()),
        }
    }

    fn workstream(task: &str, family: honeypot_core::StateFamily) -> Workstream {
        serde_json::from_value(serde_json::json!({
            "project": "site-web",
            "task": task,
            "title": "Child",
            "family": family,
        }))
        .expect("workstream")
    }

    #[test]
    fn a_child_task_folds_into_its_parent_on_the_home() {
        let mut child = card("child", Some(ExecutionStatus::WaitingAnswer));
        child.parent = Some(parent_ref("parent"));
        let day = jiff::Timestamp::now();
        assert_eq!(home_group(&child, &[], day), None);
        // A parent whose parent is gone shows on its own.
        child.parent.as_mut().expect("parent").found = false;
        assert!(home_group(&child, &[], day).is_some());
    }

    #[test]
    fn a_parent_takes_the_group_of_its_most_urgent_part() {
        use honeypot_core::StateFamily as F;
        let day = jiff::Timestamp::now();
        let mut parent = card("parent", Some(ExecutionStatus::Running));
        assert_eq!(home_group(&parent, &[], day), Some(HomeGroup::Running));
        parent.workstreams = Some(TaskWorkstreams {
            family: F::YourTurn,
            items: vec![workstream("c1", F::YourTurn)],
        });
        assert_eq!(home_group(&parent, &[], day), Some(HomeGroup::YourTurn));
        parent.workstreams = Some(TaskWorkstreams {
            family: F::Done,
            items: vec![workstream("c1", F::Done)],
        });
        assert_eq!(home_group(&parent, &[], day), Some(HomeGroup::Running));
        // A waiting parent with a running workstream sits with the running ones.
        let mut waiting = card("parent", None);
        waiting.workstreams = Some(TaskWorkstreams {
            family: F::Runs,
            items: vec![workstream("c1", F::Runs)],
        });
        assert_eq!(home_group(&waiting, &[], day), Some(HomeGroup::Running));
    }

    #[test]
    fn a_parent_line_shows_the_state_of_its_group() {
        use honeypot_core::StateFamily as F;
        let now = jiff::Timestamp::now();
        let mut parent = card("parent", Some(ExecutionStatus::Running));
        parent.workstreams = Some(TaskWorkstreams {
            family: F::YourTurn,
            items: vec![workstream("c1", F::YourTurn)],
        });
        let group = home_group(&parent, &[], now).unwrap();
        assert_eq!(group, HomeGroup::YourTurn);
        let row = home_row(&parent, group, &[], now);
        assert_eq!(row.badge, TaskState::Answer);
        assert_eq!(row.badge.family(), StateFamily::YourTurn);
        assert_eq!(row.badge.icon(), AppIcon::HumanGate);
        // A task in its own group keeps its own state.
        let plain = card("plain", Some(ExecutionStatus::Running));
        let row = home_row(&plain, HomeGroup::Running, &[], now);
        assert_eq!(row.badge, TaskState::Running);
        assert_eq!(
            home_badge(TaskState::Todo, HomeGroup::ToResume),
            TaskState::Interrupted
        );
    }

    #[test]
    fn a_child_task_says_which_task_it_belongs_to() {
        let mut child = card("child", Some(ExecutionStatus::Running));
        assert_eq!(part_of_text(&child), None);
        child.parent = Some(parent_ref("parent"));
        let text = part_of_text(&child).unwrap();
        assert!(
            text.contains(&child.parent.as_ref().unwrap().label()),
            "{text}"
        );
    }

    #[test]
    fn a_workstream_decision_counts_for_its_parent_once() {
        let parent = card("parent", Some(ExecutionStatus::Running));
        let mut child = card("child", Some(ExecutionStatus::WaitingAnswer));
        child.parent = Some(parent_ref("parent"));
        let mut asked = question("child", 2);
        asked.link = Some(DecisionLink {
            parent: parent_ref("parent"),
            agent: Some("dev".into()),
            escalation: None,
        });
        asked.project = ProjectId::from("site-web");
        let inbox = vec![asked];
        assert!(waits_for_you(&parent, &inbox));
        assert_eq!(your_turn_count(&[parent, child], &inbox, None).tasks, 1);
    }

    #[test]
    fn workstream_pills_say_their_state_and_only_your_turn_is_amber() {
        use honeypot_core::StateFamily as F;
        let mut running = workstream("c1", F::Runs);
        running.steps_done = 2;
        running.steps_total = 6;
        let pill = workstream_pill(&running);
        assert!(
            pill.state.contains('3') && pill.state.contains('6'),
            "{}",
            pill.state
        );
        assert!(!pill.your_turn);
        assert_ne!(pill.state, pill.word);

        let asks = workstream_pill(&workstream("c2", F::YourTurn));
        assert!(asks.your_turn);
        assert_eq!(asks.icon, AppIcon::HumanGate);

        let mut pending = workstream("c3", F::YourTurn);
        pending.launch_pending = true;
        let pill = workstream_pill(&pending);
        assert_eq!(
            pill.state,
            tr("ui.workstream.state.launch_pending").to_string()
        );

        let mut done = workstream("c4", F::Done);
        done.end = Some(honeypot_core::WorkstreamEnd::Done);
        let pill = workstream_pill(&done);
        assert_eq!(pill.icon, AppIcon::CircleCheck);
        assert!(!pill.your_turn);
    }

    #[test]
    fn an_escalated_question_says_why_it_reached_the_human() {
        let mut asked = question("child", 2);
        assert_eq!(escalation_text(&asked), None);
        asked.link = Some(DecisionLink {
            parent: parent_ref("parent"),
            agent: Some("dev".into()),
            escalation: Some(Escalation {
                why: honeypot_core::QuestionEscalation::Supervisor,
                note: Some("product call".into()),
            }),
        });
        let text = escalation_text(&asked).expect("escalated");
        assert!(text.contains("product call"), "{text}");
        let origin = decision_origin(&asked).expect("origin");
        assert!(
            origin.contains("HoneyPot") && origin.contains("dev"),
            "{origin}"
        );
    }

    #[test]
    fn only_the_questions_an_agent_answered_are_settled() {
        let q = |answer: Option<&str>, by: Option<&str>| RoutedQuestion {
            project: ProjectId::from("site-web"),
            task: TaskId::from("c1"),
            task_title: String::new(),
            execution: "e".into(),
            request: "r".into(),
            agent: "dev".into(),
            question: "?".into(),
            asked_at: jiff::Timestamp::now(),
            escalated: None,
            escalation_note: None,
            answer: answer.map(Into::into),
            answered_by: by.map(Into::into),
            answered_at: None,
        };
        let all = vec![
            q(Some("yes"), Some("supervisor")),
            q(Some("no"), None),
            q(None, None),
        ];
        assert_eq!(settled_questions(&all).len(), 1);
    }

    #[test]
    fn a_launch_approval_is_a_validation_with_launch_first() {
        let launch = Decision {
            body: DecisionBody::LaunchApproval {
                title: "Child".into(),
                orchestration: None,
                feedback: None,
            },
            ..question("child", 1)
        };
        assert_eq!(decision_group(&launch), DecisionGroup::Validation);
        assert_eq!(
            decision_choices(&launch.body),
            vec![Choice::Launch, Choice::RefuseLaunch]
        );
        assert_eq!(
            choice_style(Choice::Launch),
            crate::components::BtnKind::Primary
        );
    }

    #[test]
    fn one_function_maps_a_state_to_its_family_color_and_icon() {
        let slot = |mut card: TaskCard| {
            card.activity.waiting_slot = Some("claude".into());
            card
        };
        assert_eq!(task_state(&card("a", None)), TaskState::Todo);
        // Queued, or running with every agent waiting for a harness slot: not running.
        let queued = card("q", Some(ExecutionStatus::Queued));
        assert_eq!(task_state(&queued), TaskState::WaitingSlot);
        let held = slot(card("h", Some(ExecutionStatus::Running)));
        assert_eq!(task_state(&held), TaskState::WaitingSlot);
        assert_eq!(TaskState::WaitingSlot.family(), StateFamily::Waiting);
        assert_ne!(TaskState::WaitingSlot.icon(), TaskState::Running.icon());

        let running = card("r", Some(ExecutionStatus::Running));
        assert_eq!(task_state(&running), TaskState::Running);
        assert_eq!(task_state(&running).family().color(), theme::RUNNING);

        let mut asked = card("p", Some(ExecutionStatus::WaitingAnswer));
        assert_eq!(task_state(&asked), TaskState::Answer);
        asked.badges.push(Badge::PermissionAsked);
        assert_eq!(task_state(&asked), TaskState::Permission);
        assert_eq!(task_state(&asked).family().color(), theme::ACCENT);

        assert_eq!(StateFamily::Done.color(), theme::SUCCESS);
        assert_eq!(StateFamily::Waiting.color(), theme::TEXT_SUBTLE);
        assert_eq!(StateFamily::Problem.color(), theme::DANGER);
        assert_eq!(TaskState::Failed.family(), StateFamily::Problem);
        assert_eq!(TaskState::Interrupted.family(), StateFamily::Problem);
        // The kanban columns and the status chips read the same families.
        assert_eq!(column_color(KanbanColumn::InProgress), theme::RUNNING);
        assert_eq!(column_color(KanbanColumn::ToReview), theme::ACCENT);
        assert_ne!(
            status_colors(ExecutionStatus::Queued),
            status_colors(ExecutionStatus::Running)
        );
    }

    #[test]
    fn your_turn_counts_decisions_and_the_tasks_they_belong_to() {
        honeypot_i18n::set_locale("en");
        let tasks = vec![
            card("a", Some(ExecutionStatus::WaitingAnswer)),
            card("b", Some(ExecutionStatus::Running)),
            // A review without decision still waits for the user.
            card("c", Some(ExecutionStatus::WaitingReview)),
            card("d", Some(ExecutionStatus::Running)),
        ];
        let inbox = vec![question("a", 3), question("a", 1), question("b", 2)];
        let count = your_turn_count(&tasks, &inbox, None);
        assert_eq!(
            count,
            YourTurnCount {
                decisions: 3,
                tasks: 3
            }
        );
        assert_eq!(your_turn_text(count), "3 decisions on 3 tasks");
        assert_eq!(
            your_turn_count(&tasks, &inbox, Some("other")),
            YourTurnCount::default()
        );
        assert_eq!(
            your_turn_text(YourTurnCount::default()),
            "Nothing waits for you"
        );
        assert!(waits_for_you(&tasks[1], &inbox));
        assert!(!waits_for_you(&tasks[3], &inbox));
    }

    #[test]
    fn live_counts_never_count_a_queued_task_as_running() {
        honeypot_i18n::set_locale("en");
        let mut held = card("h", Some(ExecutionStatus::Running));
        held.activity.waiting_slot = Some("codex".into());
        let tasks = vec![
            card("r", Some(ExecutionStatus::Running)),
            card("q", Some(ExecutionStatus::Queued)),
            held,
            card("w", Some(ExecutionStatus::WaitingAnswer)),
        ];
        let counts = live_counts(&tasks, None);
        assert_eq!(
            counts,
            LiveCounts {
                running: 1,
                waiting_slot: 2
            }
        );
        assert_eq!(
            live_counts_texts(counts),
            ("1 active".to_owned(), "2 waiting".to_owned())
        );
    }

    #[test]
    fn step_progress_reads_number_total_and_id() {
        let mut c = card("a", Some(ExecutionStatus::Running));
        assert_eq!(step_progress(&c), None);
        c.current_step = Some("implementation".into());
        assert_eq!(step_progress(&c).as_deref(), Some("implementation"));
        c.activity.step_number = Some(3);
        assert_eq!(
            step_progress(&c).as_deref(),
            Some("3/7 \u{b7} implementation")
        );
        c.current_step = None;
        assert_eq!(step_progress(&c).as_deref(), Some("3/7"));
    }

    #[test]
    fn the_home_groups_tasks_in_order_and_hides_empty_groups() {
        honeypot_i18n::set_locale("en");
        let t = |s: &str| s.parse::<jiff::Timestamp>().unwrap();
        let now = t("2026-12-02T15:00:00Z");
        let day_start = t("2026-12-02T00:00:00Z");
        let with = |mut c: TaskCard, last: &str, started: &str| {
            c.activity.last_event_at = Some(t(last));
            c.activity.started_at = Some(t(started));
            c.activity.step_started_at = Some(t(started));
            c
        };
        let mut failed = with(
            card("f", Some(ExecutionStatus::Failed)),
            "2026-12-02T14:00:00Z",
            "2026-12-02T13:00:00Z",
        );
        failed.activity.reason = Some("tests failed".into());
        let tasks = vec![
            card("todo", None),
            // Quiet for 10 min: shown first among the running tasks.
            with(
                card("quiet", Some(ExecutionStatus::Running)),
                "2026-12-02T14:50:00Z",
                "2026-12-02T09:10:00Z",
            ),
            with(
                card("busy", Some(ExecutionStatus::Running)),
                "2026-12-02T14:59:50Z",
                "2026-12-02T14:00:00Z",
            ),
            with(
                card("ask", Some(ExecutionStatus::WaitingAnswer)),
                "2026-12-02T14:55:00Z",
                "2026-12-02T12:00:00Z",
            ),
            failed,
            with(
                card("done", Some(ExecutionStatus::Succeeded)),
                "2026-12-02T11:00:00Z",
                "2026-12-02T10:00:00Z",
            ),
            with(
                card("old", Some(ExecutionStatus::Succeeded)),
                "2026-12-01T11:00:00Z",
                "2026-12-01T10:00:00Z",
            ),
        ];
        let inbox = vec![question("ask", 5)];
        let vm = home_view(&tasks, &inbox, None, now, day_start);
        let order: Vec<HomeGroup> = vm.groups.iter().map(|(g, _)| *g).collect();
        // No task waits for a slot: that group is hidden.
        assert_eq!(
            order,
            vec![
                HomeGroup::YourTurn,
                HomeGroup::Running,
                HomeGroup::ToResume,
                HomeGroup::DoneToday
            ]
        );
        let ids = |group| -> Vec<String> {
            vm.rows(group)
                .iter()
                .map(|r| r.card.id.to_string())
                .collect()
        };
        assert_eq!(ids(HomeGroup::Running), vec!["quiet", "busy"]);
        assert_eq!(ids(HomeGroup::DoneToday), vec!["done"]);
        let quiet = &vm.rows(HomeGroup::Running)[0];
        assert_eq!(quiet.quiet.as_deref(), Some("quiet for 10 min"));
        assert_eq!(vm.rows(HomeGroup::Running)[1].quiet, None);
        assert_eq!(
            vm.rows(HomeGroup::ToResume)[0].reason.as_deref(),
            Some("tests failed")
        );
        let ask = &vm.rows(HomeGroup::YourTurn)[0];
        assert_eq!(ask.decisions, 1);
        assert!(!ask.review);
        assert!(ask.reason.as_deref().unwrap().contains("5 min"));
        assert_eq!(vm.done_today, 1);
        assert_eq!(vm.to_resume, 1);
        assert_eq!(vm.since, Some(t("2026-12-02T09:10:00Z")));
        assert!(!vm.calm());

        assert_eq!(
            home_summary_text(&vm, Some("9:10".into())).as_deref(),
            Some(
                "Since 9:10: 1 done \u{b7} 1 to resume \u{b7} 1 waits for you \u{b7} 2 moving on their own"
            )
        );
        assert_eq!(clock_text(9, 5), "9:05");
    }

    #[test]
    fn a_calm_home_says_what_runs() {
        honeypot_i18n::set_locale("en");
        let vm = home_view(
            &[],
            &[],
            None,
            jiff::Timestamp::UNIX_EPOCH,
            jiff::Timestamp::UNIX_EPOCH,
        );
        assert!(vm.calm());
        assert!(vm.groups.is_empty());
        assert_eq!(home_summary_text(&vm, None), None);
        assert_eq!(home_calm_text(&vm).0, "Nothing waits for you.");
        let tasks = vec![
            card("r", Some(ExecutionStatus::Running)),
            card("s", Some(ExecutionStatus::Running)),
            card("q", Some(ExecutionStatus::Queued)),
        ];
        let vm = home_view(
            &tasks,
            &[],
            None,
            jiff::Timestamp::UNIX_EPOCH,
            jiff::Timestamp::UNIX_EPOCH,
        );
        assert!(vm.calm());
        assert_eq!(
            home_calm_text(&vm).1,
            "2 tasks move on without you. 1 waits for a slot."
        );
    }

    #[test]
    fn log_rows_carry_the_ranges_to_color() {
        let entry = LogEntry {
            time: "14:03".into(),
            kind: LogKind::Write,
            text: "src/a.rs  +4 −1".into(),
            ..Default::default()
        };
        let row = log_row(&entry);
        assert_eq!(&row.text[row.time.clone()], "14:03");
        assert_eq!(
            row.text[row.kind.clone()].trim(),
            tr("ui.log.kind.write").as_ref()
        );
        assert!(row.text.ends_with("src/a.rs  +4 −1"));
    }

    #[test]
    fn copy_all_contains_every_entry_not_only_the_rendered_rows() {
        let entries: Vec<LogEntry> = (0..5000)
            .map(|i| LogEntry {
                time: "10:00".into(),
                kind: LogKind::Read,
                text: format!("file-{i}.rs"),
                ..Default::default()
            })
            .collect();
        let text = log_to_text(&entries);
        assert_eq!(text.lines().count(), 5000);
        assert!(text.lines().next().unwrap().ends_with("file-0.rs"));
        assert!(text.lines().last().unwrap().ends_with("file-4999.rs"));
    }

    #[test]
    fn diff_flattening_and_totals() {
        let line = |kind| DiffLine {
            kind,
            old_no: None,
            new_no: None,
            text: "x".into(),
        };
        let diff = DiffData {
            files: vec![
                DiffFile {
                    path: "a.rs".into(),
                    added: 2,
                    removed: 1,
                    lines: vec![
                        line(DiffKind::Added),
                        line(DiffKind::Added),
                        line(DiffKind::Removed),
                    ],
                },
                DiffFile {
                    path: "b.rs".into(),
                    added: 1,
                    removed: 0,
                    lines: vec![line(DiffKind::Added)],
                },
            ],
        };
        let flat = flatten_diff(&diff);
        assert_eq!(flat.len(), 6, "4 lines + 2 file headers");
        assert_eq!(flat[0].text, "a.rs");
        assert_eq!(
            diff_totals(&diff),
            DiffStats {
                files: 2,
                added: 3,
                removed: 1
            }
        );
    }

    #[test]
    fn markdown_is_read_as_paragraphs_and_bullets() {
        let lines = markdown_lines("# Title\n\nA paragraph.\n\n- one\n- two\n");
        assert_eq!(
            lines,
            vec![
                MdLine {
                    bullet: false,
                    text: "Title".into()
                },
                MdLine {
                    bullet: false,
                    text: "A paragraph.".into()
                },
                MdLine {
                    bullet: true,
                    text: "one".into()
                },
                MdLine {
                    bullet: true,
                    text: "two".into()
                },
            ]
        );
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
    fn step_times_and_lane_activity() {
        honeypot_i18n::set_locale("en");
        let t = |s: &str| s.parse::<jiff::Timestamp>().unwrap();
        let now = t("2026-12-02T10:00:00Z");
        assert_eq!(format_age_seconds(3), "just now");
        assert_eq!(format_age_seconds(12), "12 s ago");
        assert_eq!(format_age_seconds(300), "5 min ago");
        assert_eq!(format_span(40), "40 s");

        let mut step = StepView {
            id: "build".into(),
            kind: StepKind::Agent,
            state: StepState::Running,
            detail: String::new(),
            started_at: Some(t("2026-12-02T09:55:00Z")),
            ended_at: None,
        };
        assert_eq!(
            step_started_text(&step, now).as_deref(),
            Some("started 5 min ago")
        );
        assert_eq!(step_duration(&step), None);
        step.state = StepState::Succeeded;
        step.ended_at = Some(t("2026-12-02T09:59:00Z"));
        assert_eq!(step_started_text(&step, now), None);
        assert_eq!(step_duration(&step).as_deref(), Some("4 min"));

        let mut lane = LaneView {
            name: "dev-1".into(),
            harness: "codex".into(),
            blocks: Vec::new(),
            status: LaneStatus::Writing,
            last_activity: Some(t("2026-12-02T09:59:48Z")),
        };
        let recent = lane_activity(&lane, now).unwrap();
        assert_eq!(recent.text, "12 s ago");
        assert!(!recent.idle);
        // Working but silent for 7 min: idle.
        lane.last_activity = Some(t("2026-12-02T09:53:00Z"));
        let idle = lane_activity(&lane, now).unwrap();
        assert!(idle.idle);
        assert!(idle.text.contains("7 min"), "{}", idle.text);
        // Finished agents are silent on purpose.
        lane.status = LaneStatus::Finished;
        assert!(!lane_activity(&lane, now).unwrap().idle);
        lane.last_activity = None;
        assert_eq!(lane_activity(&lane, now), None);
    }

    fn at(seq: u64, item: TranscriptItem) -> TranscriptEntry {
        TranscriptEntry {
            seq,
            ts: "2026-05-01T10:00:00Z".parse().unwrap(),
            item,
        }
    }

    fn human(text: &str, images: usize, delivered: bool) -> TranscriptItem {
        TranscriptItem::HumanMessage {
            id: "m1".into(),
            text: text.into(),
            attachments: (0..images)
                .map(|n| honeypot_core::Attachment {
                    id: format!("a{n}"),
                    media_type: "image/png".into(),
                    size: 3,
                    file: format!("a{n}.png"),
                })
                .collect(),
            delivery: MessageDelivery::NextTurn,
            delivered,
        }
    }

    fn say(text: &str) -> TranscriptItem {
        TranscriptItem::AgentMessage { text: text.into() }
    }

    fn call(tool: &str, input: serde_json::Value) -> TranscriptItem {
        TranscriptItem::ToolCall {
            call_id: None,
            tool: tool.into(),
            input,
            output: None,
            is_error: false,
        }
    }

    #[test]
    fn a_transcript_folds_into_bubbles() {
        let entries = [
            at(1, TranscriptItem::TurnCompleted),
            at(2, call("Read", serde_json::json!({ "file_path": "a.rs" }))),
            at(3, say("Reading done.")),
            at(4, say("  ")),
            at(5, call("Edit", serde_json::json!({ "file_path": "a.rs" }))),
            at(6, TranscriptItem::TurnCompleted),
            at(7, human("And the tests?", 2, false)),
            at(
                8,
                TranscriptItem::Permission {
                    request: honeypot_core::RequestId::from("p1"),
                    tool: "Bash".into(),
                    input: serde_json::json!({ "command": "cargo test" }),
                    decision: Some(honeypot_core::PermissionDecision::AllowOnce),
                    answered_at: Some(jiff::Timestamp::UNIX_EPOCH),
                },
            ),
            at(9, say("Tests pass.")),
            at(
                10,
                TranscriptItem::Error {
                    message: "quota".into(),
                },
            ),
        ];
        let bubbles = chat_messages(&entries);
        assert_eq!(
            bubbles,
            [
                ChatMessage::Agent {
                    text: vec!["Reading done.".into()],
                    tools: vec![ToolUse::Read("a.rs".into()), ToolUse::Write("a.rs".into())],
                },
                ChatMessage::User {
                    text: "And the tests?".into(),
                    images: vec![
                        ImageRef {
                            file: "a0.png".into(),
                            media_type: "image/png".into(),
                        },
                        ImageRef {
                            file: "a1.png".into(),
                            media_type: "image/png".into(),
                        },
                    ],
                    waiting: true,
                },
                ChatMessage::Permission {
                    request: honeypot_core::RequestId::from("p1"),
                    tool: ToolUse::Command("cargo test".into()),
                    facts: permission_facts(
                        "Bash",
                        &serde_json::json!({ "command": "cargo test" }),
                        None
                    ),
                    decision: Some(true),
                    answered_at: Some(jiff::Timestamp::UNIX_EPOCH),
                },
                ChatMessage::Agent {
                    text: vec!["Tests pass.".into()],
                    tools: vec![],
                },
                ChatMessage::Error("quota".into()),
            ]
        );
    }

    #[test]
    fn tools_are_sorted_by_what_they_do() {
        let none = serde_json::Value::Null;
        assert!(matches!(tool_use("WebSearch", &none), ToolUse::Web(_)));
        assert!(matches!(tool_use("bash", &none), ToolUse::Command(_)));
        assert!(matches!(tool_use("Grep", &none), ToolUse::Read(_)));
        assert_eq!(
            tool_use("mcp__honeypot__ask", &none),
            ToolUse::Other {
                tool: "mcp__honeypot__ask".into(),
                detail: String::new()
            }
        );
        assert_eq!(
            tool_use_text(&ToolUse::Other {
                tool: "lint".into(),
                detail: "src".into()
            }),
            "lint · src"
        );
    }

    fn image(media_type: &str, size: usize) -> ImageAttachment {
        ImageAttachment {
            name: "x".into(),
            media_type: media_type.into(),
            bytes: vec![0; size],
        }
    }

    #[test]
    fn harness_choices_come_from_the_scheduler() {
        let usage = |name: &str| HarnessUsage {
            name: name.into(),
            used: 0,
            total: 1,
        };
        assert_eq!(chat_harnesses(&[]), ["claude", "codex"]);
        assert_eq!(
            chat_harnesses(&[usage("codex/work"), usage("codex/perso"), usage("claude")]),
            ["codex", "claude"]
        );
    }

    #[test]
    fn a_new_chat_falls_back_on_the_first_harness_without_a_chat_agent() {
        let harnesses = vec!["claude".to_owned(), "codex".to_owned()];
        // The `chat` agent decides.
        assert_eq!(
            new_chat(None, None, " ", true, &harnesses),
            NewChat::default()
        );
        // No `chat` agent: a harness is needed.
        assert_eq!(
            new_chat(None, None, "", false, &harnesses)
                .harness
                .as_deref(),
            Some("claude")
        );
        // A chosen agent brings its harness; a chosen harness and model win.
        assert_eq!(
            new_chat(Some("dev"), None, "", false, &harnesses),
            NewChat {
                agent: Some("dev".into()),
                ..NewChat::default()
            }
        );
        assert_eq!(
            new_chat(None, Some("codex"), " gpt-5 ", true, &harnesses),
            NewChat {
                agent: None,
                harness: Some("codex".into()),
                model: Some("gpt-5".into()),
            }
        );
    }

    #[test]
    fn a_chat_session_is_running_waiting_or_stopped() {
        let live = |busy| LiveSession {
            busy,
            accepts_images: true,
            queues_mid_turn: false,
        };
        assert_eq!(chat_state(None, true).0, "ui.chats.state_stopped");
        assert_eq!(
            chat_state(Some(&live(true)), true).0,
            "ui.chats.state_running"
        );
        assert_eq!(
            chat_state(Some(&live(false)), true).0,
            "ui.chats.state_idle"
        );
    }

    #[test]
    fn a_chat_that_never_ran_is_ready_not_stopped() {
        assert_eq!(chat_state(None, false).0, "ui.chats.state_ready");
    }

    fn file_call(seq: u64, tool: &str, path: &str, done: bool) -> TranscriptEntry {
        at(
            seq,
            TranscriptItem::ToolCall {
                call_id: None,
                tool: tool.into(),
                input: serde_json::json!({ "file_path": path }),
                output: done.then(|| serde_json::json!("ok")),
                is_error: false,
            },
        )
    }

    #[test]
    fn paths_are_shown_with_one_separator_style_and_the_user_home_as_tilde() {
        assert_eq!(
            display_path(r"C:\Users\me\HoneyPot/projects\demo", Some(r"c:\Users\me")),
            "~/HoneyPot/projects/demo"
        );
        assert_eq!(display_path(r"\\?\C:\data\demo\", None), "C:/data/demo");
        assert_eq!(display_path("/srv/demo", Some("/home/me")), "/srv/demo");
        assert_eq!(display_path("/home/me", Some("/home/me")), "~");
    }

    #[test]
    fn files_changed_by_a_chat_come_from_its_write_tool_calls() {
        let entries = [
            file_call(1, "Read", "C:/home/demo/plan-v1.md", true),
            file_call(2, "Write", r"C:\home\demo\notes/quotas.md", true),
            file_call(3, "Edit", "C:/home/demo/plan-v1.md", true),
            file_call(4, "Edit", "C:/home/demo/plan-v1.md", true),
            file_call(5, "Grep", "src", true),
        ];
        assert_eq!(
            chat_changed(&entries, "C:/home/demo"),
            vec![
                ("notes/quotas.md".to_owned(), FileChange::Created),
                ("plan-v1.md".to_owned(), FileChange::Modified),
            ]
        );
        assert!(chat_changed(&[], "C:/home/demo").is_empty());
    }

    #[test]
    fn a_file_being_written_shows_only_during_a_turn() {
        let entries = [file_call(1, "Write", r"C:\home\plan.md", false)];
        assert_eq!(
            chat_writing(&entries, true).as_deref(),
            Some("C:/home/plan.md")
        );
        assert_eq!(chat_writing(&entries, false), None);
        let done = [file_call(1, "Write", "plan.md", true)];
        assert_eq!(chat_writing(&done, true), None);
    }

    #[test]
    fn tool_chips_name_the_action_then_its_target() {
        let chip = |tool: &str, key: &str, v: &str| {
            tool_chip_text(&tool_use(tool, &serde_json::json!({ key: v })))
        };
        assert!(chip("Read", "file_path", "notes/a.md").ends_with(" · notes/a.md"));
        assert!(chip("Bash", "command", "ls").ends_with(" · ls"));
        assert!(chip("WebSearch", "query", "x").ends_with(" · x"));
    }

    #[test]
    fn every_permission_profile_has_lines() {
        for profile in [
            PermissionProfile::ReadOnly,
            PermissionProfile::ReadPlusTools,
            PermissionProfile::WriteWorktree,
            PermissionProfile::WriteHome,
        ] {
            assert!(!permission_lines(profile).is_empty());
        }
    }

    #[test]
    fn a_task_is_drafted_from_the_conversation() {
        let entries = [
            at(
                1,
                human(
                    "\n  Add a dark theme to the settings\nwith a switch",
                    0,
                    true,
                ),
            ),
            at(2, say("Done: tokens and a switch.\nTests pass.")),
            at(3, human("Also the kanban", 1, true)),
            at(4, say("")),
        ];
        let draft = task_draft(&entries);
        assert_eq!(draft.title, "Add a dark theme to the settings");
        assert_eq!(
            draft.description,
            "Add a dark theme to the settings\nwith a switch\n\nAlso the kanban\n\n> Done: tokens and a switch.\n> Tests pass."
        );
        assert_eq!(task_draft(&[]), TaskDraft::default());
        let long = "x".repeat(100);
        let title = task_draft(&[at(1, human(&long, 0, true))]).title;
        assert_eq!(title.chars().count(), DRAFT_TITLE_CHARS + 1);
        assert!(title.ends_with('…'));
    }

    #[test]
    fn images_follow_the_service_limits() {
        let mut images = Vec::new();
        assert_eq!(
            attach_image(&mut images, image("image/bmp", 3)),
            Err("ui.message.image_type")
        );
        assert_eq!(
            attach_image(&mut images, image("image/png", MAX_IMAGE_BYTES + 1)),
            Err("ui.message.image_too_large")
        );
        for _ in 0..MAX_IMAGES {
            assert_eq!(attach_image(&mut images, image("image/webp", 3)), Ok(()));
        }
        assert_eq!(
            attach_image(&mut images, image("image/png", 3)),
            Err("ui.message.too_many_images")
        );
        assert_eq!(images.len(), MAX_IMAGES);

        assert_eq!(image_media_type("Shot.JPEG"), Some("image/jpeg"));
        assert_eq!(image_media_type("notes.txt"), None);
        assert_eq!(image_media_type("no-extension"), None);
        assert_eq!(pasted_image_name(2, "image/jpeg"), "image-2.jpg");
        assert_eq!(pasted_image_name(1, "image/png"), "image-1.png");
        assert!(can_send("", &images));
        assert!(!can_send("  ", &[]));
    }

    #[test]
    fn the_hint_tells_how_the_agent_will_read_the_message() {
        let live = |busy, accepts_images, queues_mid_turn| LiveSession {
            busy,
            accepts_images,
            queues_mid_turn,
        };
        assert_eq!(
            message_hint(None, false, false),
            Some("ui.message.not_running")
        );
        assert_eq!(
            message_hint(None, true, false),
            None,
            "a chat starts on send"
        );
        assert_eq!(
            message_hint(Some(&live(false, false, false)), false, true),
            Some("ui.message.no_images")
        );
        assert_eq!(
            message_hint(Some(&live(true, true, true)), false, false),
            Some("ui.message.queued")
        );
        assert_eq!(
            message_hint(Some(&live(true, true, false)), true, true),
            None
        );
    }

    fn permission_body() -> DecisionBody {
        DecisionBody::Permission {
            agent: "dev".into(),
            command: "Bash: ls".into(),
            reason: String::new(),
            tool: "Bash".into(),
            input: serde_json::json!({ "command": "ls" }),
        }
    }

    #[test]
    fn choices_follow_the_card_order_and_answers_are_primary() {
        use crate::components::BtnKind;
        assert_eq!(
            decision_choices(&permission_body()),
            [
                Choice::AllowOnce,
                Choice::AllowProject,
                Choice::AllowAgent,
                Choice::Deny
            ]
        );
        let failure = DecisionBody::StepFailure {
            agent: None,
            error: "boom".into(),
        };
        assert_eq!(decision_choices(&failure)[0], Choice::FixIt);
        let question = DecisionBody::Question {
            text: "?".into(),
            options: vec!["a".into(), "b".into()],
        };
        assert_eq!(
            decision_choices(&question),
            [Choice::Option(0), Choice::Option(1), Choice::PauseTask]
        );
        assert_eq!(choice_for_digit(&question, 2), Some(Choice::Option(1)));
        assert_eq!(choice_for_digit(&question, 4), None);
        assert_eq!(choice_for_digit(&question, 0), None);
        // No answer is amber: the accent only marks "your turn".
        for choice in [
            Choice::AllowOnce,
            Choice::ApprovePlan,
            Choice::FixIt,
            Choice::OpenReview,
            Choice::AcceptProposal,
        ] {
            assert_eq!(choice_style(choice), BtnKind::Primary);
        }
        assert_eq!(choice_style(Choice::Retry), BtnKind::Secondary);
        assert_eq!(choice_style(Choice::Deny), BtnKind::Danger);
        assert_eq!(choice_digit(0), Some(1));
        assert_eq!(choice_digit(9), None);
    }

    #[test]
    fn the_selection_moves_to_the_next_decision() {
        let ids: Vec<honeypot_core::RequestId> = ["a", "b", "c"].map(Into::into).to_vec();
        assert_eq!(next_selection(&ids, &"a".into()), Some("b".into()));
        assert_eq!(next_selection(&ids, &"c".into()), Some("b".into()));
        assert_eq!(next_selection(&ids[..1], &"a".into()), None);
        assert_eq!(next_selection(&ids, &"z".into()), None);
    }

    #[test]
    fn permission_facts_say_what_and_where() {
        let facts = permission_facts(
            "Bash",
            &serde_json::json!({ "command": " npm test " }),
            Some("C:/work/tree"),
        );
        assert_eq!(facts.categories, [PermissionCategory::RunCommands]);
        assert_eq!(facts.target.as_deref(), Some("npm test"));
        assert_eq!(facts.workdir.as_deref(), Some("C:/work/tree"));
        assert!(!facts.irreversible && !facts.outside);
        assert_eq!(facts.rules, ["run_commands: [\"npm test\"]"]);

        let push = permission_facts(
            "Bash",
            &serde_json::json!({ "command": "git -C x push origin && rm -rf dist" }),
            None,
        );
        assert_eq!(
            push.categories,
            [
                PermissionCategory::RunCommands,
                PermissionCategory::GitPush,
                PermissionCategory::DeleteFiles
            ]
        );
        assert!(push.irreversible);

        let argv = permission_facts(
            "shell",
            &serde_json::json!({ "command": ["bash", "-lc", "git push"] }),
            None,
        );
        assert_eq!(argv.target.as_deref(), Some("git push"));
        assert!(argv.categories.contains(&PermissionCategory::GitPush));

        let inside = permission_facts(
            "Edit",
            &serde_json::json!({ "file_path": "C:\\work\\tree\\src\\a.rs" }),
            Some("C:/work/tree"),
        );
        assert!(!inside.outside);
        let outside = permission_facts(
            "Write",
            &serde_json::json!({ "file_path": "C:/Users/me/.ssh/config" }),
            Some("C:/work/tree"),
        );
        assert!(outside.outside);
        assert!(
            permission_facts("Edit", &serde_json::json!({ "file_path": "../x" }), None).outside
        );

        let web = permission_facts(
            "WebFetch",
            &serde_json::json!({ "url": "https://example.org" }),
            None,
        );
        assert_eq!(web.categories, [PermissionCategory::Network]);
        assert_eq!(web.rules, ["network: [\"https://example.org\"]"]);

        let unknown = permission_facts("mystery", &serde_json::json!({}), None);
        assert!(unknown.categories.is_empty());
        assert_eq!(unknown.rules, ["tools: [mystery]"]);
    }

    /// The desktop sorts a request the same way as the engine, so the rule it shows is the one
    /// "Always" saves.
    #[test]
    fn permission_facts_match_the_engine() {
        use honeypot_engine::permissions::{categorize, learned_rules};
        let cases = [
            ("Bash", serde_json::json!({ "command": "npm test" })),
            (
                "Bash",
                serde_json::json!({ "command": "git push origin main" }),
            ),
            ("Bash", serde_json::json!({ "command": "rm -rf target" })),
            ("Bash", serde_json::json!({ "command": "git rm a.txt" })),
            (
                "shell",
                serde_json::json!({ "command": ["bash", "-c", "ls -la"] }),
            ),
            (
                "shell",
                serde_json::json!({ "command": ["cargo", "build"] }),
            ),
            ("Edit", serde_json::json!({ "file_path": "src/a.rs" })),
            ("WebSearch", serde_json::json!({ "query": "gpui" })),
            ("WebFetch", serde_json::json!({})),
            ("mystery", serde_json::json!({})),
        ];
        for (tool, input) in cases {
            let ours = permission_facts(tool, &input, None);
            let engine = categorize(tool, &input);
            let names: Vec<&str> = engine.iter().map(|t| t.category.name()).collect();
            let mine: Vec<&str> = ours.categories.iter().map(|c| c.name()).collect();
            assert_eq!(mine, names, "{tool} {input}");
            assert_eq!(
                ours.target,
                engine.first().and_then(|t| t.subject.clone()),
                "{tool} {input}"
            );
            assert_eq!(
                learned_rules(tool, &input).len(),
                ours.categories.len(),
                "{tool} {input}"
            );
        }
    }

    #[test]
    fn the_review_leads_with_what_the_reviewer_asks() {
        use crate::components::BtnKind;
        assert_eq!(
            review_buttons(true),
            [
                (ReviewButton::RequestChanges, BtnKind::Primary),
                (ReviewButton::ApproveAnyway, BtnKind::Secondary)
            ]
        );
        assert_eq!(
            review_buttons(false)[0],
            (ReviewButton::Approve, BtnKind::Primary)
        );
        assert_eq!(
            changes_message(&["Use UTC".into(), "  ".into(), " Add a test ".into()]),
            "- Use UTC\n- Add a test"
        );
    }

    #[test]
    fn a_permission_finds_its_file_in_the_diff() {
        let file = |path: &str| DiffFile {
            path: path.into(),
            added: 1,
            removed: 0,
            lines: vec![],
        };
        let diff = DiffData {
            files: vec![file("src/a.rs"), file("src/dates.ts")],
        };
        assert_eq!(
            diff_file_for(&diff, "C:\\work\\tree\\src\\dates.ts").map(|f| f.path.as_str()),
            Some("src/dates.ts")
        );
        assert_eq!(
            diff_file_for(&diff, "src/a.rs").map(|f| f.path.as_str()),
            Some("src/a.rs")
        );
        assert!(diff_file_for(&diff, "other/b.rs").is_none());
        assert!(diff_file_for(&diff, "").is_none());
    }

    #[test]
    fn clock_time_is_hours_and_minutes() {
        let text = clock_time(jiff::Timestamp::UNIX_EPOCH);
        assert_eq!(text.len(), 5);
        assert_eq!(&text[2..3], ":");
    }

    // ------------------------------------------------------------ calm task screen

    fn fact_entry(step: &str, agent: &str, kind: LogKind, fact: LogFact) -> LogEntry {
        LogEntry {
            time: "14:00".into(),
            kind,
            text: String::new(),
            step: Some(step.into()),
            agent: (!agent.is_empty()).then(|| agent.to_owned()),
            fact,
        }
    }

    fn calm_step(id: &str, state: StepState) -> StepView {
        StepView {
            id: id.into(),
            kind: StepKind::Agent,
            state,
            detail: String::new(),
            started_at: None,
            ended_at: None,
        }
    }

    fn calm_exec(status: ExecutionStatus) -> ExecutionView {
        ExecutionView {
            id: "e".into(),
            task: "t".into(),
            orchestration: "o".into(),
            status,
            mode: WorkMode::Worktree,
            branch: None,
            repos: vec![],
            minutes: 0,
            steps: vec![],
            current_step: 0,
            lanes: vec![],
            checkpoints: vec![],
            artifacts: vec![],
            next_decision: None,
            diff_stats: DiffStats::default(),
            reason: None,
            workdirs: vec![],
            status_minutes: None,
            step_agents: Default::default(),
            queue: vec![],
        }
    }

    #[test]
    fn test_counts_read_cargo_pytest_and_jest() {
        assert_eq!(
            test_counts("test result: ok. 11 passed; 0 failed; 0 ignored"),
            Some((11, 0))
        );
        // Two cargo test binaries add up.
        assert_eq!(
            test_counts(
                "test result: ok. 3 passed; 0 failed\ntest result: FAILED. 4 passed; 2 failed"
            ),
            Some((7, 2))
        );
        assert_eq!(
            test_counts("===== 11 passed, 1 failed in 0.42s ====="),
            Some((11, 1))
        );
        assert_eq!(
            test_counts("Tests:       1 failed, 11 passed, 12 total"),
            Some((11, 1))
        );
        assert_eq!(test_counts("Compiling honeypot v0.1.0"), None);
        assert_eq!(test_counts("the build passed review"), None);
    }

    #[test]
    fn activity_groups_facts_by_step_newest_step_first() {
        let steps = [
            calm_step("spec", StepState::Succeeded),
            calm_step("build", StepState::Running),
        ];
        let entries = vec![
            fact_entry("spec", "a", LogKind::Read, LogFact::None),
            fact_entry("spec", "", LogKind::Event, LogFact::StepSucceeded),
            fact_entry(
                "build",
                "dev",
                LogKind::Write,
                LogFact::Wrote("x.rs".into()),
            ),
            fact_entry(
                "build",
                "dev",
                LogKind::Write,
                LogFact::Wrote("x.rs".into()),
            ),
            fact_entry(
                "build",
                "dev",
                LogKind::Write,
                LogFact::Wrote("y.rs".into()),
            ),
            fact_entry(
                "build",
                "dev",
                LogKind::Command,
                LogFact::Ran("cargo test".into()),
            ),
            fact_entry(
                "build",
                "dev",
                LogKind::Command,
                LogFact::Tests {
                    passed: 3,
                    failed: 1,
                },
            ),
            fact_entry("build", "dev", LogKind::Command, LogFact::Error),
        ];
        let summary = activity_summary(&entries, &steps);
        let names: Vec<&str> = summary.iter().map(|s| s.step.as_str()).collect();
        assert_eq!(names, ["build", "spec"]);
        assert_eq!(summary[0].state, Some(StepState::Running));
        assert_eq!(summary[1].facts, [ActivityFact::StepSucceeded]);
        let build = &summary[0].facts;
        // Problems first, then the work; files are counted once.
        assert_eq!(
            build[0],
            ActivityFact::Tests {
                passed: 3,
                failed: 1
            }
        );
        assert!(build[0].is_problem());
        assert!(build.contains(&ActivityFact::Errors { n: 1 }));
        assert!(build.contains(&ActivityFact::Wrote {
            agent: "dev".into(),
            files: 2
        }));
        assert!(build.contains(&ActivityFact::Ran {
            agent: "dev".into(),
            n: 1
        }));
    }

    #[test]
    fn activity_keeps_at_most_ten_facts_per_step() {
        let steps = [calm_step("build", StepState::Running)];
        let entries: Vec<LogEntry> = (0..30)
            .map(|i| {
                fact_entry(
                    "build",
                    &format!("agent-{i}"),
                    LogKind::Write,
                    LogFact::Wrote("x.rs".into()),
                )
            })
            .collect();
        let summary = activity_summary(&entries, &steps);
        assert_eq!(summary[0].facts.len(), ACTIVITY_MAX_FACTS);
        // A step with only reads says nothing: it is left out.
        let reads = vec![fact_entry("build", "a", LogKind::Read, LogFact::None)];
        assert!(activity_summary(&reads, &steps).is_empty());
    }

    #[test]
    fn activity_facts_read_in_english() {
        honeypot_i18n::set_locale("en");
        let wrote = ActivityFact::Wrote {
            agent: "dev-1".into(),
            files: 3,
        };
        assert_eq!(wrote.text(), "dev-1 changed 3 files");
        assert_eq!(
            ActivityFact::Tests {
                passed: 11,
                failed: 0
            }
            .text(),
            "Tests green: 11 passed"
        );
        assert_eq!(ActivityFact::Errors { n: 1 }.text(), "1 error");
    }

    #[test]
    fn log_filter_hides_reads_and_picks_kinds_and_text() {
        let line = |kind, agent: &str, text: &str, fact| LogEntry {
            kind,
            agent: Some(agent.into()),
            text: text.into(),
            fact,
            ..Default::default()
        };
        let entries = vec![
            line(LogKind::Read, "dev-1", "src/a.rs", LogFact::None),
            line(
                LogKind::Write,
                "dev-1",
                "src/a.rs  +1",
                LogFact::Wrote("src/a.rs".into()),
            ),
            line(
                LogKind::Command,
                "dev-2",
                "cargo test",
                LogFact::Ran("cargo test".into()),
            ),
            line(LogKind::Command, "dev-2", "error: boom", LogFact::Error),
            line(LogKind::Mcp, "supervisor", "list_artifacts", LogFact::None),
        ];
        let mut filter = LogFilter::default();
        // Reads hidden by default, everything else shown.
        assert_eq!(filter_log(&entries, &filter), [1, 2, 3, 4]);
        filter.show_reads = true;
        assert_eq!(filter_log(&entries, &filter), [0, 1, 2, 3, 4]);
        filter.show_reads = false;
        filter.errors = true;
        assert_eq!(filter_log(&entries, &filter), [3]);
        filter.writes = true;
        assert_eq!(filter_log(&entries, &filter), [1, 3]);
        let filter = LogFilter {
            search: "  DEV-2 ".into(),
            ..Default::default()
        };
        assert_eq!(filter_log(&entries, &filter), [2, 3]);
        let filter = LogFilter {
            search: "a.rs".into(),
            ..Default::default()
        };
        assert_eq!(filter_log(&entries, &filter), [1]);
    }

    #[test]
    fn log_rows_carry_the_agent_column() {
        let entry = LogEntry {
            time: "14:03".into(),
            kind: LogKind::Command,
            text: "cargo test".into(),
            agent: Some("dev-2".into()),
            fact: LogFact::Error,
            ..Default::default()
        };
        let row = log_row(&entry);
        assert_eq!(&row.text[row.agent.clone()], "dev-2");
        assert_eq!(row.kind_color, theme::DANGER);
        assert!(row.text.ends_with(" cargo test"));
        let without = log_row(&LogEntry::default());
        assert!(without.agent.is_empty());
    }

    #[test]
    fn idle_reason_says_why_no_agent_works() {
        honeypot_i18n::set_locale("en");
        assert_eq!(idle_reason(&calm_exec(ExecutionStatus::Running), 0), None);
        assert_eq!(idle_reason(&calm_exec(ExecutionStatus::Succeeded), 0), None);
        assert_eq!(
            idle_reason(&calm_exec(ExecutionStatus::Running), 2),
            Some(tr("ui.calm.idle.decision").to_string())
        );
        assert_eq!(
            idle_reason(&calm_exec(ExecutionStatus::Paused), 0),
            Some(tr("ui.calm.idle.paused").to_string())
        );
        assert_eq!(
            idle_reason(&calm_exec(ExecutionStatus::Interrupted), 0),
            Some(tr("ui.calm.idle.interrupted").to_string())
        );
    }

    #[test]
    fn rewind_counts_the_steps_and_files_it_undoes() {
        let mut started = calm_step("build", StepState::Succeeded);
        started.started_at = Some(jiff::Timestamp::UNIX_EPOCH);
        let steps = [
            calm_step("spec", StepState::Succeeded),
            started,
            calm_step("review", StepState::Running),
            calm_step("ship", StepState::Queued),
        ];
        let entries = vec![
            fact_entry(
                "spec",
                "a",
                LogKind::Write,
                LogFact::Wrote("plan.md".into()),
            ),
            fact_entry("build", "a", LogKind::Write, LogFact::Wrote("x.rs".into())),
            fact_entry("build", "b", LogKind::Write, LogFact::Wrote("x.rs".into())),
            fact_entry("review", "a", LogKind::Write, LogFact::Wrote("y.rs".into())),
        ];
        let before_build = CheckpointLabel::BeforeStep("build".into());
        assert_eq!(
            rewind_cost(&before_build, &steps, &entries),
            (Some(2), Some(2))
        );
        let after_spec = CheckpointLabel::AfterStep("spec".into());
        assert_eq!(
            rewind_cost(&after_spec, &steps, &entries),
            (Some(2), Some(2))
        );
        // Without steps on the log lines, the files cannot be known.
        let bare: Vec<LogEntry> = entries
            .iter()
            .cloned()
            .map(|e| LogEntry { step: None, ..e })
            .collect();
        assert_eq!(rewind_cost(&before_build, &steps, &bare), (Some(2), None));
        assert_eq!(
            rewind_cost(&CheckpointLabel::TestsGreen, &steps, &entries),
            (None, None)
        );
    }

    #[test]
    fn rewind_text_leaves_out_what_is_unknown() {
        honeypot_i18n::set_locale("en");
        assert_eq!(
            rewind_text(Some(3), Some(7)),
            "Go back here · undoes 3 steps, 7 files"
        );
        assert_eq!(rewind_text(Some(1), None), "Go back here · undoes 1 step");
        assert_eq!(rewind_text(None, None), "Go back here");
        assert_eq!(rewind_text(Some(0), Some(0)), "Go back here");
        assert_eq!(rewind_undoes(None, Some(1)).as_deref(), Some("1 file"));
    }

    #[test]
    fn resume_all_takes_the_stopped_executions() {
        let mut paused = card("a", Some(ExecutionStatus::Paused));
        paused.activity.execution = Some("e-a".into());
        let mut running = card("b", Some(ExecutionStatus::Running));
        running.activity.execution = Some("e-b".into());
        let mut quota = card("c", Some(ExecutionStatus::PausedQuota));
        quota.activity.execution = Some("e-c".into());
        let failed = card("d", Some(ExecutionStatus::Failed));
        let ids = resumable(&[&paused, &running, &quota, &failed]);
        assert_eq!(
            ids,
            [
                honeypot_core::ExecutionId::from("e-a"),
                honeypot_core::ExecutionId::from("e-c")
            ]
        );
    }
}
