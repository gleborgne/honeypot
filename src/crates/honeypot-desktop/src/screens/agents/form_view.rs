//! The form view of one agent.

use gpui_kit::component::input::{Input, Textarea};
use gpui_kit::*;
use honeypot_config::model::Effort;
use honeypot_core::HarnessKind;

use super::form::AgentForm;
use super::learned::learned_section;
use super::safety::safety_modes;
use crate::app::Shell;
use crate::dictation;
use crate::harness_models;
use crate::screens::catalog_kit::*;
use crate::screens::engine_fields::{ModelPlace, effort_field, model_field};
use crate::screens::pickers::Menu;
use honeypot_client::config::PERMISSION_CATEGORIES;
use honeypot_ui::components::*;
use honeypot_ui::i18n::tr;
use honeypot_ui::theme::{self, c};
use honeypot_view::catalog_draft::{self as draft, PermissionChoice};

pub(super) fn form_view(
    form: &AgentForm,
    name: &str,
    agents: &[String],
    errors: &[(&'static str, SharedString)],
    open: Option<Menu>,
    cx: &mut Context<Shell>,
) -> Div {
    // Harness, model, effort.
    let mut harnesses = div().flex().flex_wrap().gap_1p5();
    let mut offered: Vec<HarnessKind> = draft::HARNESSES.to_vec();
    if !offered.contains(&form.harness) {
        offered.push(form.harness);
    }
    for harness in offered {
        harnesses = harnesses.child(
            pick(
                SharedString::from(format!("agent-harness-{harness}")),
                harness_label(&harness.to_string()),
                form.harness == harness,
            )
            .on_click(cx.listener(move |this, _, window, cx| {
                if let Some(f) = this.agents.doc.as_mut().and_then(|d| d.form.as_mut()) {
                    f.set_harness(harness, window, cx);
                }
                cx.notify();
            })),
        );
    }
    let harness = form.harness.to_string();
    let model = model_field(
        ModelPlace::Agent,
        &harness,
        &form.model,
        open,
        |this, model, window, cx| {
            if let Some(f) = this.agents.doc.as_mut().and_then(|d| d.form.as_mut()) {
                f.set_model(model, window, cx);
            }
        },
        cx,
    );
    let typed = form.model.read(cx).value();
    let efforts = effort_field(
        "agent-effort",
        &harness,
        &typed,
        form.effort.as_ref().map(Effort::as_str),
        false,
        |this, effort, _, cx| {
            if let Some(f) = this.agents.doc.as_mut().and_then(|d| d.form.as_mut()) {
                f.effort = effort.and_then(|e| Effort::new(&e).ok());
            }
            cx.notify();
        },
        cx,
    );
    let command = (form.harness == HarnessKind::Acp).then(|| {
        let mut control = div()
            .flex()
            .flex_col()
            .gap_1p5()
            .child(Input::new(&form.command));
        if let Some((_, error)) = errors.iter().find(|(field, _)| *field == "command") {
            control = control.child(field_error(error.clone()));
        }
        field(
            tr("ui.catalog.agent.command_label"),
            Some(tr("ui.catalog.agent.command_hint")),
            control,
        )
    });
    let model_hint = if harness_models::has_list(&harness) {
        "ui.catalog.agent.model_hint"
    } else {
        "ui.catalog.agent.model_hint_typed"
    };
    let engine = form_section(
        tr("ui.catalog.agent.section_engine"),
        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(field(tr("ui.agents.harness"), None, harnesses))
            .children(command)
            .child(
                div()
                    .flex()
                    .gap_4()
                    .child(div().flex_1().min_w_0().child(field(
                        tr("ui.agents.model"),
                        Some(tr(model_hint)),
                        model,
                    )))
                    .child(div().flex_1().min_w_0().child(field(
                        tr("ui.agents.effort"),
                        Some(tr("ui.catalog.agent.effort_hint")),
                        efforts,
                    ))),
            ),
    );

    let instructions = form_section(
        tr("ui.agents.instructions"),
        field(
            tr("ui.catalog.agent.instructions_label"),
            Some(tr("ui.catalog.agent.instructions_hint")),
            dictation::beside(&form.instructions, Textarea::new(&form.instructions), cx),
        ),
    );

    // Permissions: one row per category.
    let mut rows = div().flex().flex_col().gap_3();
    for (ix, category) in PERMISSION_CATEGORIES.iter().enumerate() {
        let (current, patterns) = &form.permissions[ix];
        let mut choices = div().flex().flex_wrap().gap_1p5();
        for choice in draft::PERMISSION_CHOICES {
            choices = choices.child(
                pick(
                    SharedString::from(format!("agent-perm-{ix}-{}", choice.key())),
                    tr(choice.key()),
                    *current == choice,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    if let Some(f) = this.agents.doc.as_mut().and_then(|d| d.form.as_mut()) {
                        f.permissions[ix].0 = choice;
                    }
                    cx.notify();
                })),
            );
        }
        let mut control = div().flex().flex_col().gap_1p5().child(choices);
        if *current == PermissionChoice::Patterns {
            control = control.child(Input::new(patterns));
        }
        if let Some((_, error)) = errors.iter().find(|(c, _)| c == category) {
            control = control.child(field_error(error.clone()));
        }
        rows = rows.child(
            div()
                .flex()
                .gap_4()
                .child(
                    div()
                        .w(px(190.))
                        .flex_none()
                        .pt(px(5.))
                        .text_size(theme::text_secondary())
                        .text_color(c(theme::TEXT_STRONG_MUTED))
                        .child(tr(draft::category_key(category))),
                )
                .child(div().flex_1().min_w_0().child(control)),
        );
    }
    let permissions = form_section(
        tr("ui.agents.permissions"),
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(muted(tr("ui.catalog.agent.permissions_hint")))
            .child(safety_modes(form, cx))
            .child(
                div()
                    .pt_2()
                    .font_weight(FontWeight::MEDIUM)
                    .child(tr("ui.catalog.safety.details")),
            )
            .child(rows),
    );

    let tools = form_section(
        tr("ui.catalog.agent.section_tools"),
        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(field(
                tr("ui.agents.skills"),
                Some(tr("ui.catalog.agent.skills_hint")),
                Input::new(&form.skills),
            ))
            .child(
                div()
                    .flex()
                    .gap_4()
                    .child(div().flex_1().child(field(
                        tr("ui.agents.tools_allow"),
                        Some(tr("ui.catalog.agent.tools_allow_hint")),
                        Input::new(&form.tools_allow),
                    )))
                    .child(div().flex_1().child(field(
                        tr("ui.agents.tools_deny"),
                        Some(tr("ui.catalog.agent.tools_deny_hint")),
                        Input::new(&form.tools_deny),
                    ))),
            ),
    );

    // Fallback and personal settings.
    let mut fallback = div().flex().flex_wrap().gap_1p5().child(
        pick(
            "agent-fallback-none",
            tr("ui.catalog.agent.no_fallback"),
            form.fallback.is_none(),
        )
        .on_click(cx.listener(|this, _, _, cx| {
            if let Some(f) = this.agents.doc.as_mut().and_then(|d| d.form.as_mut()) {
                f.fallback = None;
            }
            cx.notify();
        })),
    );
    let mut names: Vec<&String> = agents.iter().filter(|n| *n != name).collect();
    names.dedup();
    if let Some(current) = &form.fallback
        && !names.contains(&current)
    {
        names.push(current);
    }
    for (ix, other) in names.into_iter().enumerate() {
        let value = other.clone();
        fallback = fallback.child(
            pick(
                SharedString::from(format!("agent-fallback-{ix}")),
                other.clone(),
                form.fallback.as_ref() == Some(other),
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                if let Some(f) = this.agents.doc.as_mut().and_then(|d| d.form.as_mut()) {
                    f.fallback = Some(value.clone());
                }
                cx.notify();
            })),
        );
    }
    let mut personal = div().flex().gap_1p5();
    for (on, key) in [
        (true, "ui.catalog.agent.user_settings_on"),
        (false, "ui.catalog.agent.user_settings_off"),
    ] {
        personal = personal.child(
            pick(
                SharedString::from(format!("agent-user-settings-{on}")),
                tr(key),
                form.user_settings == on,
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                if let Some(f) = this.agents.doc.as_mut().and_then(|d| d.form.as_mut()) {
                    f.user_settings = on;
                }
                cx.notify();
            })),
        );
    }
    let more = form_section(
        tr("ui.catalog.agent.section_more"),
        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(field(
                tr("ui.agents.fallback"),
                Some(tr("ui.catalog.agent.fallback_hint")),
                fallback,
            ))
            .child(field(
                tr("ui.agents.user_settings"),
                Some(tr("ui.catalog.agent.user_settings_hint")),
                personal,
            )),
    );

    div()
        .flex()
        .flex_col()
        .gap_4()
        .child(engine)
        .child(permissions)
        .children(learned_section(form, cx))
        .child(instructions)
        .child(tools)
        .child(more)
}
