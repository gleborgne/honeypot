//! The cards of a project page: save bar, conflict, configuration, instructions, agents.

use gpui_kit::component::input::{Editor, Textarea};
use gpui_kit::*;

use super::saving::{cancel_edits, cancel_prompt, reload, save, save_prompt, switch_view};
use super::{Detail, SAVED_FOR, mono_meta};
use crate::app::{Route, Shell};
use crate::dictation;
use crate::screens::project_form::{self, FormTarget, field_error};
use honeypot_client::Scope;
use honeypot_ui::components::*;
use honeypot_ui::i18n::tr;
use honeypot_ui::theme::{self, c};
use honeypot_ui::view_switch::{self, ViewMode};

/// The bar of the configuration: what happened, and Save / Cancel.
fn save_bar(d: &Detail, cx: &mut Context<Shell>) -> Div {
    let dirty = d.config_dirty(cx);
    let mut bar = div().flex().items_center().gap_2().pt_2();
    if d.saving {
        bar = bar.child(muted(tr("ui.project.saving")));
    } else if d.saved_at.is_some_and(|t| t.elapsed() < SAVED_FOR) && !dirty {
        bar = bar.child(
            div()
                .flex()
                .items_center()
                .gap_1()
                .text_size(theme::text_secondary())
                .text_color(c(theme::SUCCESS_TEXT))
                .child(icon(AppIcon::CircleCheck, 14.))
                .child(tr("ui.project.saved")),
        );
    } else if dirty {
        bar = bar.child(muted(tr("ui.project.unsaved")));
    }
    bar = bar.child(div().flex_1());
    let cancel = button("config-cancel", tr("ui.project.cancel"), BtnKind::Secondary);
    let save = button_with_icon(
        "config-save",
        AppIcon::Save,
        tr("ui.project.save"),
        BtnKind::Primary,
    );
    if dirty && !d.saving {
        bar.child(
            cancel.on_click(cx.listener(|this, _, window, cx| cancel_edits(this, window, cx))),
        )
        .child(save.on_click(cx.listener(|this, _, window, cx| self::save(this, None, window, cx))))
    } else {
        bar.child(disabled(cancel)).child(disabled(save))
    }
}

fn conflict_box(
    id: &'static str,
    text: SharedString,
    cx: &mut Context<Shell>,
    on_reload: impl Fn(&mut Shell, &mut Window, &mut Context<Shell>) + 'static,
    on_keep: impl Fn(&mut Shell, &mut Window, &mut Context<Shell>) + 'static,
) -> Div {
    div()
        .flex()
        .flex_col()
        .gap_2()
        .p_3()
        .rounded(theme::radius_small())
        .bg(theme::accent_soft())
        .border_1()
        .border_color(c(theme::ACCENT))
        .child(
            div()
                .flex()
                .items_start()
                .gap_2()
                .child(
                    div().pt(px(2.)).child(
                        icon(AppIcon::Failure, 14.).text_color(c(theme::ACCENT_TEXT_ON_SOFT)),
                    ),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_size(theme::text_secondary())
                        .text_color(c(theme::ACCENT_TEXT_ON_SOFT))
                        .child(text),
                ),
        )
        .child(
            div()
                .flex()
                .gap_2()
                .child(
                    button_with_icon(
                        SharedString::from(format!("{id}-reload")),
                        AppIcon::Refresh,
                        tr("ui.project.conflict_reload"),
                        BtnKind::Secondary,
                    )
                    .on_click(cx.listener(move |this, _, window, cx| on_reload(this, window, cx))),
                )
                .child(
                    button_with_icon(
                        SharedString::from(format!("{id}-keep")),
                        AppIcon::Save,
                        tr("ui.project.conflict_keep"),
                        BtnKind::Secondary,
                    )
                    .on_click(cx.listener(move |this, _, window, cx| on_keep(this, window, cx))),
                ),
        )
}

pub(super) fn config_card(d: &Detail, cx: &mut Context<Shell>) -> Div {
    let head = div()
        .flex()
        .items_center()
        .gap_3()
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .child(section_label(tr("ui.project.config")))
                .child(mono_meta(
                    d.file
                        .as_ref()
                        .map(|f| f.path.display().to_string())
                        .unwrap_or_default(),
                )),
        )
        .child(view_switch::view_switch(
            "project-view",
            d.mode,
            cx,
            switch_view,
        ));
    card()
        .p_5()
        .gap_4()
        .child(head)
        .child(config_fields(d, cx))
        .child(save_bar(d, cx))
}

/// The configuration as it is typed, with what is wrong in it.
pub(super) fn config_fields(d: &Detail, cx: &mut Context<Shell>) -> Div {
    let mut panel = div().flex().flex_col().gap_4();
    if let Some(conflict) = &d.conflict {
        let over = conflict.current.clone();
        panel = panel.child(conflict_box(
            "config-conflict",
            tr("ui.project.conflict"),
            cx,
            reload,
            move |this, window, cx| {
                if let Some(d) = this.settings.detail.as_mut() {
                    d.conflict = None;
                }
                save(this, over.clone(), window, cx)
            },
        ));
    }
    match d.mode {
        ViewMode::Form => {
            panel = panel.child(project_form::render_fields(
                &d.form,
                FormTarget::Edit,
                &d.diagnostics,
                &d.repos,
                cx,
            ));
            let unplaced = project_form::unplaced(&d.diagnostics);
            if !unplaced.is_empty() {
                panel = panel.child(view_switch::diagnostics_list(&unplaced));
            }
        }
        ViewMode::Yaml => {
            if d.yaml_generated {
                panel = panel.child(muted(tr("ui.project.yaml_generated")));
            }
            panel = panel.child(Editor::new(&d.yaml).h(px(380.)));
            if let Some(e) = &d.yaml_error {
                panel = panel.child(field_error(e.clone()));
            }
            if !d.diagnostics.is_empty() {
                panel = panel.child(view_switch::diagnostics_list(&d.diagnostics));
            }
        }
    }
    if !d.warnings.is_empty() {
        panel = panel.child(view_switch::diagnostics_list(&d.warnings));
    }
    if let Some(e) = &d.error {
        panel = panel.child(field_error(e.clone()));
    }
    panel
}

