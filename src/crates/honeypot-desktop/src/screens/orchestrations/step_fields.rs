//! The fields of one step, by kind.

use gpui_kit::component::input::Input;
use gpui_kit::*;
use honeypot_config::model::{ActionKind, GateKind, Step};

use super::form::{StepRow, step_mut};
use crate::app::Shell;
use crate::screens::catalog_kit::*;
use honeypot_ui::i18n::{tr, trf};
use honeypot_ui::theme::{self, c};
use honeypot_view::catalog_draft::{self as draft, ErrorChoice, StepType};

/// A row of chips, one per value, the current one selected.
fn chips<T: Clone + PartialEq + 'static>(
    id: &str,
    values: Vec<(T, SharedString)>,
    current: &T,
    set: fn(&mut StepRow, T),
    ix: usize,
    cx: &mut Context<Shell>,
) -> Div {
    let mut row = div().flex().flex_wrap().gap_1p5();
    for (n, (value, label)) in values.into_iter().enumerate() {
        let selected = value == *current;
        row = row.child(
            pick(
                SharedString::from(format!("{id}-{ix}-{n}")),
                label,
                selected,
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                if let Some(step) = step_mut(this, ix) {
                    set(step, value.clone());
                }
                cx.notify();
            })),
        );
    }
    row
}

fn names_with(list: &[String], current: &str) -> Vec<(String, SharedString)> {
    let mut names: Vec<String> = list.to_vec();
    if !current.is_empty() && !names.iter().any(|n| n == current) {
        names.push(current.to_owned());
    }
    names.into_iter().map(|n| (n.clone(), n.into())).collect()
}

