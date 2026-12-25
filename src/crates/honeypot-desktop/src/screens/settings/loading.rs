//! Reading a project from the service, and keeping the edits when it changed.

use std::time::Instant;

use gpui_kit::*;

use super::demos::apply_demo;
use super::{Conflict, Detail, REFRESH_EVERY};
use crate::app::Shell;
use honeypot_client::config::{ProjectConfigFile, RepoStatus};
use honeypot_client::*;

/// Loads what the page needs (route entered, project changed).
pub fn enter(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    match shell.project.clone() {
        None => {
            if shell.settings.detail.is_some() {
                shell.settings.scroll.set_offset(point(px(0.), px(0.)));
            }
            shell.settings.detail = None;
            shell.settings.learned = Default::default();
        }
        Some(project) => {
            if shell.settings.detail.as_ref().map(|d| &d.id) != Some(&project) {
                shell.settings.detail = Some(Detail::new(project.clone(), window, cx));
                shell.settings.learned = Default::default();
                // The list shares this scroll: a project opens at its top.
                shell.settings.scroll.set_offset(point(px(0.), px(0.)));
            }
            read_project(shell, true, window, cx);
        }
    }
}

/// Reads the open project again without touching what is edited. `false`: none was read before.
pub fn come_back(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) -> bool {
    let loaded = (shell.settings.detail.as_ref()).is_some_and(|d| d.file.is_some());
    if loaded {
        read_project(shell, false, window, cx);
    }
    loaded
}

/// Reads again, now and then, what may have changed outside (called with every live reload).
pub fn refresh(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let st = &shell.settings;
    if st.in_flight || st.last_read.is_some_and(|t| t.elapsed() < REFRESH_EVERY) {
        return;
    }
    let loaded = st.detail.as_ref().is_some_and(|d| d.file.is_some());
    if loaded {
        read_project(shell, false, window, cx);
    }
}

type ProjectRead = (
    ClientResult<ProjectConfigFile>,
    Vec<RepoStatus>,
    Option<config::LearnedPermissions>,
    Vec<AgentDetail>,
);

/// Reads the project. `fresh`: the fields take the file whatever they hold.
pub(super) fn read_project(
    shell: &mut Shell,
    fresh: bool,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    let Some(project) = shell.settings.detail.as_ref().map(|d| d.id.clone()) else {
        return;
    };
    let read = project.clone();
    shell.settings.in_flight = true;
    shell.settings.last_read = Some(Instant::now());
    shell.call(
        window,
        cx,
        move |client| -> ClientResult<ProjectRead> {
            Ok((
                client.project_config(&project),
                client.repos_status(&project).unwrap_or_default(),
                client.learned_permissions(&project).ok(),
                client.agents(Some(&project)).unwrap_or_default(),
            ))
        },
        move |shell, (file, repos, learned, agents), window, cx| {
            shell.settings.in_flight = false;
            // Another project was opened meanwhile.
            if shell.settings.detail.as_ref().map(|d| &d.id) != Some(&read) {
                return;
            }
            let first = shell
                .settings
                .detail
                .as_ref()
                .is_some_and(|d| d.file.is_none());
            apply_read(shell, fresh, file, repos, learned, agents, window, cx);
            if first && shell.settings.dialog {
                honeypot_ui::layers::filled(super::dialog::LAYER, window, cx);
            }
        },
    );
}

#[allow(clippy::too_many_arguments)]
fn apply_read(
    shell: &mut Shell,
    fresh: bool,
    file: ClientResult<ProjectConfigFile>,
    repos: Vec<RepoStatus>,
    learned: Option<config::LearnedPermissions>,
    agents: Vec<AgentDetail>,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    let Some(d) = shell.settings.detail.as_mut() else {
        return;
    };
    d.repos = repos;
    d.agents = agents;
    if learned.is_some() {
        shell.settings.learned.data = learned;
    }
    let file = match file {
        Ok(file) => file,
        Err(e) => {
            d.error = Some(e.to_string());
            return;
        }
    };
    d.error = None;
    match d.file.clone() {
        Some(old) if !fresh => {
            // Changed outside the app: taken when nothing is being edited, said otherwise.
            if old.hash != file.hash {
                if d.config_dirty(cx) {
                    d.conflict = Some(Conflict {
                        current: Some(file.hash.clone()),
                    });
                } else {
                    d.take_config(&file, window, cx);
                }
            }
            if old.prompt.hash != file.prompt.hash {
                if d.prompt_dirty(cx) {
                    d.prompt_conflict = Some(Conflict {
                        current: file.prompt.hash.clone(),
                    });
                } else {
                    d.take_prompt(&file, window, cx);
                }
            }
            // Keep the base the edits were made from while a conflict is open.
            let mut kept = file;
            if d.conflict.is_some() {
                let old = old.clone();
                kept.hash = old.hash;
                kept.text = old.text;
                kept.config = old.config;
            }
            if d.prompt_conflict.is_some() {
                kept.prompt = old.prompt.clone();
            }
            d.file = Some(kept);
        }
        _ => {
            d.take_config(&file, window, cx);
            d.take_prompt(&file, window, cx);
            d.file = Some(file);
        }
    }
    if let Some(demo) = shell.settings.demo.take() {
        apply_demo(shell, &demo, window, cx);
    }
    cx.notify();
}