pub(super) fn prompt_card(d: &Detail, cx: &mut Context<Shell>) -> Div {
    let dirty = d.prompt_dirty(cx);
    let mut panel = card().p_5().gap_3().child(
        div()
            .flex()
            .items_center()
            .gap_2()
            .child(icon(AppIcon::FileRead, ICON).text_color(c(theme::TEXT_SUBTLE)))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .child(section_label(tr("ui.project.prompt")))
                    .child(mono_meta(
                        d.file
                            .as_ref()
                            .map(|f| f.prompt.path.display().to_string())
                            .unwrap_or_default(),
                    )),
            ),
    );
    panel = panel.child(muted(tr("ui.project.prompt_help")));
    if let Some(conflict) = &d.prompt_conflict {
        let over = conflict.current.clone();
        panel = panel.child(conflict_box(
            "prompt-conflict",
            tr("ui.project.conflict_prompt"),
            cx,
            reload,
            move |this, window, cx| {
                if let Some(d) = this.settings.detail.as_mut() {
                    d.prompt_conflict = None;
                }
                save_prompt(this, Some(over.clone()), window, cx)
            },
        ));
    }
    panel = panel.child(dictation::beside(&d.prompt, Textarea::new(&d.prompt), cx));
    if let Some(e) = &d.prompt_error {
        panel = panel.child(field_error(e.clone()));
    }
    let mut bar = div().flex().items_center().gap_2();
    if d.prompt_saving {
        bar = bar.child(muted(tr("ui.project.saving")));
    } else if d.prompt_saved_at.is_some_and(|t| t.elapsed() < SAVED_FOR) && !dirty {
        bar = bar.child(
            div()
                .flex()
                .items_center()
                .gap_1()
                .text_size(theme::text_secondary())
                .text_color(c(theme::SUCCESS_TEXT))
                .child(icon(AppIcon::CircleCheck, 14.))
                .child(tr("ui.project.saved")),
        );
    } else if dirty {
        bar = bar.child(muted(tr("ui.project.unsaved")));
    }
    bar = bar.child(div().flex_1());
    let cancel = button("prompt-cancel", tr("ui.project.cancel"), BtnKind::Secondary);
    let save = button_with_icon(
        "prompt-save",
        AppIcon::Save,
        tr("ui.project.prompt_save"),
        BtnKind::Secondary,
    );
    let bar = if dirty && !d.prompt_saving {
        bar.child(
            cancel.on_click(cx.listener(|this, _, window, cx| cancel_prompt(this, window, cx))),
        )
        .child(
            save.on_click(cx.listener(|this, _, window, cx| save_prompt(this, None, window, cx))),
        )
    } else {
        bar.child(disabled(cancel)).child(disabled(save))
    };
    panel.child(bar)
}

/// The agents defined in the folder of the project; `None` when it has none. Those of every
/// project are on the Agents page only.
pub(super) fn project_agents_card(d: &Detail, cx: &mut Context<Shell>) -> Option<Div> {
    let own: Vec<_> = d
        .agents
        .iter()
        .filter(|a| a.scope == Scope::Project)
        .collect();
    if own.is_empty() {
        return None;
    }
    let mut panel = card().p_5().gap_2().child(
        div()
            .flex()
            .items_center()
            .gap_2()
            .child(icon(AppIcon::Agent, ICON).text_color(c(theme::TEXT_SUBTLE)))
            .child(div().flex_1().child(section_label(tr("ui.project.agents"))))
            .child(
                button_with_icon(
                    "project-agents-manage",
                    AppIcon::External,
                    tr("ui.project.agents_manage"),
                    BtnKind::Ghost,
                )
                .on_click(cx.listener(|this, _, window, cx| this.go(Route::Agents, window, cx))),
            ),
    );
    for agent in own {
        let model = match &agent.model {
            Some(m) => format!("{} · {m}", agent.harness),
            None => agent.harness.clone(),
        };
        panel = panel.child(
            div()
                .flex()
                .items_center()
                .gap_3()
                .py_1()
                .child(
                    div()
                        // Agent ids run long (`security-reviewer-applications`): the model
                        // column has room to give.
                        .w(px(260.))
                        .flex_none()
                        .font_weight(FontWeight::MEDIUM)
                        .overflow_hidden()
                        .text_ellipsis()
                        .whitespace_nowrap()
                        .child(agent.name.clone()),
                )
                .child(
                    div()
                        .flex_1()
                        .text_color(c(theme::TEXT_SUBTLE))
                        .child(model),
                ),
        );
    }
    Some(panel)
}