#[allow(clippy::too_many_arguments)]
pub(super) fn step_fields(
    ix: usize,
    row: &StepRow,
    ids: &[String],
    name: &str,
    agents: &[String],
    orchestrations: &[String],
    cx: &mut Context<Shell>,
) -> Div {
    let kinds = draft::STEP_TYPES
        .iter()
        .map(|k| (*k, tr(k.key())))
        .collect();
    let mut fields = div()
        .flex()
        .flex_col()
        .gap_3()
        .pt_3()
        .border_t_1()
        .border_color(c(theme::BORDER))
        .child(field(
            tr("ui.catalog.step.kind"),
            None,
            chips("orch-kind", kinds, &row.kind, |s, v| s.kind = v, ix, cx),
        ))
        .child(field(
            tr("ui.catalog.step.id"),
            Some(tr("ui.catalog.step.id_hint")),
            Input::new(&row.id),
        ));
    let files = |fields: Div, show: bool| {
        let label = if show {
            "ui.catalog.step.show"
        } else {
            "ui.catalog.step.input"
        };
        let mut f = fields.child(div().flex().gap_3().child(div().flex_1().child(field(
            tr(label),
            Some(tr("ui.catalog.step.files_hint")),
            Input::new(&row.input),
        ))));
        if !show {
            f = f.child(field(
                tr("ui.catalog.step.output"),
                Some(tr("ui.catalog.step.files_hint")),
                Input::new(&row.output),
            ));
        }
        f
    };
    match row.kind {
        StepType::Agent => {
            fields = fields.child(field(
                tr("ui.catalog.step.agent"),
                None,
                chips(
                    "orch-agent",
                    names_with(agents, &row.target),
                    &row.target,
                    |s, v| s.target = v,
                    ix,
                    cx,
                ),
            ));
            fields = files(fields, false);
        }
        StepType::Supervised => {
            fields = fields.child(field(
                tr("ui.catalog.step.supervisor"),
                None,
                chips(
                    "orch-supervisor",
                    names_with(agents, &row.target),
                    &row.target,
                    |s, v| s.target = v,
                    ix,
                    cx,
                ),
            ));
            let mut allowed = div().flex().flex_wrap().gap_1p5();
            let mut names: Vec<String> = agents.to_vec();
            for extra in &row.allowed {
                if !names.contains(extra) {
                    names.push(extra.clone());
                }
            }
            for (n, agent) in names.into_iter().enumerate() {
                let on = row.allowed.contains(&agent);
                allowed = allowed.child(
                    pick(
                        SharedString::from(format!("orch-allowed-{ix}-{n}")),
                        agent.clone(),
                        on,
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(step) = step_mut(this, ix) {
                            if let Some(at) = step.allowed.iter().position(|a| *a == agent) {
                                step.allowed.remove(at);
                            } else {
                                step.allowed.push(agent.clone());
                            }
                        }
                        cx.notify();
                    })),
                );
            }
            fields = fields
                .child(field(
                    tr("ui.catalog.step.allowed"),
                    Some(tr("ui.catalog.step.allowed_hint")),
                    allowed,
                ))
                .child(field(
                    tr("ui.catalog.step.max_agents"),
                    Some(tr("ui.catalog.step.max_agents_hint")),
                    div().w(px(120.)).child(Input::new(&row.number)),
                ));
            fields = files(fields, false);
        }
        StepType::HumanGate => {
            let gates = vec![
                (GateKind::Review, tr("ui.catalog.step.gate_review")),
                (GateKind::Question, tr("ui.catalog.step.gate_question")),
            ];
            fields = fields.child(field(
                tr("ui.catalog.step.gate"),
                None,
                chips("orch-gate", gates, &row.gate, |s, v| s.gate = v, ix, cx),
            ));
            fields = files(fields, true);
            let mut targets = vec![(None, tr("ui.catalog.step.reject_stop"))];
            let own = ids.get(ix).cloned().unwrap_or_default();
            for other in ids.iter().filter(|i| **i != own && !i.is_empty()) {
                targets.push((
                    Some(other.clone()),
                    trf("ui.catalog.step.reject_goto", &[("step", other.clone())]),
                ));
            }
            fields = fields.child(field(
                tr("ui.catalog.step.on_reject"),
                None,
                chips(
                    "orch-reject",
                    targets,
                    &row.on_reject,
                    |s, v| s.on_reject = v,
                    ix,
                    cx,
                ),
            ));
            if row.on_reject.is_some() {
                let rollback = vec![
                    (false, tr("ui.catalog.step.rollback_off")),
                    (true, tr("ui.catalog.step.rollback_on")),
                ];
                fields = fields.child(field(
                    tr("ui.catalog.step.rollback"),
                    None,
                    chips(
                        "orch-rollback",
                        rollback,
                        &row.rollback,
                        |s, v| s.rollback = v,
                        ix,
                        cx,
                    ),
                ));
            }
        }
        StepType::Loop => {
            let inner = match &row.original {
                Some(Step::Loop(l)) => l.steps.len(),
                _ => 0,
            };
            fields = fields
                .child(field(
                    tr("ui.catalog.step.max_iterations"),
                    None,
                    div().w(px(120.)).child(Input::new(&row.number)),
                ))
                .child(quiet_line(trf(
                    "ui.catalog.step.loop_yaml",
                    &[("count", inner.to_string())],
                )));
        }
        StepType::Action => {
            let actions = draft::ACTIONS
                .iter()
                .map(|a| (*a, tr(draft::action_key(*a))))
                .collect();
            fields = fields.child(field(
                tr("ui.catalog.step.action"),
                None,
                chips(
                    "orch-action",
                    actions,
                    &row.action,
                    |s, v| s.action = v,
                    ix,
                    cx,
                ),
            ));
            if row.action == ActionKind::RunCommand {
                fields = fields.child(field(
                    tr("ui.catalog.step.command"),
                    None,
                    Input::new(&row.command),
                ));
            }
            if matches!(
                row.action,
                ActionKind::GitPush | ActionKind::CreatePr | ActionKind::WaitCi
            ) {
                fields = fields.child(field(
                    tr("ui.catalog.step.repo"),
                    Some(tr("ui.catalog.step.repo_hint")),
                    Input::new(&row.repo),
                ));
            }
        }
        StepType::Orchestration => {
            let list: Vec<String> = orchestrations
                .iter()
                .filter(|o| *o != name)
                .cloned()
                .collect();
            fields = fields.child(field(
                tr("ui.catalog.step.use"),
                Some(tr("ui.catalog.step.use_hint")),
                chips(
                    "orch-use",
                    names_with(&list, &row.target),
                    &row.target,
                    |s, v| s.target = v,
                    ix,
                    cx,
                ),
            ));
        }
    }
    let on_error = vec![
        (ErrorChoice::AskHuman, tr("ui.catalog.step.error_ask")),
        (ErrorChoice::Retry, tr("ui.catalog.step.error_retry")),
        (ErrorChoice::Goto, tr("ui.catalog.step.error_goto")),
    ];
    let mut error_control = div().flex().items_center().gap_3().child(chips(
        "orch-error",
        on_error,
        &row.on_error,
        |s, v| s.on_error = v,
        ix,
        cx,
    ));
    if row.on_error != ErrorChoice::AskHuman {
        error_control =
            error_control.child(div().w(px(160.)).child(Input::new(&row.on_error_value)));
    }
    fields.child(field(
        tr("ui.catalog.step.on_error"),
        Some(tr(match row.on_error {
            ErrorChoice::AskHuman => "ui.catalog.step.error_ask_hint",
            ErrorChoice::Retry => "ui.catalog.step.error_retry_hint",
            ErrorChoice::Goto => "ui.catalog.step.error_goto_hint",
        })),
        error_control,
    ))
}
