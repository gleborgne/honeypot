//! Pure mapping from client data to display rows. No GPUI types here (except none at all), so
//! everything in this module is unit-tested. Screens only lay the results out.

use std::ops::Range;

use honeypot_core::{ExecutionStatus, StepState};

use crate::palette as theme;
use crate::style::AppIcon;
pub use honeypot_client::facts::*;
use honeypot_client::*;
use honeypot_i18n::{tr, trf, trn};

// ---------------------------------------------------------------- time

/// "now", "5 min ago", "3 h ago", "2 d ago".
pub fn format_age(minutes: u32) -> String {
    match minutes {
        0 => tr("ui.time.now"),
        1..=59 => trn("ui.time.minutes_ago", minutes),
        60..=1439 => trn("ui.time.hours_ago", minutes / 60),
        _ => trn("ui.time.days_ago", minutes / 1440),
    }
}

/// Seconds from `from` to `now` (0 when `from` is in the future: clocks drift).
pub fn seconds_since(from: jiff::Timestamp, now: jiff::Timestamp) -> u64 {
    u64::try_from(now.as_second() - from.as_second()).unwrap_or(0)
}

/// Like [`format_age`], to the second under a minute: "just now", "12 s ago", "5 min ago".
pub fn format_age_seconds(seconds: u64) -> String {
    match seconds {
        0..=4 => tr("ui.time.now"),
        5..=59 => trn("ui.time.seconds_ago", seconds as u32),
        _ => format_age((seconds / 60).min(u32::MAX as u64) as u32),
    }
}

/// Like [`format_duration`], to the second under a minute: "40 s", "12 min", "3 h".
pub fn format_span(seconds: u64) -> String {
    if seconds < 60 {
        trn("ui.duration.seconds", seconds as u32)
    } else {
        format_duration((seconds / 60).min(u32::MAX as u64) as u32)
    }
}

// ---------------------------------------------------------------- tasks

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TagKind {
    Wait,
    Info,
    Ok,
    Run,
    Bad,
}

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
/// (a queued execution waits for a slot).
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
            Self::Answer | Self::Review => StateFamily::YourTurn,
            Self::Done => StateFamily::Done,
            Self::Todo | Self::WaitingSlot | Self::Paused | Self::PausedQuota | Self::Cancelled => {
                StateFamily::Waiting
            }
            Self::Failed | Self::Interrupted => StateFamily::Problem,
        }
    }
}

// ---------------------------------------------------------------- stall alerts and dates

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
            "review" => tr("ui.step.gate.review"),
            "question" => tr("ui.step.gate.question"),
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
        LaneStatus::Writing => (tr("ui.lane.writing"), theme::WRITE),
        LaneStatus::RunningTests => (tr("ui.lane.running_tests"), theme::TEXT),
        LaneStatus::Finished => (tr("ui.lane.finished"), theme::SUCCESS),
        LaneStatus::Reading => (tr("ui.lane.reading"), theme::TEXT_SUBTLE),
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
        CheckpointLabel::TestsGreen => tr("ui.checkpoint.tests_green"),
    }
}

pub fn producer_label(producer: &Producer) -> String {
    match producer {
        Producer::You => tr("ui.artifact.by_you"),
        Producer::Agent(name) => name.clone(),
        Producer::Engine => tr("ui.artifact.by_engine"),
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

// ---------------------------------------------------------------- decisions

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DecisionKind {
    Permission,
    Question,
    Plan,
    Diff,
    Failure,
    Proposal,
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
            Self::Stuck => "ui.inbox.kind.stuck",
        }
    }
}

// ------------------------------------------------------- answer choices

/// One answer the human can give to a decision, in the order the card shows them.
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
    DismissProposal,
    /// Dismiss a stall alert until the situation changes.
    DismissAlert,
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
        DecisionBody::TaskProposal { .. } => vec![Choice::DismissProposal],
        DecisionBody::StuckAlert { .. } => vec![Choice::DismissAlert],
    }
}

/// How the button of a choice looks. The answer that moves the work on is Primary (dark), never
/// the amber accent: amber only marks what waits for the human.
pub fn choice_style(choice: Choice) -> crate::style::BtnKind {
    use crate::style::BtnKind;
    match choice {
        Choice::AllowOnce | Choice::ApprovePlan | Choice::OpenReview | Choice::FixIt => {
            BtnKind::Primary
        }
        Choice::Deny | Choice::Abort => BtnKind::Danger,
        Choice::PauseTask | Choice::DismissProposal | Choice::DismissAlert => BtnKind::Ghost,
        _ => BtnKind::Secondary,
    }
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
/// sorting as the engine (`honeypot_permissions::categorize`).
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
pub fn review_buttons(changes_requested: bool) -> [(ReviewButton, crate::style::BtnKind); 2] {
    use crate::style::BtnKind;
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
        Proof::ToVerify => tr("ui.review.proof.to_verify"),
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
        0..=59 => trn("ui.lifecycle.duration.minutes", minutes),
        60..=1439 => trn("ui.lifecycle.duration.hours", minutes / 60),
        _ => trn("ui.lifecycle.duration.days", minutes / 1440),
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
        return tr("ui.lifecycle.meta.no_change");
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
            ActivityFact::Tests { passed, failed: 0 } => trn("ui.activity.tests_ok", passed),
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
            ActivityFact::Question => tr("ui.activity.question"),
            ActivityFact::Review => tr("ui.activity.review"),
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
            ActivityFact::Checkpoint => tr("ui.activity.checkpoint"),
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
            ActivityFact::StepSucceeded => tr("ui.activity.step_succeeded"),
            ActivityFact::StepFailed => tr("ui.activity.step_failed"),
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
            Some(tr("ui.calm.idle.decision"))
        }
        _ if decisions > 0 => Some(tr("ui.calm.idle.decision")),
        ExecutionStatus::Paused | ExecutionStatus::PausedQuota => Some(tr("ui.calm.idle.paused")),
        ExecutionStatus::Interrupted => Some(tr("ui.calm.idle.interrupted")),
        ExecutionStatus::Queued => Some(tr("ui.calm.idle.queued")),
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
        None => tr("ui.calm.rewind.here"),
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
mod tests;
