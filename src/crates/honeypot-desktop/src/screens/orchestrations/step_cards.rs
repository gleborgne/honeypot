//! The step editor's view: one card per step.

use gpui_kit::component::input::Textarea;
use gpui_kit::*;

use super::form::{OrchForm, StepRow, add_step, form_mut, move_step, remove_step};
use super::step_fields::step_fields;
use crate::app::Shell;
use crate::dictation;
use crate::screens::catalog_kit::*;
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trn};
use honeypot_ui::theme::{self, c};
use honeypot_view::catalog_draft::{self as draft, StepType};

/// Icon and colors of a kind of step.
pub(super) fn kind_look(kind: StepType) -> (AppIcon, theme::Color, theme::Color) {
    match kind {
        StepType::Agent => (AppIcon::Agent, theme::RUNNING_BG, theme::RUNNING_TEXT),
        StepType::HumanGate => (
            AppIcon::HumanGate,
            theme::KIND_REVIEW_BG,
            theme::KIND_REVIEW_TEXT,
        ),
        StepType::Supervised => (AppIcon::Supervised, theme::SUCCESS_BG, theme::SUCCESS_TEXT),
        StepType::Loop => (
            AppIcon::Loop,
            theme::KIND_LOOP_BG,
            theme::ACCENT_TEXT_ON_SOFT,
        ),
        StepType::Action => (
            AppIcon::Action,
            theme::SURFACE_MUTED,
            theme::TEXT_STRONG_MUTED,
        ),
        StepType::Orchestration => (
            AppIcon::Workflow,
            theme::KIND_QUESTION_BG,
            theme::RUNNING_TEXT,
        ),
    }
}

pub(super) fn form_view(
    form: &OrchForm,
    name: &str,
    agents: &[String],
    orchestrations: &[String],
    errors: &[(usize, SharedString)],
    cx: &mut Context<Shell>,
) -> Div {
    let ids = form.ids(cx);
    let about = form_section(
        tr("ui.catalog.orch.section_about"),
        field(
            tr("ui.catalog.orch.description"),
            Some(tr("ui.catalog.orch.description_hint")),
            dictation::beside(&form.description, Textarea::new(&form.description), cx),
        ),
    );
    let mut list = div().flex().flex_col().gap_2();
    if form.steps.is_empty() {
        list = list.child(muted(tr("ui.catalog.step.none")));
    }
    let count = form.steps.len();
    for (ix, row) in form.steps.iter().enumerate() {
        let error = errors
            .iter()
            .find(|(i, _)| *i == ix)
            .map(|(_, e)| e.clone());
        let open = form.selected == Some(ix);
        list = list.child(step_card(
            ix,
            count,
            row,
            open,
            error,
            &ids,
            name,
            agents,
            orchestrations,
            cx,
        ));
    }
    list = list.child(
        div()
            .id("orch-step-add")
            .flex()
            .items_center()
            .justify_center()
            .gap_2()
            .py_2()
            .rounded(theme::radius_small())
            .border_1()
            .border_dashed()
            .border_color(c(theme::BORDER_STRONG))
            .text_color(c(theme::TEXT_STRONG_MUTED))
            .cursor_pointer()
            .role(Role::Button)
            .aria_label(tr("ui.catalog.step.add"))
            .tab_index(0)
            .focus_visible(theme::focus_ring)
            .hover(|s| s.bg(c(theme::SURFACE_MUTED)))
            .child(icon(AppIcon::Plus, ICON_SMALL))
            .child(tr("ui.catalog.step.add"))
            .on_click(cx.listener(|this, _, window, cx| add_step(this, window, cx))),
    );
    div()
        .flex()
        .flex_col()
        .gap_4()
        .child(about)
        .child(form_section(
            trn("ui.catalog.orch.steps_count", count),
            list,
        ))
}

