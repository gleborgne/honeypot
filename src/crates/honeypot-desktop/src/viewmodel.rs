//! Pure mapping from client data to display rows. No GPUI types here (except none at all), so
//! everything in this module is unit-tested. Screens only lay the results out.

use std::ops::Range;

use honeypot_core::{ExecutionStatus, KanbanColumn, StepState, TaskId};

use crate::client::*;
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

/// Dot color of a column (token).
pub fn column_color(column: KanbanColumn) -> u32 {
    match column {
        KanbanColumn::Todo | KanbanColumn::PausedQuota | KanbanColumn::Interrupted => {
            theme::TEXT_SUBTLE
        }
        KanbanColumn::InProgress => theme::RUNNING,
        KanbanColumn::WaitingAnswer => theme::ACCENT,
        KanbanColumn::ToReview => theme::LINK,
        KanbanColumn::Done => theme::SUCCESS,
        KanbanColumn::Failed | KanbanColumn::Cancelled => theme::DANGER,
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
    let running = card.status == Some(ExecutionStatus::Running);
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
            trf("ui.kanban.badge.scheduled", &[("when", when.clone())]).to_string(),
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
    InProgress,
    WaitingForYou,
    Todo,
    Other,
}

impl TaskGroup {
    pub fn title_key(self) -> &'static str {
        match self {
            Self::InProgress => "ui.tasks.group.in_progress",
            Self::WaitingForYou => "ui.tasks.group.waiting",
            Self::Todo => "ui.tasks.group.todo",
            Self::Other => "ui.tasks.group.other",
        }
    }
}

pub fn task_group(card: &TaskCard) -> TaskGroup {
    match column_of(card) {
        KanbanColumn::InProgress => TaskGroup::InProgress,
        KanbanColumn::WaitingAnswer | KanbanColumn::ToReview => TaskGroup::WaitingForYou,
        KanbanColumn::Todo => TaskGroup::Todo,
        _ => TaskGroup::Other,
    }
}

pub fn group_tasks(tasks: &[TaskCard], project: Option<&str>) -> Vec<(TaskGroup, Vec<TaskCard>)> {
    [
        TaskGroup::InProgress,
        TaskGroup::WaitingForYou,
        TaskGroup::Todo,
        TaskGroup::Other,
    ]
    .into_iter()
    .map(|group| {
        let cards = tasks
            .iter()
            .filter(|t| project.is_none_or(|p| t.project.as_str() == p) && task_group(t) == group)
            .cloned()
            .collect::<Vec<_>>();
        (group, cards)
    })
    .filter(|(_, cards)| !cards.is_empty())
    .collect()
}

/// Dot of a task in a list: `Some(color)` = filled, `None` = ring ("to do").
pub fn task_dot(card: &TaskCard) -> Option<u32> {
    match column_of(card) {
        KanbanColumn::Todo => None,
        column => Some(match column {
            KanbanColumn::InProgress => theme::SUCCESS,
            other => column_color(other),
        }),
    }
}

