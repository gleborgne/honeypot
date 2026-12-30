//! Creating and deleting an agent: the actions and their dialogs.

use gpui_kit::*;
use honeypot_core::ProjectId;

use super::opening::open;
use crate::app::Shell;
use crate::screens::catalog_kit::*;
use honeypot_client::Scope;
use honeypot_client::config::{AGENT_TEMPLATES, DeleteOutcome, NewAgentSource, WriteOutcome};
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trf};
use honeypot_ui::theme::{self, c};

fn template_keys(template: &str) -> (&'static str, &'static str) {
    match template {
        "developer" => (
            "ui.catalog.template.developer",
            "ui.catalog.template.developer_hint",
        ),
        "reviewer" => (
            "ui.catalog.template.reviewer",
            "ui.catalog.template.reviewer_hint",
        ),
        _ => (
            "ui.catalog.template.blank",
            "ui.catalog.template.blank_hint",
        ),
    }
}

// ---------------------------------------------------------------- new and delete

pub(super) fn open_new(
    shell: &mut Shell,
    copy_of: Option<String>,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    let source = match &copy_of {
        Some(name) => NewSource::Copy(name.clone()),
        None => NewSource::Template("blank".into()),
    };
    // A copy goes next to its original; a new file where the filter points.
    let location = match &copy_of {
        Some(_) => shell
            .agents
            .doc
            .as_ref()
            .and_then(|d| d.doc.location.clone()),
        None => shell.project.clone(),
    };
    let dialog = NewDialog::new(
        source,
        location,
        tr("ui.catalog.new.name_placeholder"),
        window,
        cx,
    );
    if let Some(name) = copy_of {
        let suggestion = format!("{name}-2");
        dialog
            .name
            .update(cx, |s, cx| s.set_value(suggestion, window, cx));
    }
    shell.agents.new = Some(dialog);
    cx.notify();
}

/// Names already taken, with where they live.
fn taken(shell: &Shell) -> Vec<(Option<ProjectId>, String)> {
    shell
        .agents
        .list
        .iter()
        .map(|a| {
            let location = match a.scope {
                Scope::Global => None,
                Scope::Project => shell.project.clone(),
            };
            (location, a.name.clone())
        })
        .collect()
}

fn create(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let taken = taken(shell);
    let from_project = shell
        .agents
        .doc
        .as_ref()
        .and_then(|d| d.doc.location.clone());
    let Some(dialog) = shell.agents.new.as_mut() else {
        return;
    };
    if let Some(problem) = dialog.name_problem(&taken, cx) {
        dialog.error = Some(problem);
        cx.notify();
        return;
    }
    let name = dialog.name_value(cx);
    let source = match &dialog.source {
        NewSource::Template(template) => NewAgentSource::Template {
            template: template.clone(),
            name: name.clone(),
        },
        NewSource::Copy(from) => NewAgentSource::Duplicate {
            from: from.clone(),
            from_project,
            name: name.clone(),
        },
    };
    dialog.busy = true;
    dialog.error = None;
    let location = dialog.location.clone();
    call_soft(
        shell,
        window,
        cx,
        move |client| client.create_agent(location.as_ref(), &source),
        move |shell, outcome, window, cx| {
            let Some(dialog) = shell.agents.new.as_mut() else {
                return;
            };
            dialog.busy = false;
            match outcome {
                None => {}
                Some(WriteOutcome::Saved(_)) => {
                    shell.agents.new = None;
                    shell.agents.doc = None;
                    open(shell, name, window, cx);
                }
                Some(WriteOutcome::Conflict { .. }) => {
                    dialog.error = Some(tr("ui.catalog.new.exists").to_string());
                }
                Some(WriteOutcome::Invalid(diagnostics)) => {
                    dialog.error = diagnostics.first().map(|d| d.text());
                }
            }
            cx.notify();
        },
    );
    cx.notify();
}

pub(super) fn ask_delete(shell: &mut Shell, cx: &mut Context<Shell>) {
    let Some(d) = shell.agents.doc.as_ref() else {
        return;
    };
    shell.agents.delete = Some(DeleteDialog {
        name: d.doc.name.clone(),
        location: d.doc.location.clone(),
        used_by: d.doc.used_by.clone(),
        acknowledged: false,
        busy: false,
    });
    cx.notify();
}