#[allow(clippy::too_many_arguments)]
fn step_card(
    ix: usize,
    count: usize,
    row: &StepRow,
    open: bool,
    error: Option<SharedString>,
    ids: &[String],
    name: &str,
    agents: &[String],
    orchestrations: &[String],
    cx: &mut Context<Shell>,
) -> Stateful<Div> {
    let (glyph, bg, fg) = kind_look(row.kind);
    let id = row.id_value(cx);
    let summary = match row.kind {
        StepType::Agent | StepType::Supervised | StepType::Orchestration => {
            format!("{} · {}", tr(row.kind.key()), row.target)
        }
        StepType::Action => format!(
            "{} · {}",
            tr(row.kind.key()),
            tr(draft::action_key(row.action))
        ),
        _ => tr(row.kind.key()).to_string(),
    };
    let tools = div()
        .flex()
        .items_center()
        .gap_0p5()
        .flex_none()
        .child(if ix > 0 {
            icon_button(
                SharedString::from(format!("orch-step-up-{ix}")),
                AppIcon::MoveUp,
                tr("ui.catalog.step.up"),
                IconBtnKind::Ghost,
            )
            .on_click(cx.listener(move |this, _, _, cx| move_step(this, ix, false, cx)))
        } else {
            icon_button_disabled(
                SharedString::from(format!("orch-step-up-{ix}")),
                AppIcon::MoveUp,
                tr("ui.catalog.step.up"),
            )
        })
        .child(if ix + 1 < count {
            icon_button(
                SharedString::from(format!("orch-step-down-{ix}")),
                AppIcon::MoveDown,
                tr("ui.catalog.step.down"),
                IconBtnKind::Ghost,
            )
            .on_click(cx.listener(move |this, _, _, cx| move_step(this, ix, true, cx)))
        } else {
            icon_button_disabled(
                SharedString::from(format!("orch-step-down-{ix}")),
                AppIcon::MoveDown,
                tr("ui.catalog.step.down"),
            )
        })
        .child(
            icon_button(
                SharedString::from(format!("orch-step-remove-{ix}")),
                AppIcon::Trash,
                tr("ui.catalog.step.remove"),
                IconBtnKind::Danger,
            )
            .on_click(cx.listener(move |this, _, _, cx| remove_step(this, ix, cx))),
        );
    let head =
        div()
            .id(SharedString::from(format!("orch-step-head-{ix}")))
            .role(Role::Button)
            .aria_label(if id.is_empty() {
                tr("ui.catalog.step.unnamed")
            } else {
                id.clone().into()
            })
            .aria_expanded(open)
            .tab_index(0)
            .focus_visible(theme::focus_ring)
            .rounded(theme::radius_small())
            .flex()
            .items_center()
            .gap_2()
            .min_w_0()
            .flex_1()
            .cursor_pointer()
            .child(
                div()
                    .w(px(18.))
                    .flex_none()
                    .text_size(theme::text_meta())
                    .text_color(c(theme::TEXT_SUBTLE))
                    .child(format!("{}", ix + 1)),
            )
            .child(icon_badge(glyph, bg, fg))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .min_w_0()
                    .child(div().truncate().font_weight(FontWeight::MEDIUM).child(
                        if id.is_empty() {
                            tr("ui.catalog.step.unnamed").to_string()
                        } else {
                            id
                        },
                    ))
                    .child(
                        div()
                            .truncate()
                            .text_size(theme::text_meta())
                            .text_color(c(theme::TEXT_SUBTLE))
                            .child(summary),
                    ),
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                if let Some(form) = form_mut(this) {
                    form.selected = if form.selected == Some(ix) {
                        None
                    } else {
                        Some(ix)
                    };
                }
                cx.notify();
            }));
    let mut card = div()
        .id(SharedString::from(format!("orch-step-{ix}")))
        .flex()
        .flex_col()
        .gap_3()
        .p_3()
        .rounded(theme::radius())
        .border_1()
        .bg(c(theme::SURFACE))
        .border_color(c(if error.is_some() {
            theme::DANGER_BORDER
        } else if open {
            theme::TEXT
        } else {
            theme::BORDER
        }))
        .child(div().flex().items_center().gap_2().child(head).child(tools));
    if !open {
        if let Some(error) = error {
            card = card.child(field_error(error));
        }
        return card;
    }
    card = card.child(step_fields(ix, row, ids, name, agents, orchestrations, cx));
    if let Some(error) = error {
        card = card.child(field_error(error));
    }
    card
}
