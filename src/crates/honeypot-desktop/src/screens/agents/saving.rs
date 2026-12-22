//! Saving the open file, and the conflict flow: read it again or overwrite it.

use gpui_kit::*;

use super::form::AgentForm;
use super::source_of;
use super::views::name_problem;
use crate::app::Shell;
use crate::screens::catalog_kit::*;
use honeypot_client::config::{NewAgentSource, WriteOutcome};
use honeypot_view::catalog_draft as draft;

// ---------------------------------------------------------------- save

pub(super) fn save(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let Some(d) = shell.agents.doc.as_mut() else {
        return;
    };
    let def = match (&d.doc.view, &d.form) {
        (ViewMode::Form, Some(form)) => {
            if !form.errors(cx).is_empty() {
                return;
            }
            form.def(cx)
        }
        _ => {
            let text = d.doc.text(cx);
            match draft::parse_agent(&text) {
                Err(problem) => {
                    d.doc.problems = vec![Problem::local(&problem)];
                    show_squiggles(&d.doc.yaml, &d.doc.problems, cx);
                    cx.notify();
                    return;
                }
                Ok(def) => def,
            }
        }
    };
    if def.name != d.doc.name {
        let text = d.doc.text(cx);
        d.doc.problems = vec![name_problem(&d.doc.name, &text)];
        cx.notify();
        return;
    }
    d.doc.saving = true;
    d.doc.conflict = None;
    let name = d.doc.name.clone();
    let location = d.doc.location.clone();
    let hash = d.doc.hash.clone();
    let definition = draft::agent_to_draft(&def);
    call_soft(
        shell,
        window,
        cx,
        move |client| client.save_agent(&name, location.as_ref(), &hash, &definition),
        saved,
    );
    cx.notify();
}

fn saved(
    shell: &mut Shell,
    outcome: Option<WriteOutcome<honeypot_client::config::Saved>>,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    let Some(d) = shell.agents.doc.as_mut() else {
        return;
    };
    d.doc.saving = false;
    match outcome {
        None => {}
        Some(WriteOutcome::Conflict { current_hash }) => d.doc.conflict = Some(current_hash),
        Some(WriteOutcome::Invalid(diagnostics)) => {
            d.doc.problems = diagnostics.iter().map(Problem::from_service).collect();
            show_squiggles(&d.doc.yaml, &d.doc.problems, cx);
        }
        Some(WriteOutcome::Saved(_)) => {
            d.doc.saved = true;
            reread(shell, window, cx);
        }
    }
    cx.notify();
}

/// Reads the open file again: it becomes the base of both views.
pub(super) fn reread(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let Some(d) = shell.agents.doc.as_ref() else {
        return;
    };
    let name = d.doc.name.clone();
    let location = d.doc.location.clone();
    call_soft(
        shell,
        window,
        cx,
        move |client| client.agent_file(&name, location.as_ref()),
        |shell, item, window, cx| {
            let Some(item) = item else { return };
            let Some(d) = shell.agents.doc.as_mut() else {
                return;
            };
            let saved = d.doc.saved;
            d.doc.reset(source_of(item), window, cx);
            d.doc.saved = saved;
            match draft::parse_agent(&d.doc.base_text) {
                Ok(def) => d.form = Some(AgentForm::new(def, window, cx)),
                Err(problem) => {
                    d.form = None;
                    d.doc.view = ViewMode::Yaml;
                    d.doc.problems = vec![Problem::local(&problem)];
                }
            }
            cx.notify();
        },
    );
}

/// "Overwrite": saves again over the file as it is now (or writes it again when it is gone).
pub(super) fn overwrite(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let Some(d) = shell.agents.doc.as_mut() else {
        return;
    };
    match d.doc.conflict.take() {
        Some(Some(current)) => {
            d.doc.hash = current;
            save(shell, window, cx);
        }
        Some(None) => {
            let def = match (&d.doc.view, &d.form) {
                (ViewMode::Form, Some(form)) => Some(form.def(cx)),
                _ => draft::parse_agent(&d.doc.text(cx)).ok(),
            };
            let Some(def) = def else { return };
            d.doc.saving = true;
            let location = d.doc.location.clone();
            let source = NewAgentSource::Definition(draft::agent_to_draft(&def));
            call_soft(
                shell,
                window,
                cx,
                move |client| client.create_agent(location.as_ref(), &source),
                saved,
            );
        }
        None => {}
    }
    cx.notify();
}
