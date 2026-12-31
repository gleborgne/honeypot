//! Pure mapping from client data to display rows. No GPUI types here (except none at all), so
//! everything in this module is unit-tested. Screens only lay the results out.

mod activity;
mod chats;
mod checkpoints;
mod circles;
mod composer;
mod decisions;
mod diff;
mod lanes;
mod lifecycle;
mod log;
mod permissions;
mod quick_review;
mod review;
mod slash;
mod states;
mod steps;
mod time;

pub use activity::{ACTIVITY_MAX_FACTS, ActivityFact, ActivityStep, activity_summary};
pub use chats::{
    CHAT_AGENT, ChatMessage, ImageRef, TaskDraft, chat_harnesses, chat_messages, chat_state,
    new_chat, task_draft, tool_chip_text, tool_use_text,
};
pub use checkpoints::{checkpoint_label, rewind_cost, rewind_text, rewind_undoes};
pub use circles::{Attempt, attempts, circles_reason, circles_reason_with, circles_sentence};
pub(crate) use circles::{circles_short, first_names};
pub use composer::{
    MAX_IMAGE_BYTES, MAX_IMAGES, attach_image, can_send, message_hint, pasted_image_name,
};
pub use decisions::{
    Choice, DecisionKind, choice_style, decision_choices, decision_kind, decisions_by_card,
    stall_sentence, stall_sentence_with, stalls_sentence,
};
pub use diff::{change_text, diff_colors, diff_sign, diff_totals, flatten_diff};
pub use honeypot_client::facts::*;
use honeypot_client::*;
pub use lanes::{
    AgentRow, LANE_IDLE_SECONDS, LaneActivity, agent_rows, idle_reason, lane_activity,
    lane_status_text,
};
pub use lifecycle::{
    PrimaryAction, can_cancel_execution, can_cancel_step, can_start, is_live, primary_action,
    reason_keys, resumable, waits_for_human,
};
pub use log::{LogFilter, LogRow, filter_log, log_kind_color, log_kind_key, log_row, log_to_text};
pub use permissions::{
    Always, CommandStep, PermissionCategory, PermissionFacts, always_text, clipped, folded_steps,
    folder_label, permission_facts, permission_lines, wants_text,
};
pub use quick_review::{QuickReview, quick_review, quick_review_of};
pub use review::{ReviewButton, changes_message, producer_label, proof_text, review_buttons};
pub use slash::{SlashTyped, slash_matches, slash_step, slash_summary, slash_typed};
pub use states::{StateFamily, TagKind, TaskState, status_colors, status_label_key};
pub use steps::{
    StepVisual, queue_text, step_agents_text, step_duration, step_kind_key, step_meta,
    step_started_text, step_visual,
};
pub use time::{
    clock_text, clock_time, clock_words, day_words, format_age, format_age_seconds,
    format_duration, format_span, local_clock, local_day_start, relative_when, scheduled_when,
    seconds_since,
};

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

pub fn scope_key(scope: Scope) -> &'static str {
    match scope {
        Scope::Global => "ui.scope.global",
        Scope::Project => "ui.scope.project",
    }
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

#[cfg(test)]
mod tests;
