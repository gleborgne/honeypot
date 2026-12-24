//! Saving, reloading and cancelling the configuration and the instructions.

use std::time::Instant;

use gpui_kit::*;

use super::loading::read_project;
use super::{Conflict, Detail};
use crate::app::Shell;
use honeypot_client::config::{ProjectConfigDraft, ProjectConfigFile, Saved, WriteOutcome};
use honeypot_client::*;
use honeypot_ui::i18n::trf;
use honeypot_ui::view_switch::{self, ViewMode};

/// Saves the configuration, from the view on screen. `over`: the hash to write over (the user
/// chose to keep their version after a conflict).
pub(super) fn save(
    shell: &mut Shell,
    over: Option<String>,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    let Some(d) = shell.settings.detail.as_mut() else {
        return;
    };
    let Some(file) = &d.file else {
        return;
    };
    let hash = over.unwrap_or_else(|| file.hash.clone());
    let project = d.id.clone();
    enum Body {
        Draft(ProjectConfigDraft),
        Text(String),
    }
    let body = match d.mode {
        ViewMode::Form => match d.form.draft(cx) {
            Some(draft) => Body::Draft(draft),
            None => return,
        },
        ViewMode::Yaml => Body::Text(d.yaml.read(cx).value().to_string()),
    };
    d.saving = true;
    d.saved_at = None;
    d.error = None;
    cx.notify();
    shell.call(
        window,
        cx,
        move |client| {
            let outcome = match &body {
                Body::Draft(draft) => client.save_project_config(&project, &hash, draft),
                Body::Text(text) => client.save_project_text(&project, &hash, text),
            };
            Ok((outcome, client.project_config(&project)))
        },
        |shell, (outcome, file), window, cx| {
            let Some(d) = shell.settings.detail.as_mut() else {
                return;
            };
            d.saving = false;
            on_saved(d, outcome, file, window, cx);
            // The window has done its work, unless something is left to say or to save.
            let done = d.saved_at.is_some() && d.warnings.is_empty() && !d.config_dirty(cx);
            if done && shell.settings.dialog {
                let project = d.id.clone();
                super::dialog::drop_dialog(shell);
                crate::screens::projects::show_changed(shell, &project, window, cx);
            }
            cx.notify();
        },
    );
}

fn on_saved(
    d: &mut Detail,
    outcome: ClientResult<WriteOutcome<Saved>>,
    file: ClientResult<ProjectConfigFile>,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    match outcome {
        Ok(WriteOutcome::Saved(saved)) => {
            d.saved_at = Some(Instant::now());
            d.warnings = saved.warnings;
            if let Ok(file) = file {
                let mode = d.mode;
                d.take_config(&file, window, cx);
                // The prompt keeps what is being typed in it.
                let mut kept = file;
                if let Some(old) = &d.file {
                    kept.prompt = old.prompt.clone();
                }
                d.file = Some(kept);
                d.mode = mode;
            }
        }
        Ok(WriteOutcome::Conflict { current_hash }) => {
            d.conflict = Some(Conflict {
                current: current_hash,
            })
        }
        Ok(WriteOutcome::Invalid(diagnostics)) => {
            if d.mode == ViewMode::Yaml {
                view_switch::show_diagnostics(&d.yaml, &diagnostics, cx);
            }
            d.diagnostics = diagnostics;
        }
        Err(e) => d.error = Some(e.to_string()),
    }
}

/// Puts the file on disk in the fields, dropping the edits.
pub(super) fn reload(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    if let Some(d) = shell.settings.detail.as_mut() {
        d.conflict = None;
        d.prompt_conflict = None;
    }
    read_project(shell, true, window, cx);
}

pub(super) fn cancel_edits(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let Some(d) = shell.settings.detail.as_mut() else {
        return;
    };
    if let Some(file) = d.file.clone() {
        d.take_config(&file, window, cx);
        d.warnings.clear();
    }
    cx.notify();
}

pub(super) fn switch_view(
    shell: &mut Shell,
    mode: ViewMode,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    let Some(d) = shell.settings.detail.as_mut() else {
        return;
    };
    let Some(file) = d.file.clone() else {
        return;
    };
    match mode {
        ViewMode::Yaml => {
            let Some(draft) = d.form.draft(cx) else {
                return; // a field says what to fix first
            };
            let (text, generated) = if draft == file.config {
                (file.text.clone(), false)
            } else {
                (serde_yaml_ng::to_string(&draft).unwrap_or_default(), true)
            };
            d.yaml.update(cx, |s, cx| s.set_value(text, window, cx));
            d.yaml_generated = generated;
            d.mode = ViewMode::Yaml;
            view_switch::show_diagnostics(&d.yaml, &d.diagnostics, cx);
        }
        ViewMode::Form => {
            let text = d.yaml.read(cx).value().to_string();
            match serde_yaml_ng::from_str::<ProjectConfigDraft>(&text) {
                Ok(draft) => {
                    d.form.fill(&draft, window, cx);
                    d.yaml_error = None;
                    d.mode = ViewMode::Form;
                }
                Err(e) => {
                    let line = e.location().map(|l| l.line()).unwrap_or_default();
                    d.yaml_error = Some(if line > 0 {
                        trf(
                            "ui.project.yaml_parse_line",
                            &[("line", line.to_string()), ("reason", e.to_string())],
                        )
                        .to_string()
                    } else {
                        trf("ui.project.yaml_parse", &[("reason", e.to_string())]).to_string()
                    });
                }
            }
        }
    }
    cx.notify();
}

pub(super) fn save_prompt(
    shell: &mut Shell,
    over: Option<Option<String>>,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    let Some(d) = shell.settings.detail.as_mut() else {
        return;
    };
    let Some(file) = &d.file else {
        return;
    };
    let hash = over.unwrap_or_else(|| file.prompt.hash.clone());
    let text = d.prompt.read(cx).value().to_string();
    let project = d.id.clone();
    d.prompt_saving = true;
    d.prompt_error = None;
    cx.notify();
    shell.call(
        window,
        cx,
        move |client| {
            let outcome = client.save_project_prompt(&project, hash.as_deref(), &text);
            Ok((outcome, client.project_config(&project)))
        },
        |shell, (outcome, file), _, cx| {
            let Some(d) = shell.settings.detail.as_mut() else {
                return;
            };
            d.prompt_saving = false;
            match outcome {
                Ok(WriteOutcome::Saved(_)) => {
                    d.prompt_saved_at = Some(Instant::now());
                    d.prompt_conflict = None;
                    if let (Ok(new), Some(old)) = (file, d.file.as_mut()) {
                        old.prompt = new.prompt;
                    }
                }
                Ok(WriteOutcome::Conflict { current_hash }) => {
                    d.prompt_conflict = Some(Conflict {
                        current: current_hash,
                    })
                }
                Ok(WriteOutcome::Invalid(diags)) => {
                    d.prompt_error = diags.first().map(|d| d.text())
                }
                Err(e) => d.prompt_error = Some(e.to_string()),
            }
            cx.notify();
        },
    );
}

pub(super) fn cancel_prompt(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    if let Some(d) = shell.settings.detail.as_mut()
        && let Some(file) = d.file.clone()
    {
        d.take_prompt(&file, window, cx);
    }
    cx.notify();
}
