//! The `--screen` demos of the project pages.

use gpui_kit::*;
use honeypot_core::ProjectId;

use super::create::open_create;
use super::detail::open_remove;
use super::saving::switch_view;
use super::{Conflict, Pending};
use crate::app::{Route, Shell};
use crate::screens::project_form::{self};
use honeypot_client::config::ConfigDiagnostic;
use honeypot_client::*;
use honeypot_ui::i18n::tr;
use honeypot_ui::view_switch::{self, ViewMode};

/// Names of `--screen` that show a state of this page (see `main.rs`).
pub const DEMOS: &[&str] = &[
    "projects",
    "projects-machines",
    "project-empty",
    "project",
    "project-yaml",
    "project-yaml-error",
    "project-invalid",
    "project-conflict",
    "project-guard",
    "project-learned",
    "project-revoke",
    "project-delete",
    "project-delete-busy",
    "project-delete-blocked",
    "project-new",
    "project-new-error",
];

/// Starts a demo: the project to show, and the state to put on it once read.
pub fn demo(shell: &mut Shell, name: &str, window: &mut Window, cx: &mut Context<Shell>) {
    match name {
        "projects" | "projects-machines" | "project-empty" => {}
        "project-new" | "project-new-error" => {
            open_create(shell, window, cx);
            if name == "project-new-error" {
                fill_create_error(shell, window, cx);
            }
        }
        _ => {
            shell.settings.demo = Some(name.to_owned());
            shell.set_project(Some(ProjectId::from("honeypot")), window, cx);
        }
    }
}

fn diag(
    key: &str,
    message: SharedString,
    args: &[(&str, &str)],
    line: Option<u32>,
) -> ConfigDiagnostic {
    ConfigDiagnostic {
        severity: config::DiagnosticSeverity::Error,
        key: key.into(),
        args: args
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect(),
        message: message.to_string(),
        path: "project.yaml".into(),
        line,
        column: None,
    }
}

fn fill_create_error(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let Some(st) = shell.settings.create.as_mut() else {
        return;
    };
    project_form::set_text(&st.form.id, "honeypot", window, cx);
    project_form::set_text(&st.form.max_agents, "0", window, cx);
    st.form.add_repo(
        config::RepoDraft {
            name: "client-portail-evenementiel-application-mobile-et-web".into(),
            path: String::new(),
            ..Default::default()
        },
        window,
        cx,
    );
    st.id_error = Some(tr("ui.project.id_exists"));
    st.diagnostics = vec![
        diag(
            "config.diag.empty_field",
            "\"name\" must not be empty".into(),
            &[("field", "name")],
            None,
        ),
        diag(
            "config.diag.max_agents_zero",
            "max_agents must be at least 1".into(),
            &[],
            None,
        ),
        diag(
            "config.diag.empty_field",
            "\"repos.client-portail-evenementiel-application-mobile-et-web.path\" must not be empty"
                .into(),
            &[(
                "field",
                "repos.client-portail-evenementiel-application-mobile-et-web.path",
            )],
            None,
        ),
    ];
}

pub(super) fn apply_demo(
    shell: &mut Shell,
    name: &str,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    match name {
        "project-yaml" => switch_view(shell, ViewMode::Yaml, window, cx),
        "project-yaml-error" => {
            switch_view(shell, ViewMode::Yaml, window, cx);
            if let Some(d) = shell.settings.detail.as_mut() {
                let text = "name: HoneyPot\nrepos:\n  - name: honeypot-core\n    path: [~/code/honeypot-core\nmax_agents: 4\n";
                d.yaml.update(cx, |s, cx| s.set_value(text, window, cx));
            }
            switch_view(shell, ViewMode::Form, window, cx);
            if let Some(d) = shell.settings.detail.as_mut() {
                let diags = vec![diag(
                    "config.diag.read_error",
                    tr("ui.project.demo_yaml_error"),
                    &[],
                    Some(4),
                )];
                view_switch::show_diagnostics(&d.yaml, &diags, cx);
                d.diagnostics = diags;
            }
        }
        "project-invalid" => {
            if let Some(d) = shell.settings.detail.as_mut() {
                project_form::set_text(&d.form.max_agents, "0", window, cx);
                d.diagnostics = vec![
                    diag(
                        "config.diag.max_agents_zero",
                        "max_agents must be at least 1".into(),
                        &[],
                        None,
                    ),
                    diag(
                        "config.diag.duplicate_repo",
                        "two repositories are named \"honeypot-core\"".into(),
                        &[("name", "honeypot-core")],
                        None,
                    ),
                ];
            }
        }
        "project-conflict" | "project-guard" => {
            if let Some(d) = shell.settings.detail.as_mut() {
                project_form::set_text(&d.form.name, "HoneyPot (desktop)", window, cx);
                if name == "project-conflict" {
                    d.conflict = Some(Conflict {
                        current: Some("changed".into()),
                    });
                }
            }
            if name == "project-guard" {
                shell.settings.guard = Some(Pending::Route(Route::Cockpit));
            }
        }
        "project-learned" => shell.settings.scroll.scroll_to_bottom(),
        "project-revoke" => {
            shell.settings.scroll.scroll_to_bottom();
            shell.settings.learned.confirm =
                shell
                    .settings
                    .learned
                    .data
                    .as_ref()
                    .map(|_| config::RevokeRule {
                        category: "run_commands".into(),
                        pattern: Some("cargo test".into()),
                        agent: None,
                    });
        }
        "project-delete" | "project-delete-busy" | "project-delete-blocked" => {
            open_remove(shell, cx);
            if let Some(dialog) = shell.remove_project.as_mut() {
                dialog.delete_files = true;
                // The mock runs executions of the project: only `-busy` keeps them.
                if name != "project-delete-busy" {
                    dialog.running = 0;
                }
                if name == "project-delete-blocked" {
                    dialog.kept_files = true;
                }
            }
        }
        _ => {}
    }
}
