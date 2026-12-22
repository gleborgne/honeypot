//! Creating and deleting an orchestration: the actions and their dialogs.

use gpui_kit::*;
use honeypot_core::ProjectId;

use super::opening::open;
use crate::app::Shell;
use crate::screens::agents::source_choice;
use crate::screens::catalog_kit::*;
use honeypot_client::Scope;
use honeypot_client::config::{
    DeleteOutcome, NewOrchestrationSource, ORCHESTRATION_TEMPLATES, WriteOutcome,
};
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trf};
use honeypot_ui::theme::{self, c};

fn new_dialog_of(shell: &mut Shell) -> Option<&mut NewDialog> {
    shell.orchestrations.new.as_mut()
}

fn template_keys(template: &str) -> (&'static str, &'static str) {
    match template {
        "plan-then-build" => (
            "ui.catalog.template.plan_then_build",
            "ui.catalog.template.plan_then_build_hint",
        ),
        _ => (
            "ui.catalog.template.single_agent",
            "ui.catalog.template.single_agent_hint",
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
        None => NewSource::Template("single-agent".into()),
    };
    let location = match &copy_of {
        Some(_) => shell
            .orchestrations
            .doc
            .as_ref()
            .and_then(|d| d.doc.location.clone()),
        None => shell.project.clone(),
    };
    let mut dialog = NewDialog::new(
        source,
        location,
        tr("ui.catalog.new.orch_placeholder"),
        window,
        cx,
    );
    dialog.agent = shell.orchestrations.agents.first().cloned();
    if let Some(name) = copy_of {
        let suggestion = format!("{name}-2");
        dialog
            .name
            .update(cx, |s, cx| s.set_value(suggestion, window, cx));
    }
    shell.orchestrations.new = Some(dialog);
    cx.notify();
}

fn taken(shell: &Shell) -> Vec<(Option<ProjectId>, String)> {
    shell
        .orchestrations
        .list
        .iter()
        .map(|o| {
            let location = match o.scope {
                Scope::Global => None,
                Scope::Project => shell.project.clone(),
            };
            (location, o.id.clone())
        })
        .collect()
}

fn create(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let taken = taken(shell);
    let from_project = shell
        .orchestrations
        .doc
        .as_ref()
        .and_then(|d| d.doc.location.clone());
    let Some(dialog) = shell.orchestrations.new.as_mut() else {
        return;
    };
    if let Some(problem) = dialog.name_problem(&taken, cx) {
        dialog.error = Some(problem);
        cx.notify();
        return;
    }
    let name = dialog.name_value(cx);
    let source = match &dialog.source {
        NewSource::Template(template) => NewOrchestrationSource::Template {
            template: template.clone(),
            name: name.clone(),
            agent: dialog.agent.clone(),
        },
        NewSource::Copy(from) => NewOrchestrationSource::Duplicate {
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
        move |client| client.create_orchestration(location.as_ref(), &source),
        move |shell, outcome, window, cx| {
            let Some(dialog) = shell.orchestrations.new.as_mut() else {
                return;
            };
            dialog.busy = false;
            match outcome {
                None => {}
                Some(WriteOutcome::Saved(_)) => {
                    shell.orchestrations.new = None;
                    shell.orchestrations.doc = None;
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
    let Some(d) = shell.orchestrations.doc.as_ref() else {
        return;
    };
    shell.orchestrations.delete = Some(DeleteDialog {
        name: d.doc.name.clone(),
        location: d.doc.location.clone(),
        used_by: d.doc.used_by.clone(),
        acknowledged: false,
        busy: false,
    });
    cx.notify();
}

fn confirm_delete(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let Some(dialog) = shell.orchestrations.delete.as_mut() else {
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
        move |client| client.delete_orchestration(&name, location.as_ref(), force),
        |shell, outcome, _, cx| {
            match outcome {
                None => {
                    if let Some(dialog) = shell.orchestrations.delete.as_mut() {
                        dialog.busy = false;
                    }
                }
                Some(DeleteOutcome::Deleted) => {
                    shell.orchestrations.delete = None;
                    shell.orchestrations.doc = None;
                }
                Some(DeleteOutcome::InUse(used_by)) => {
                    if let Some(dialog) = shell.orchestrations.delete.as_mut() {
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
    let agents = shell.orchestrations.agents.clone();
    let open_name = shell
        .orchestrations
        .doc
        .as_ref()
        .map(|d| d.doc.name.clone());
    let Some(dialog) = shell.orchestrations.new.as_ref() else {
        return div().into_any_element();
    };
    let typed = !dialog.name_value(cx).is_empty();
    let problem = if typed {
        dialog.name_problem(&taken, cx)
    } else {
        None
    }
    .or_else(|| dialog.error.clone());

    let mut sources = div().flex().flex_col().gap_1p5();
    for template in ORCHESTRATION_TEMPLATES {
        let (label, hint) = template_keys(template);
        let source = NewSource::Template((*template).to_owned());
        sources = sources.child(source_choice(
            SharedString::from(format!("orch-new-{template}")),
            tr(label),
            tr(hint),
            dialog.source == source,
            source,
            new_dialog_of,
            cx,
        ));
    }
    let copy_target = match &dialog.source {
        NewSource::Copy(name) => Some(name.clone()),
        NewSource::Template(_) => open_name,
    };
    if let Some(from) = copy_target {
        let source = NewSource::Copy(from.clone());
        sources = sources.child(source_choice(
            "orch-new-copy",
            trf("ui.catalog.new.copy_of", &[("name", from)]),
            tr("ui.catalog.new.copy_hint"),
            dialog.source == source,
            source,
            new_dialog_of,
            cx,
        ));
    }

    let mut agent_row = div().flex().flex_wrap().gap_1p5();
    for (n, agent) in agents.iter().enumerate() {
        let value = agent.clone();
        agent_row = agent_row.child(
            pick(
                SharedString::from(format!("orch-new-agent-{n}")),
                agent.clone(),
                dialog.agent.as_ref() == Some(agent),
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                if let Some(d) = this.orchestrations.new.as_mut() {
                    d.agent = Some(value.clone());
                }
                cx.notify();
            })),
        );
    }

    let mut locations = div().flex().flex_wrap().gap_1p5().child(
        pick(
            "orch-new-root",
            tr("ui.catalog.location.root"),
            dialog.location.is_none(),
        )
        .on_click(cx.listener(|this, _, _, cx| {
            if let Some(d) = this.orchestrations.new.as_mut() {
                d.location = None;
            }
            cx.notify();
        })),
    );
    if let Some(project) = project {
        let selected = dialog.location.as_ref() == Some(&project);
        locations = locations.child(
            pick("orch-new-project", location_label(Some(&project)), selected).on_click(
                cx.listener(move |this, _, _, cx| {
                    if let Some(d) = this.orchestrations.new.as_mut() {
                        d.location = Some(project.clone());
                    }
                    cx.notify();
                }),
            ),
        );
    }

    let can_create = problem.is_none() && !dialog.busy;
    let create_btn = button(
        "orch-new-create",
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
    let name_field = div()
        .flex()
        .flex_col()
        .gap_1()
        .child(name_input(dialog, problem.as_ref()))
        .child(match &problem {
            Some(problem) => field_error(problem.clone()),
            None => div()
                .text_size(px(theme::TEXT_META))
                .text_color(c(theme::TEXT_SUBTLE))
                .child(tr("ui.catalog.new.name_hint")),
        });
    let mut panel = div()
        .flex()
        .flex_col()
        .gap_4()
        .child(dialog_header(
            "orch-new-close",
            tr("ui.catalog.orch.new"),
            dialog.busy,
            |this| this.orchestrations.new = None,
            cx,
        ))
        .child(field(tr("ui.catalog.new.name"), None, name_field))
        .child(field(tr("ui.catalog.new.source"), None, sources));
    if matches!(dialog.source, NewSource::Template(_)) && !agents.is_empty() {
        panel = panel.child(field(
            tr("ui.catalog.new.agent"),
            Some(tr("ui.catalog.new.agent_hint")),
            agent_row,
        ));
    }
    let panel = panel
        .child(field(tr("ui.catalog.new.location"), None, locations))
        .child(
            div()
                .flex()
                .justify_end()
                .gap_2()
                .child(
                    button(
                        "orch-new-cancel",
                        tr("ui.common.cancel"),
                        BtnKind::Secondary,
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.orchestrations.new = None;
                        cx.notify();
                    })),
                )
                .child(create_btn),
        );
    crate::screens::catalog_kit::dialog("orch-new-dialog", 560., panel)
}

pub(super) fn delete_dialog(shell: &mut Shell, cx: &mut Context<Shell>) -> AnyElement {
    let Some(d) = shell.orchestrations.delete.as_ref() else {
        return div().into_any_element();
    };
    let force = !d.used_by.is_empty();
    let body = delete_body(
        d,
        "ui.catalog.orch.delete_title",
        |this| this.orchestrations.delete = None,
        |this, _, cx| {
            if let Some(d) = this.orchestrations.delete.as_mut() {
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
    let confirm = button("orch-delete-confirm", label, BtnKind::Danger);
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
                    "orch-delete-cancel",
                    tr("ui.catalog.delete.keep"),
                    BtnKind::Secondary,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.orchestrations.delete = None;
                    cx.notify();
                })),
            )
            .child(confirm),
    );
    dialog("orch-delete-dialog", 520., panel)
}