/// Second line of a task in a list.
pub fn task_meta(card: &TaskCard) -> String {
    if let Some(title) = &card.depends_on_title {
        return trf("ui.tasks.meta.depends_on", &[("title", title.clone())]).to_string();
    }
    if let Some(Badge::Scheduled(when)) = card
        .badges
        .iter()
        .find(|b| matches!(b, Badge::Scheduled(_)))
    {
        return trf("ui.tasks.meta.scheduled", &[("when", when.clone())]).to_string();
    }
    match (&card.current_step, card.minutes) {
        (Some(step), Some(min)) => format!("{step} · {}", trn("ui.kanban.badge.minutes", min)),
        (Some(step), None) => step.clone(),
        _ => card.orchestration.clone(),
    }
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

/// "supervised · 3 agents": the kind, then the technical detail.
pub fn step_meta(step: &StepView) -> String {
    if step.detail.is_empty() {
        tr(step_kind_key(step.kind)).to_string()
    } else {
        format!("{} · {}", tr(step_kind_key(step.kind)), step.detail)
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

pub fn block_color(kind: BlockKind) -> u32 {
    match kind {
        BlockKind::Read => theme::READ,
        BlockKind::Write => theme::RUNNING,
        BlockKind::Command => theme::TEXT,
        BlockKind::Mcp => theme::ACCENT,
        BlockKind::Idle => theme::BG,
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
    match status {
        ExecutionStatus::Queued
        | ExecutionStatus::PausedQuota
        | ExecutionStatus::Paused
        | ExecutionStatus::Interrupted => (
            theme::SURFACE_MUTED,
            theme::TEXT_STRONG_MUTED,
            theme::TEXT_SUBTLE,
        ),
        ExecutionStatus::Running | ExecutionStatus::Succeeded => {
            (theme::SUCCESS_BG, theme::SUCCESS_TEXT, theme::SUCCESS)
        }
        ExecutionStatus::WaitingAnswer | ExecutionStatus::WaitingReview => (
            theme::SURFACE_MUTED,
            theme::ACCENT_TEXT_ON_SOFT,
            theme::ACCENT,
        ),
        ExecutionStatus::Failed | ExecutionStatus::Cancelled => {
            (theme::DANGER_BG, theme::DANGER, theme::DANGER)
        }
    }
}

// ---------------------------------------------------------------- inbox

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DecisionGroup {
    BlocksAgent,
    Validation,
}

impl DecisionGroup {
    pub fn title_key(self) -> &'static str {
        match self {
            Self::BlocksAgent => "ui.inbox.group.blocks_agent",
            Self::Validation => "ui.inbox.group.validations",
        }
    }
}

pub fn decision_group(decision: &Decision) -> DecisionGroup {
    match decision.body {
        DecisionBody::Permission { .. }
        | DecisionBody::Question { .. }
        | DecisionBody::StepFailure { .. } => DecisionGroup::BlocksAgent,
        DecisionBody::PlanReview { .. } | DecisionBody::DiffReview { .. } => {
            DecisionGroup::Validation
        }
    }
}

/// Blocked agents come first; inside a group the oldest... the most recent request first, as in
/// the mockup (the service already sorts, this only groups).
pub fn group_decisions(inbox: &[Decision]) -> Vec<(DecisionGroup, Vec<Decision>)> {
    [DecisionGroup::BlocksAgent, DecisionGroup::Validation]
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
}

pub fn decision_kind(decision: &Decision) -> DecisionKind {
    match decision.body {
        DecisionBody::Permission { .. } => DecisionKind::Permission,
        DecisionBody::Question { .. } => DecisionKind::Question,
        DecisionBody::PlanReview { .. } => DecisionKind::Plan,
        DecisionBody::DiffReview { .. } => DecisionKind::Diff,
        DecisionBody::StepFailure { .. } => DecisionKind::Failure,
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
        }
    }
    pub fn letter(self) -> &'static str {
        match self {
            Self::Permission => "P",
            Self::Question => "?",
            Self::Plan => "V",
            Self::Diff => "R",
            Self::Failure => "!",
        }
    }
}

/// Message that tells the user what the header counter says.
pub fn header_running_text(counters: &Counters) -> String {
    trn("ui.header.running", counters.running).to_string()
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
}

pub fn log_row(entry: &LogEntry) -> LogRow {
    let label = tr(log_kind_key(entry.kind)).to_string();
    let padded = format!("{label:<KIND_WIDTH$}");
    let time = 0..entry.time.len();
    let kind_start = entry.time.len() + 2;
    let text = format!("{}  {}{}", entry.time, padded, entry.text);
    LogRow {
        text,
        time,
        kind: kind_start..kind_start + label.len(),
        kind_color: log_kind_color(entry.kind),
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
        Proof::ToVerify => tr("ui.review.proof.to_verify").to_string(),
    }
}

// ---------------------------------------------------------------- settings, chats

pub fn permission_profile_key(profile: PermissionProfile) -> &'static str {
    match profile {
        PermissionProfile::ReadOnly => "ui.settings.perm.read_only",
        PermissionProfile::ReadPlusTools => "ui.settings.perm.read_plus_tools",
        PermissionProfile::WriteWorktree => "ui.settings.perm.write_worktree",
        PermissionProfile::WriteHome => "ui.settings.perm.write_home",
    }
}

pub fn scope_key(scope: Scope) -> &'static str {
    match scope {
        Scope::Global => "ui.scope.global",
        Scope::Project => "ui.scope.project",
    }
}

pub fn tool_use_text(tool: &ToolUse) -> String {
    match tool {
        ToolUse::Read(what) => trf("ui.chats.tool.read", &[("what", what.clone())]).to_string(),
        ToolUse::Command(what) => {
            trf("ui.chats.tool.command", &[("what", what.clone())]).to_string()
        }
        ToolUse::Web(what) => trf("ui.chats.tool.web", &[("what", what.clone())]).to_string(),
    }
}

/// Kind marker of an orchestration step: `(letter, background, foreground)` tokens.
pub fn orch_step_marker(kind: StepKind) -> (&'static str, u32, u32) {
    match kind {
        StepKind::Agent => ("A", theme::RUNNING, theme::SURFACE),
        StepKind::Supervised => ("S", theme::RUNNING, theme::SURFACE),
        StepKind::HumanGate => ("H", theme::ACCENT, theme::TEXT),
        StepKind::Action => ("M", theme::TEXT, theme::SURFACE),
        StepKind::Loop => ("↻", theme::LINK, theme::SURFACE),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use honeypot_core::ProjectId;

    fn card(id: &str, status: Option<ExecutionStatus>) -> TaskCard {
        TaskCard {
            id: TaskId::from(id),
            project: ProjectId::from("honeypot"),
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
        }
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
        let groups: Vec<TaskGroup> = group_tasks(&tasks, None)
            .into_iter()
            .map(|(g, _)| g)
            .collect();
        assert_eq!(
            groups,
            [
                TaskGroup::InProgress,
                TaskGroup::WaitingForYou,
                TaskGroup::Todo,
                TaskGroup::Other
            ]
        );
    }

    #[test]
    fn decisions_are_grouped_blocking_first() {
        let decision = |body| Decision {
            id: "r".into(),
            execution: "e".into(),
            task: "t".into(),
            task_title: "T".into(),
            project: "p".into(),
            step: "s".into(),
            minutes_ago: 1,
            body,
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
        ];
        let groups = group_decisions(&inbox);
        assert_eq!(groups[0].0, DecisionGroup::BlocksAgent);
        assert_eq!(groups[0].1.len(), 2);
        assert_eq!(groups[1].0, DecisionGroup::Validation);
    }

    #[test]
    fn log_rows_carry_the_ranges_to_color() {
        let entry = LogEntry {
            time: "14:03".into(),
            kind: LogKind::Write,
            text: "src/a.rs  +4 −1".into(),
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
}
