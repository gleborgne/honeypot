//! Saving the open file, and the conflict flow: read it again or overwrite it.

use gpui_kit::*;

use super::opening::build_form;
use super::source_of;
use crate::app::Shell;
use crate::screens::agents::name_problem;
use crate::screens::catalog_kit::*;
use honeypot_client::config::{NewOrchestrationSource, Saved, WriteOutcome};
use honeypot_view::catalog_draft as draft;

// ---------------------------------------------------------------- save

pub(super) fn save(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let Some(d) = shell.orchestrations.doc.as_mut() else {
        return;
    };
    if let (ViewMode::Form, Some(form)) = (&d.doc.view, &d.form)
        && !form.errors(cx).is_empty()
    {
        return;
    }
    let text = d.save_text(cx);
    if let Ok(def) = draft::parse_orchestration(&text)
        && def.name != d.doc.name
    {
        d.doc.problems = vec![name_problem(&d.doc.name, &text)];
        cx.notify();
        return;
    }
    d.doc.saving = true;
    d.doc.conflict = None;
    let name = d.doc.name.clone();
    let location = d.doc.location.clone();
    let hash = d.doc.hash.clone();
    call_soft(
        shell,
        window,
        cx,
        move |client| client.save_orchestration(&name, location.as_ref(), &hash, &text),
        saved,
    );
    cx.notify();
}

fn saved(
    shell: &mut Shell,
    outcome: Option<WriteOutcome<Saved>>,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    let Some(d) = shell.orchestrations.doc.as_mut() else {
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
            d.doc.problems.clear();
            reread(shell, window, cx);
        }
    }
    cx.notify();
}

pub(super) fn reread(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let Some(d) = shell.orchestrations.doc.as_ref() else {
        return;
    };
    let name = d.doc.name.clone();
    let location = d.doc.location.clone();
    call_soft(
        shell,
        window,
        cx,
        move |client| client.orchestration_file(&name, location.as_ref()),
        |shell, item, window, cx| {
            let Some(item) = item else { return };
            let Some(d) = shell.orchestrations.doc.as_mut() else {
                return;
            };
            let saved = d.doc.saved;
            let view = d.doc.view;
            let selected = d.form.as_ref().and_then(|f| f.selected);
            d.doc.reset(source_of(item), window, cx);
            d.doc.saved = saved;
            show_squiggles(&d.doc.yaml, &[], cx);
            d.form = build_form(&mut d.doc, window, cx);
            if let Some(form) = d.form.as_mut() {
                d.doc.view = view;
                form.selected = selected.filter(|ix| *ix < form.steps.len());
            }
            cx.notify();
        },
    );
}

pub(super) fn overwrite(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let Some(d) = shell.orchestrations.doc.as_mut() else {
        return;
    };
    match d.doc.conflict.take() {
        Some(Some(current)) => {
            d.doc.hash = current;
            save(shell, window, cx);
        }
        Some(None) => {
            d.doc.saving = true;
            let location = d.doc.location.clone();
            let source = NewOrchestrationSource::Text(d.save_text(cx));
            call_soft(
                shell,
                window,
                cx,
                move |client| client.create_orchestration(location.as_ref(), &source),
                saved,
            );
        }
        None => {}
    }
    cx.notify();
}
