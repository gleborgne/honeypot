//! Reading the list, opening a file behind the unsaved-changes guard, and the demo states of `--screen`.

use gpui_kit::*;
use honeypot_core::ProjectId;

use super::form::AgentForm;
use super::new_delete::{ask_delete, open_new};
use super::saving::save;
use super::views::{check_yaml, switch_view, yaml_changed};
use super::{AgentDoc, source_of};
use crate::app::{Route, Shell};
use crate::screens::catalog_kit::*;
use honeypot_view::catalog_draft::{self as draft, PermissionChoice};

// ---------------------------------------------------------------- loading and opening

/// Reads the agents visible from the project filter; opens the first one when none is open.
pub fn load(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let project = shell.project.clone();
    let result = shell.store.client.agents(project.as_ref());
    let st = &mut shell.agents;
    if let Some(list) = shell.store.keep(result) {
        st.list = list;
    }
    if !st.demo_taken {
        st.demo_taken = true;
        st.demo = take_demo("agents");
    }
    if st.seen_from.as_ref() != Some(&project) {
        st.seen_from = Some(project);
        // Another project: a file without changes gives way to the new list.
        let clean = st.doc.as_ref().is_none_or(|d| !d.dirty(cx));
        if clean {
            st.doc = None;
        }
    }
    if !st.health_asked {
        st.health_asked = true;
        call_soft(
            shell,
            window,
            cx,
            |client| client.harness_health(),
            |shell, health, _, cx| {
                shell.agents.health = health.unwrap_or_default();
                cx.notify();
            },
        );
    }
    let st = &shell.agents;
    if st.doc.is_none() && !st.opening && st.new.is_none() {
        let wanted = match st.demo.as_deref() {
            Some("agents-long") => st
                .list
                .iter()
                .find(|a| a.name.len() > 30)
                .map(|a| a.name.clone()),
            _ => None,
        };
        if let Some(name) = wanted.or_else(|| st.list.first().map(|a| a.name.clone())) {
            open(shell, name, window, cx);
        } else if matches!(st.demo.as_deref(), Some("agents-new" | "agents-name-error")) {
            apply_demo(shell, window, cx);
        }
    }
}

pub(super) fn open(shell: &mut Shell, name: String, window: &mut Window, cx: &mut Context<Shell>) {
    shell.agents.opening = true;
    let project = shell.project.clone();
    call_soft(
        shell,
        window,
        cx,
        move |client| client.agent_file(&name, project.as_ref()),
        |shell, item, window, cx| {
            shell.agents.opening = false;
            let Some(item) = item else { return };
            let unsupported = shell
                .agents
                .list
                .iter()
                .find(|a| a.name == item.name)
                .map(|a| a.unsupported.clone())
                .unwrap_or_default();
            let mut doc = Doc::new(source_of(item), yaml_changed, window, cx);
            let form = match draft::parse_agent(&doc.base_text) {
                Ok(def) => Some(AgentForm::new(def, window, cx)),
                Err(problem) => {
                    doc.view = ViewMode::Yaml;
                    doc.problems = vec![Problem::local(&problem)];
                    None
                }
            };
            shell.agents.doc = Some(AgentDoc {
                doc,
                form,
                unsupported,
            });
            apply_demo(shell, window, cx);
            cx.notify();
        },
    );
}

/// Goes to the page of the agents with this one open. `project`: the one whose folder holds it.
pub fn open_named(
    shell: &mut Shell,
    name: String,
    project: Option<ProjectId>,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    // The page opens the first agent of its list by itself, unless one is already on its way.
    shell.agents.opening = true;
    shell.go(Route::Agents, window, cx);
    if shell.route == Route::Agents && project.is_some() {
        shell.set_project(project, window, cx);
    }
    shell.agents.opening = false;
    if shell.route == Route::Agents {
        request(shell, Pending::Open(name), window, cx);
    }
}

/// Asks to open another file: behind the guard when the open one has changes.
pub(super) fn request(
    shell: &mut Shell,
    next: Pending,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    let dirty = shell.agents.doc.as_ref().is_some_and(|d| d.dirty(cx));
    if dirty {
        shell.agents.pending = Some(next);
        cx.notify();
    } else {
        go_on(shell, next, window, cx);
    }
}

pub(super) fn go_on(
    shell: &mut Shell,
    next: Pending,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    shell.agents.pending = None;
    match next {
        Pending::Open(name) => {
            shell.agents.doc = None;
            open(shell, name, window, cx);
        }
        Pending::Discard => discard(shell, window, cx),
        Pending::New => open_new(shell, None, window, cx),
    }
    cx.notify();
}

/// Back to the file as read.
pub(super) fn discard(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let Some(d) = shell.agents.doc.as_mut() else {
        return;
    };
    let text = d.doc.base_text.clone();
    d.doc.set_text(text.clone(), window, cx);
    d.doc.problems.clear();
    d.doc.generation += 1;
    match draft::parse_agent(&text) {
        Ok(def) => d.form = Some(AgentForm::new(def, window, cx)),
        Err(problem) => {
            d.form = None;
            d.doc.view = ViewMode::Yaml;
            d.doc.problems = vec![Problem::local(&problem)];
        }
    }
    cx.notify();
}

// ---------------------------------------------------------------- demo states (mock)

fn apply_demo(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let Some(demo) = shell.agents.demo.take() else {
        return;
    };
    match demo.as_str() {
        "agents-yaml" => switch_view(shell, ViewMode::Yaml, window, cx),
        "agents-invalid" => {
            switch_view(shell, ViewMode::Yaml, window, cx);
            if let Some(d) = shell.agents.doc.as_mut() {
                let text = d.doc.text(cx).replacen("model:", "modle:", 1);
                d.doc.set_text(text, window, cx);
                let generation = d.doc.generation;
                check_yaml(shell, generation, cx);
            }
        }
        "agents-form-error" => {
            if let Some(form) = shell.agents.doc.as_mut().and_then(|d| d.form.as_mut()) {
                form.permissions[2].0 = PermissionChoice::Patterns;
                form.model
                    .update(cx, |s, cx| s.set_value("sonnet", window, cx));
            }
        }
        "agents-new" => {
            open_new(shell, None, window, cx);
            if let Some(dialog) = shell.agents.new.as_mut() {
                dialog.source = NewSource::Template("developer".into());
                dialog
                    .name
                    .update(cx, |s, cx| s.set_value("dev-frontend", window, cx));
            }
        }
        "agents-name-error" => {
            open_new(shell, None, window, cx);
            if let Some(dialog) = shell.agents.new.as_mut() {
                dialog
                    .name
                    .update(cx, |s, cx| s.set_value("Mon Agent!", window, cx));
            }
        }
        "agents-delete" => ask_delete(shell, cx),
        "agents-conflict" => {
            if let Some(d) = shell.agents.doc.as_mut() {
                if let Some(form) = d.form.as_ref() {
                    form.model
                        .update(cx, |s, cx| s.set_value("sonnet", window, cx));
                }
                d.doc.hash = "changed-elsewhere".into();
            }
            save(shell, window, cx);
        }
        "agents-guard" => {
            if let Some(form) = shell.agents.doc.as_ref().and_then(|d| d.form.as_ref()) {
                form.model
                    .update(cx, |s, cx| s.set_value("sonnet", window, cx));
            }
            shell.agents.pending = Some(Pending::Open("reviewer".into()));
        }
        _ => {}
    }
}
