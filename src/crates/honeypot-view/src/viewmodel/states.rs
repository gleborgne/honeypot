//! The state of a task or an execution: its family, label, colors and tags.

use honeypot_core::ExecutionStatus;

use crate::palette as theme;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TagKind {
    Wait,
    Info,
    Ok,
    Run,
    Bad,
}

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
    pub fn color(self) -> theme::Color {
        match self {
            Self::Runs => theme::RUNNING,
            Self::YourTurn => theme::ACCENT,
            Self::Done => theme::SUCCESS,
            Self::Waiting => theme::TEXT_SUBTLE,
            Self::Problem => theme::DANGER,
        }
    }

    /// `(background, text)` tokens of a chip of the family.
    pub fn chip(self) -> (theme::Color, theme::Color) {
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
pub fn status_colors(status: ExecutionStatus) -> (theme::Color, theme::Color, theme::Color) {
    let family = TaskState::of_status(Some(status), false).family();
    let (bg, fg) = family.chip();
    (bg, fg, family.color())
}

#[cfg(test)]
mod tests;
