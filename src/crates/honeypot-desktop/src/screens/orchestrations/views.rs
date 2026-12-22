//! The two views over one draft: the YAML check and the switch between step editor and YAML.

use std::time::Duration;

use gpui_kit::*;

use super::form::OrchForm;
use crate::app::Shell;
use crate::screens::agents::name_problem;
use crate::screens::catalog_kit::*;
use honeypot_view::catalog_draft as draft;

// ---------------------------------------------------------------- the two views

pub(super) fn yaml_changed(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let Some(d) = shell.orchestrations.doc.as_mut() else {
        return;
    };
    d.doc.saved = false;
    d.doc.generation += 1;
    let generation = d.doc.generation;
    cx.spawn_in(window, async move |this, cx| {
        cx.background_executor()
            .timer(Duration::from_millis(600))
            .await;
        let _ = this.update_in(cx, |shell, window, cx| {
            check_yaml(shell, generation, window, cx)
        });
    })
    .detach();
    cx.notify();
}

/// Asks the service what is wrong with the YAML view's text (nothing is written).
pub(super) fn check_yaml(
    shell: &mut Shell,
    generation: u64,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    let Some(d) = shell.orchestrations.doc.as_ref() else {
        return;
    };
    if d.doc.generation != generation {
        return;
    }
    let text = d.doc.text(cx);
    let name = d.doc.name.clone();
    let location = d.doc.location.clone();
    // The name cannot change: said here, before the service's own checks.
    if let Ok(def) = draft::parse_orchestration(&text)
        && def.name != name
    {
        let problems = vec![name_problem(&name, &text)];
        set_problems(shell, generation, problems, cx);
        return;
    }
    call_soft(
        shell,
        window,
        cx,
        move |client| client.validate_orchestration(location.as_ref(), Some(&name), &text),
        move |shell, diagnostics, _, cx| {
            if let Some(diagnostics) = diagnostics {
                let problems = diagnostics.iter().map(Problem::from_service).collect();
                set_problems(shell, generation, problems, cx);
            }
        },
    );
}

fn set_problems(
    shell: &mut Shell,
    generation: u64,
    problems: Vec<Problem>,
    cx: &mut Context<Shell>,
) {
    let Some(d) = shell.orchestrations.doc.as_mut() else {
        return;
    };
    if d.doc.generation != generation {
        return;
    }
    d.doc.problems = problems;
    show_squiggles(&d.doc.yaml, &d.doc.problems, cx);
    cx.notify();
}

pub(super) fn switch_view(
    shell: &mut Shell,
    view: ViewMode,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    let Some(d) = shell.orchestrations.doc.as_mut() else {
        return;
    };
    if d.doc.view == view {
        return;
    }
    match view {
        ViewMode::Yaml => {
            let text = d.save_text(cx);
            if text != d.doc.text(cx) {
                d.doc.set_text(text, window, cx);
            }
            d.doc.view = ViewMode::Yaml;
            d.doc.generation += 1;
            let generation = d.doc.generation;
            check_yaml(shell, generation, window, cx);
        }
        ViewMode::Form => {
            let text = d.doc.text(cx);
            match draft::parse_orchestration(&text) {
                Err(problem) => {
                    d.doc.problems = vec![Problem::local(&problem)];
                    show_squiggles(&d.doc.yaml, &d.doc.problems, cx);
                }
                Ok(def) if def.name != d.doc.name => {
                    d.doc.problems = vec![name_problem(&d.doc.name, &text)];
                    show_squiggles(&d.doc.yaml, &d.doc.problems, cx);
                }
                Ok(def) => {
                    if d.form.as_ref().is_none_or(|f| f.base != def) {
                        d.form = Some(OrchForm::new(def, window, cx));
                    }
                    d.doc.view = ViewMode::Form;
                }
            }
        }
    }
    cx.notify();
}