fn confirm_delete(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let Some(dialog) = shell.agents.delete.as_mut() else {
        return;
    };
    let force = !dialog.used_by.is_empty();
    if force && !dialog.acknowledged {
        return;
    }
    dialog.busy = true;
    let name = dialog.name.clone();
    let location = dialog.location.clone();
    call_soft(
        shell,
        window,
        cx,
        move |client| client.delete_agent(&name, location.as_ref(), force),
        |shell, outcome, _, cx| {
            match outcome {
                None => {
                    if let Some(dialog) = shell.agents.delete.as_mut() {
                        dialog.busy = false;
                    }
                }
                Some(DeleteOutcome::Deleted) => {
                    shell.agents.delete = None;
                    shell.agents.doc = None;
                }
                // Something started using it meanwhile: show the new list, ask again.
                Some(DeleteOutcome::InUse(used_by)) => {
                    if let Some(dialog) = shell.agents.delete.as_mut() {
                        dialog.busy = false;
                        dialog.used_by = used_by;
                        dialog.acknowledged = false;
                    }
                }
            }
            cx.notify();
        },
    );
    cx.notify();
}

pub(super) fn new_dialog(shell: &mut Shell, cx: &mut Context<Shell>) -> AnyElement {
    let taken = taken(shell);
    let project = shell.project.clone();
    let open_name = shell.agents.doc.as_ref().map(|d| d.doc.name.clone());
    let Some(dialog) = shell.agents.new.as_ref() else {
        return div().into_any_element();
    };
    // The name's problem shows once something is typed, or after "Create".
    let typed = !dialog.name_value(cx).is_empty();
    let problem = if typed {
        dialog.name_problem(&taken, cx)
    } else {
        None
    }
    .or_else(|| dialog.error.clone());

    let mut sources = div().flex().flex_col().gap_1p5();
    for template in AGENT_TEMPLATES {
        let (label, hint) = template_keys(template);
        let selected = dialog.source == NewSource::Template((*template).to_owned());
        sources = sources.child(source_option(
            SharedString::from(format!("agent-new-{template}")),
            tr(label),
            tr(hint),
            selected,
            NewSource::Template((*template).to_owned()),
            cx,
        ));
    }
    let copy_target = match &dialog.source {
        NewSource::Copy(name) => Some(name.clone()),
        NewSource::Template(_) => open_name,
    };
    if let Some(from) = copy_target {
        let selected = dialog.source == NewSource::Copy(from.clone());
        sources = sources.child(source_option(
            "agent-new-copy",
            trf("ui.catalog.new.copy_of", &[("name", from.clone())]),
            tr("ui.catalog.new.copy_hint"),
            selected,
            NewSource::Copy(from),
            cx,
        ));
    }

    let mut locations = div().flex().flex_wrap().gap_1p5().child(
        pick(
            "agent-new-root",
            tr("ui.catalog.location.root"),
            dialog.location.is_none(),
        )
        .on_click(cx.listener(|this, _, _, cx| {
            if let Some(d) = this.agents.new.as_mut() {
                d.location = None;
            }
            cx.notify();
        })),
    );
    if let Some(project) = project {
        let selected = dialog.location.as_ref() == Some(&project);
        locations = locations.child(
            pick(
                "agent-new-project",
                location_label(Some(&project)),
                selected,
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                if let Some(d) = this.agents.new.as_mut() {
                    d.location = Some(project.clone());
                }
                cx.notify();
            })),
        );
    }

    let can_create = problem.is_none() && !dialog.busy;
    let create_btn = button(
        "agent-new-create",
        if dialog.busy {
            tr("ui.catalog.new.creating")
        } else {
            tr("ui.catalog.new.create")
        },
        BtnKind::Primary,
    );
    let create_btn = if can_create {
        create_btn.on_click(cx.listener(|this, _, window, cx| create(this, window, cx)))
    } else {
        disabled(create_btn)
    };
    let mut name_field = div()
        .flex()
        .flex_col()
        .gap_1()
        .child(name_input(dialog, problem.as_ref()));
    name_field = match &problem {
        Some(problem) => name_field.child(field_error(problem.clone())),
        None => name_field.child(
            div()
                .text_size(theme::text_meta())
                .text_color(c(theme::TEXT_SUBTLE))
                .child(tr("ui.catalog.new.name_hint")),
        ),
    };
    let panel = div()
        .flex()
        .flex_col()
        .gap_4()
        .child(dialog_header(
            "agent-new-close",
            tr("ui.catalog.agent.new"),
            dialog.busy,
            |this| this.agents.new = None,
            cx,
        ))
        .child(field(tr("ui.catalog.new.name"), None, name_field))
        .child(field(tr("ui.catalog.new.source"), None, sources))
        .child(field(tr("ui.catalog.new.location"), None, locations))
        .child(
            div()
                .flex()
                .justify_end()
                .gap_2()
                .child(
                    button(
                        "agent-new-cancel",
                        tr("ui.common.cancel"),
                        BtnKind::Secondary,
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.agents.new = None;
                        cx.notify();
                    })),
                )
                .child(create_btn),
        );
    crate::screens::catalog_kit::dialog("agent-new-dialog", 560., panel)
}

