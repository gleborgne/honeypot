//! What an agent does now, in a few words. Its own words for a command come first: the text of a
//! command does not say what it is for.

use honeypot_core::projection::{Activity, GlanceAction};
use honeypot_i18n::{tr, trf};
use jiff::Timestamp;

use super::scene::span_words;
use crate::request_summary::file_name;

/// The test commands everybody knows.
const TEST_COMMANDS: &[&str] = &[
    "cargo test",
    "cargo nextest",
    "npm test",
    "npm run test",
    "pnpm test",
    "yarn test",
    "npx vitest",
    "vitest",
    "npx jest",
    "jest",
    "pytest",
    "dotnet test",
    "go test",
];

/// "Runs the tests", "Changes board.rs". `None`: nothing worth telling.
pub(super) fn action_words(action: &GlanceAction) -> Option<String> {
    let clean = |text: &Option<String>| {
        let line = text.as_deref()?.trim().lines().next()?.trim();
        (!line.is_empty()).then(|| line.to_owned())
    };
    if matches!(action.activity, Activity::Coordinating | Activity::Waiting) {
        return None;
    }
    if let Some(purpose) = clean(&action.purpose) {
        return Some(purpose.trim_end_matches('.').to_owned());
    }
    let target = clean(&action.target);
    let tool = action.tool.rsplit("__").next().unwrap_or(&action.tool);
    let tool = tool.to_lowercase();
    let say = |key: &str, what: &str| trf(key, &[("what", what.to_owned())]);
    let is_test = |line: &str| TEST_COMMANDS.iter().any(|test| line.starts_with(test));
    Some(match (action.activity, target.as_deref()) {
        (Activity::Editing, Some(file)) => say("ui.glance.act.edit", file_name(file)),
        (Activity::Editing, None) => tr("ui.glance.act.edit_some"),
        (Activity::Exploring, Some(file))
            if ["read", "read_file", "notebookread"].contains(&tool.as_str()) =>
        {
            say("ui.glance.act.read", file_name(file))
        }
        (Activity::Exploring, _) if tool.starts_with("web") => tr("ui.glance.act.web"),
        (Activity::Exploring, _) => tr("ui.glance.act.explore"),
        (Activity::Checking, Some(name)) if !name.to_lowercase().contains("test") => {
            say("ui.glance.act.check", name)
        }
        (Activity::Checking, Some(_)) => tr("ui.glance.act.tests"),
        (Activity::Checking, None) => tr("ui.glance.act.check_some"),
        (_, Some(line)) if is_test(line) => tr("ui.glance.act.tests"),
        _ if ["bash", "shell", "powershell", "exec_command", "local_shell"]
            .contains(&tool.as_str()) =>
        {
            tr("ui.glance.act.command")
        }
        _ => say("ui.glance.act.tool", &tool),
    })
}

/// The words of the action start like a sentence of the app; the ones of the agent are its own.
pub(super) fn is_quoted(action: &GlanceAction) -> bool {
    action
        .purpose
        .as_deref()
        .is_some_and(|p| !p.trim().is_empty())
}

/// "Changes board.rs, for 2 min now".
pub(super) fn action_sentence(action: &GlanceAction, now: Timestamp) -> Option<String> {
    timed("ui.glance.act.since", action, now)
}

/// "Runs the tests, 2 min".
pub(super) fn action_chip(action: &GlanceAction, now: Timestamp) -> Option<String> {
    timed("ui.glance.act.chip", action, now)
}

fn timed(key: &str, action: &GlanceAction, now: Timestamp) -> Option<String> {
    let act = action_words(action)?;
    Some(match span_words(action.started_at, now) {
        Some(time) => trf(key, &[("act", act), ("time", time)]),
        None => act,
    })
}
