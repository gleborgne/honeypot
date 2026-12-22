//! The two views over one draft: the YAML check and the switch between form and YAML.

use std::time::Duration;

use gpui_kit::*;

use super::form::AgentForm;
use crate::app::Shell;
use crate::screens::catalog_kit::*;
use honeypot_ui::i18n::trf;
use honeypot_view::catalog_draft as draft;

// ---------------------------------------------------------------- the two views

pub(super) fn yaml_changed(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let Some(d) = shell.agents.doc.as_mut() else {
        return;
    };
    d.doc.saved = false;
    d.doc.generation += 1;
    let generation = d.doc.generation;
    cx.spawn_in(window, async move |this, cx| {
        cx.background_executor()
            .timer(Duration::from_millis(300))
            .await;
        let _ = this.update_in(cx, |shell, _, cx| check_yaml(shell, generation, cx));
    })
    .detach();
    cx.notify();
}

/// Problems of the YAML view's text (the app's own parser: there is no agent check endpoint).
pub(super) fn check_yaml(shell: &mut Shell, generation: u64, cx: &mut Context<Shell>) {
    let Some(d) = shell.agents.doc.as_mut() else {
        return;
    };
    if d.doc.generation != generation {
        return;
    }
    let text = d.doc.text(cx);
    d.doc.problems = match draft::parse_agent(&text) {
        Err(problem) => vec![Problem::local(&problem)],
        Ok(def) if def.name != d.doc.name => vec![name_problem(&d.doc.name, &text)],
        Ok(_) => Vec::new(),
    };
    show_squiggles(&d.doc.yaml, &d.doc.problems, cx);
    cx.notify();
}

/// "The name cannot change", on the `name:` line.
pub(in crate::screens) fn name_problem(name: &str, text: &str) -> Problem {
    let line = text
        .lines()
        .position(|l| l.starts_with("name:"))
        .and_then(|i| u32::try_from(i + 1).ok());
    Problem {
        message: trf("ui.catalog.name_fixed", &[("name", name.to_owned())]).to_string(),
        line,
        column: Some(1),
        warning: false,
    }
}

pub(super) fn switch_view(
    shell: &mut Shell,
    view: ViewMode,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    let Some(d) = shell.agents.doc.as_mut() else {
        return;
    };
    if d.doc.view == view {
        return;
    }
    match view {
        ViewMode::Yaml => {
            // The form's changes written onto the text: the keys it did not touch keep theirs.
            if let Some(form) = &d.form {
                let def = form.def(cx);
                if def != form.base {
                    let text = draft::render(&d.doc.text(cx), &def);
                    d.doc.set_text(text, window, cx);
                }
            }
            d.doc.view = ViewMode::Yaml;
            let generation = d.doc.generation;
            check_yaml(shell, generation, cx);
        }
        ViewMode::Form => {
            let text = d.doc.text(cx);
            match draft::parse_agent(&text) {
                // The form cannot show this text: stay on the YAML view and say why.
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
                        d.form = Some(AgentForm::new(def, window, cx));
                    }
                    d.doc.problems.clear();
                    d.doc.view = ViewMode::Form;
                }
            }
        }
    }
    cx.notify();
}
