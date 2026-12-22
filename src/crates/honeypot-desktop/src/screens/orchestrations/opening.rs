//! Reading the list, opening a file behind the unsaved-changes guard, and the demo states of `--screen`.

use gpui_kit::*;
use honeypot_config::model::ActionKind;

use super::form::{OrchForm, add_step, form_mut};
use super::new_delete::{ask_delete, open_new};
use super::saving::save;
use super::views::{check_yaml, switch_view, yaml_changed};
use super::{OrchDoc, source_of};
use crate::app::Shell;
use crate::screens::catalog_kit::*;
use honeypot_view::catalog_draft::{self as draft, StepType};

// ---------------------------------------------------------------- loading and opening

pub fn load(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let project = shell.project.clone();
    let result = shell.store.client.orchestrations_in(project.as_ref());
    if let Some(list) = shell.store.keep(result) {
        shell.orchestrations.list = list;
    }
    let result = shell.store.client.agents(project.as_ref());
    if let Some(agents) = shell.store.keep(result) {
        let mut names: Vec<String> = agents.into_iter().map(|a| a.name).collect();
        names.dedup();
        shell.orchestrations.agents = names;
    }
    let st = &mut shell.orchestrations;
    if !st.demo_taken {
        st.demo_taken = true;
        st.demo = take_demo("orch");
    }
    if st.seen_from.as_ref() != Some(&project) {
        st.seen_from = Some(project);
        if st.doc.as_ref().is_none_or(|d| !d.dirty(cx)) {
            st.doc = None;
        }
    }
    let st = &shell.orchestrations;
    if st.doc.is_none() && !st.opening && st.new.is_none() {
        let wanted = match st.demo.as_deref() {
            Some("orch-long") => st.list.iter().find(|o| o.id.len() > 30),
            Some("orch-delete") => st.list.iter().find(|o| o.id == "adversarial-review"),
            _ => None,
        };
        if let Some(name) = wanted.or(st.list.first()).map(|o| o.id.clone()) {
            open(shell, name, window, cx);
        }
    }
}

pub(super) fn open(shell: &mut Shell, name: String, window: &mut Window, cx: &mut Context<Shell>) {
    shell.orchestrations.opening = true;
    let project = shell.project.clone();
    call_soft(
        shell,
        window,
        cx,
        move |client| client.orchestration_file(&name, project.as_ref()),
        |shell, item, window, cx| {
            shell.orchestrations.opening = false;
            let Some(item) = item else { return };
            let mut doc = Doc::new(source_of(item), yaml_changed, window, cx);
            let form = build_form(&mut doc, window, cx);
            shell.orchestrations.doc = Some(OrchDoc { doc, form });
            apply_demo(shell, window, cx);
            cx.notify();
        },
    );
}

/// The step editor of the file as read, or the YAML view with the reason it cannot show it.
pub(super) fn build_form(
    doc: &mut Doc,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> Option<OrchForm> {
    match draft::parse_orchestration(&doc.base_text) {
        Ok(def) => Some(OrchForm::new(def, window, cx)),
        Err(problem) => {
            doc.view = ViewMode::Yaml;
            doc.problems = vec![Problem::local(&problem)];
            None
        }
    }
}

pub(super) fn request(
    shell: &mut Shell,
    next: Pending,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    let dirty = shell
        .orchestrations
        .doc
        .as_ref()
        .is_some_and(|d| d.dirty(cx));
    if dirty {
        shell.orchestrations.pending = Some(next);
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
    shell.orchestrations.pending = None;
    match next {
        Pending::Open(name) => {
            shell.orchestrations.doc = None;
            open(shell, name, window, cx);
        }
        Pending::Discard => discard(shell, window, cx),
        Pending::New => open_new(shell, None, window, cx),
    }
    cx.notify();
}

fn discard(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let Some(d) = shell.orchestrations.doc.as_mut() else {
        return;
    };
    let text = d.doc.base_text.clone();
    d.doc.set_text(text, window, cx);
    d.doc.problems.clear();
    d.doc.generation += 1;
    show_squiggles(&d.doc.yaml, &[], cx);
    let view = d.doc.view;
    d.form = build_form(&mut d.doc, window, cx);
    if d.form.is_some() {
        d.doc.view = view;
    }
    cx.notify();
}

// ---------------------------------------------------------------- demo states (mock)

fn apply_demo(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let Some(demo) = shell.orchestrations.demo.take() else {
        return;
    };
    match demo.as_str() {
        "orch-yaml" => switch_view(shell, ViewMode::Yaml, window, cx),
        "orch-invalid" => {
            switch_view(shell, ViewMode::Yaml, window, cx);
            if let Some(d) = shell.orchestrations.doc.as_mut() {
                let text = d
                    .doc
                    .text(cx)
                    .replacen("agent: analyst", "agent: architecte", 1);
                d.doc.set_text(text, window, cx);
                d.doc.generation += 1;
                let generation = d.doc.generation;
                check_yaml(shell, generation, window, cx);
            }
        }
        "orch-form-error" => {
            add_step(shell, window, cx);
            if let Some(form) = form_mut(shell)
                && let Some(ix) = form.selected
            {
                let row = &mut form.steps[ix];
                row.kind = StepType::Action;
                row.action = ActionKind::RunCommand;
            }
        }
        "orch-new" => {
            open_new(shell, None, window, cx);
            if let Some(dialog) = shell.orchestrations.new.as_mut() {
                dialog.source = NewSource::Template("plan-then-build".into());
                dialog
                    .name
                    .update(cx, |s, cx| s.set_value("refonte-api", window, cx));
            }
        }
        "orch-delete" => ask_delete(shell, cx),
        "orch-conflict" => {
            if let Some(form) = form_mut(shell) {
                form.description.update(cx, |s, cx| {
                    s.set_value("Ship a feature, reviewed twice.", window, cx)
                });
            }
            if let Some(d) = shell.orchestrations.doc.as_mut() {
                d.doc.hash = "changed-elsewhere".into();
            }
            save(shell, window, cx);
        }
        "orch-guard" => {
            if let Some(form) = form_mut(shell) {
                form.description.update(cx, |s, cx| {
                    s.set_value("Ship a feature, reviewed twice.", window, cx)
                });
            }
            shell.orchestrations.pending = Some(Pending::Open("bugfix".into()));
        }
        _ => {}
    }
}