fn agent_dialog(shell: &mut Shell) -> Option<&mut NewDialog> {
    shell.agents.new.as_mut()
}

fn source_option(
    id: impl Into<ElementId>,
    title: SharedString,
    hint: SharedString,
    selected: bool,
    source: NewSource,
    cx: &mut Context<Shell>,
) -> Stateful<Div> {
    source_choice(id, title, hint, selected, source, agent_dialog, cx)
}

/// One way to start a new file: a title and a sentence, picked as a whole.
pub(in crate::screens) fn source_choice(
    id: impl Into<ElementId>,
    title: SharedString,
    hint: SharedString,
    selected: bool,
    source: NewSource,
    dialog_of: fn(&mut Shell) -> Option<&mut NewDialog>,
    cx: &mut Context<Shell>,
) -> Stateful<Div> {
    let base = focusable(div().id(id))
        .aria_label(title.clone())
        .aria_toggled(if selected {
            Toggled::True
        } else {
            Toggled::False
        })
        .flex()
        .flex_col()
        .gap_0p5()
        .px_3()
        .py_2()
        .rounded(theme::radius_small())
        .border_1()
        .cursor_pointer()
        .role(Role::RadioButton)
        .child(div().font_weight(FontWeight::MEDIUM).child(title))
        .child(
            div()
                .text_size(theme::text_meta())
                .text_color(c(theme::TEXT_SUBTLE))
                .child(hint),
        )
        .on_click(cx.listener(move |this, _, _, cx| {
            if let Some(d) = dialog_of(this) {
                d.source = source.clone();
                d.error = None;
            }
            cx.notify();
        }));
    if selected {
        base.bg(c(theme::SURFACE_MUTED))
            .border_color(c(theme::TEXT))
    } else {
        base.border_color(c(theme::BORDER_STRONG))
            .hover(|s| s.bg(c(theme::SURFACE_MUTED)))
    }
}

pub(super) fn delete_dialog(shell: &mut Shell, cx: &mut Context<Shell>) -> AnyElement {
    let Some(d) = shell.agents.delete.as_ref() else {
        return div().into_any_element();
    };
    let force = !d.used_by.is_empty();
    let body = delete_body(
        d,
        "ui.catalog.agent.delete_title",
        |this| this.agents.delete = None,
        |this, _, cx| {
            if let Some(d) = this.agents.delete.as_mut() {
                d.acknowledged = !d.acknowledged;
            }
            cx.notify();
        },
        cx,
    );
    let label = match (d.busy, force) {
        (true, _) => tr("ui.catalog.delete.deleting"),
        (false, true) => tr("ui.catalog.delete.force"),
        (false, false) => tr("ui.catalog.delete.confirm"),
    };
    let confirm = button("agent-delete-confirm", label, BtnKind::Danger);
    let confirm = if d.busy || (force && !d.acknowledged) {
        disabled(confirm)
    } else {
        confirm.on_click(cx.listener(|this, _, window, cx| confirm_delete(this, window, cx)))
    };
    let panel = body.child(
        div()
            .flex()
            .justify_end()
            .gap_2()
            .pt_2()
            .child(
                button(
                    "agent-delete-cancel",
                    tr("ui.catalog.delete.keep"),
                    BtnKind::Secondary,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.agents.delete = None;
                    cx.notify();
                })),
            )
            .child(confirm),
    );
    dialog("agent-delete-dialog", 520., panel)
}
