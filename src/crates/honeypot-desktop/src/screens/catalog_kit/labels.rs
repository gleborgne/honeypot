//! Where a file lives, what uses it and which harness it runs on, in words and tags.

use gpui_kit::*;
use honeypot_core::ProjectId;

use honeypot_client::config::{ConfigScope, TaskUse, UsedBy, UsedByKind};
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trf};
use honeypot_ui::theme::{self, c};
use honeypot_view::viewmodel::TagKind;

/// Where a file lives, in words: "Root folder" or "Project honeypot".
pub fn location_label(project: Option<&ProjectId>) -> SharedString {
    match project {
        None => tr("ui.catalog.location.root"),
        Some(p) => trf("ui.catalog.location.project", &[("project", p.to_string())]),
    }
}

pub fn scope_label(scope: ConfigScope, project: Option<&ProjectId>) -> SharedString {
    match scope {
        ConfigScope::Root => tr("ui.catalog.location.root"),
        ConfigScope::Project => location_label(project),
    }
}

/// The last two parts of a path: `agents/dev.yaml`.
pub fn short_path(path: &std::path::Path) -> String {
    let parts: Vec<String> = path
        .components()
        .rev()
        .take(2)
        .map(|p| p.as_os_str().to_string_lossy().into_owned())
        .collect();
    parts.into_iter().rev().collect::<Vec<_>>().join("/")
}

pub fn used_by_name(u: &UsedBy) -> String {
    let kind = match u.kind {
        UsedByKind::Orchestration => tr("ui.catalog.used_by.orchestration"),
        UsedByKind::Agent => tr("ui.catalog.used_by.agent"),
        UsedByKind::Project => tr("ui.catalog.used_by.project"),
    };
    match &u.project {
        Some(p) if u.kind != UsedByKind::Project => format!("{kind} {} ({p})", u.name),
        _ => format!("{kind} {}", u.name),
    }
}

/// Product name of a harness (not translated).
pub fn harness_label(harness: &str) -> SharedString {
    match harness {
        "claude" => "Claude Code".into(),
        "codex" => "Codex".into(),
        "antigravity" => "Antigravity".into(),
        "opencode" => "OpenCode".into(),
        "pi" => "Pi".into(),
        "acp" => tr("ui.catalog.agent.acp"),
        other => other.to_owned().into(),
    }
}

/// Whether the harness can run on this machine, as a tag (`None`: not checked).
pub fn harness_health_tag(harness: &str, health: &[honeypot_client::HarnessHealth]) -> Option<Div> {
    let h = health.iter().find(|h| h.harness == harness)?;
    let (text, kind) = if !h.installed {
        (
            trf(
                "ui.global.health.missing",
                &[("program", h.program.clone())],
            ),
            TagKind::Bad,
        )
    } else {
        match h.logged_in {
            Some(true) => (tr("ui.global.health.ready"), TagKind::Ok),
            Some(false) => (tr("ui.global.health.logged_out"), TagKind::Wait),
            None => (tr("ui.global.health.unknown_login"), TagKind::Info),
        }
    };
    Some(tag(text, kind))
}

/// The task with its project, when it has one.
fn used_by_task(task: &TaskUse) -> String {
    if task.project.as_str() == honeypot_client::api::NO_PROJECT {
        return task.title.clone();
    }
    let project = task.project.to_string();
    let words = [("title", task.title.clone()), ("project", project)];
    trf("ui.catalog.used_by.task", &words).to_string()
}

/// "Used by": one chip per file. `label` is the catalogue key of the label (its gender
/// follows the kind of file in French).
pub fn used_by_row(label: &str, used_by: &[UsedBy], tasks: &[TaskUse]) -> Div {
    let mut row = div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap_1p5()
        .text_size(theme::text_meta())
        .child(div().text_color(c(theme::TEXT_SUBTLE)).child(tr(label)));
    if used_by.is_empty() && tasks.is_empty() {
        return row.child(
            div()
                .text_color(c(theme::TEXT_SUBTLE))
                .child(tr("ui.catalog.used_by.none")),
        );
    }
    for u in used_by {
        row = row.child(chip(
            used_by_name(u),
            theme::SURFACE_MUTED,
            theme::TEXT_STRONG_MUTED,
            None,
        ));
    }
    // A few tasks by name, the rest as a count: the head stays short.
    const SHOWN: usize = 3;
    for t in tasks.iter().take(SHOWN) {
        row = row.child(chip(
            used_by_task(t),
            theme::SURFACE_MUTED,
            theme::TEXT_STRONG_MUTED,
            None,
        ));
    }
    if tasks.len() > SHOWN {
        row = row.child(div().text_color(c(theme::TEXT_SUBTLE)).child(trf(
            "ui.catalog.used_by.more_tasks",
            &[("n", (tasks.len() - SHOWN).to_string())],
        )));
    }
    row
}

#[cfg(test)]
mod tests {
    #[test]
    fn short_paths_keep_the_folder_and_the_file() {
        let p = std::path::Path::new("/home/me/HoneyPot/agents/dev.yaml");
        assert_eq!(super::short_path(p), "agents/dev.yaml");
    }
}
