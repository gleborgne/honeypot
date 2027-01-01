//! The page of the open file: its head, banners and views, the problems and the flow summary.

use gpui_kit::component::input::Editor;
use gpui_kit::*;
use honeypot_config::model::Step;

use super::new_delete::{ask_delete, open_new};
use super::opening::{go_on, request};
use super::saving::{overwrite, reread, save};
use super::step_cards::{form_view, kind_look};
use super::views::switch_view;
use crate::app::Shell;
use crate::screens::catalog_kit::*;
use honeypot_ui::components::*;
use honeypot_ui::i18n::tr;
use honeypot_ui::theme::{self, c};
use honeypot_view::catalog_draft as draft;

pub(super) fn detail(shell: &mut Shell, dirty: bool, cx: &mut Context<Shell>) -> AnyElement {
    // Once saved, nothing holds the person here: the question has no object left.
    if !dirty {
        shell.orchestrations.pending = None;
    }
    let pending = shell.orchestrations.pending.clone();
    let agents = shell.orchestrations.agents.clone();
    let others: Vec<String> = shell
        .orchestrations
        .list
        .iter()
        .map(|o| o.id.clone())
        .collect();
    let Some(d) = shell.orchestrations.doc.as_ref() else {
        return div().into_any_element();
    };
    let doc = &d.doc;
    let form_errors = d.form.as_ref().map(|f| f.errors(cx)).unwrap_or_default();
    let blocked = match doc.view {
        ViewMode::Form => !form_errors.is_empty(),
        ViewMode::Yaml => doc.problems.iter().any(|p| !p.warning),
    };
    let (save_btn, usable) = save_button("orch-save", dirty, doc.saving, blocked);
    let save_btn = if usable {
        save_btn.on_click(cx.listener(|this, _, window, cx| save(this, window, cx)))
    } else {
        save_btn
    };
    let path = doc.path.display().to_string();
    let name = doc.name.clone();
    let actions = div()
        .flex()
        .items_center()
        .gap_1()
        .flex_none()
        .child(
            icon_button(
                "orch-duplicate",
                AppIcon::Duplicate,
                tr("ui.catalog.duplicate"),
                IconBtnKind::Ghost,
            )
            .on_click(cx.listener(move |this, _, window, cx| {
                open_new(this, Some(name.clone()), window, cx)
            })),
        )
        .child(
            icon_button(
                "orch-open-editor",
                AppIcon::OpenTask,
                tr("ui.agents.open_editor"),
                IconBtnKind::Ghost,
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                if let Err(reason) = crate::editor::open(&path) {
                    this.store.error = Some(reason.into());
                }
                cx.notify();
            })),
        )
        .child(
            icon_button(
                "orch-delete",
                AppIcon::Trash,
                tr("ui.catalog.delete.action"),
                IconBtnKind::Danger,
            )
            .on_click(cx.listener(|this, _, _, cx| ask_delete(this, cx))),
        );
    let save_bar = div()
        .flex()
        .items_center()
        .gap_2()
        .children(save_status(
            dirty,
            doc.saved,
            match doc.view {
                ViewMode::Form => form_errors.len(),
                ViewMode::Yaml => doc.problems.iter().filter(|p| !p.warning).count(),
            },
        ))
        .child(if dirty && !doc.saving {
            icon_button(
                "orch-discard",
                AppIcon::Rollback,
                tr("ui.catalog.discard"),
                IconBtnKind::Ghost,
            )
            .on_click(
                cx.listener(|this, _, window, cx| request(this, Pending::Discard, window, cx)),
            )
        } else {
            icon_button_disabled("orch-discard", AppIcon::Rollback, tr("ui.catalog.discard"))
        })
        .child(save_btn);

    let head = editor_head(
        icon_badge(
            AppIcon::Workflow,
            theme::KIND_QUESTION_BG,
            theme::RUNNING_TEXT,
        ),
        doc.name.clone(),
        doc_meta(doc),
        used_by_row(
            "ui.catalog.used_by.label_feminine",
            &doc.used_by,
            &doc.tasks,
        ),
        actions,
        save_bar,
        1180.,
    );
    let mut page = div()
        .w_full()
        .max_w(px(1180.))
        .flex()
        .flex_col()
        .gap_4()
        .p_6();

    let notice = pending.as_ref().map(|pending| {
        pending_banner(
            &doc.name,
            pending,
            |this, window, cx| {
                if let Some(next) = this.orchestrations.pending.take() {
                    go_on(this, next, window, cx);
                }
            },
            |this, _, cx| {
                this.orchestrations.pending = None;
                cx.notify();
            },
            cx,
        )
    });
    if let Some(conflict) = &doc.conflict {
        page = page.child(conflict_banner(
            conflict.is_none(),
            |this, window, cx| {
                if let Some(d) = this.orchestrations.doc.as_mut() {
                    d.doc.conflict = None;
                    d.doc.saved = false;
                }
                reread(this, window, cx);
            },
            overwrite,
            cx,
        ));
    }

    page = page.child(
        // Not stretched by the column of the page.
        div()
            .flex()
            .child(view_switch("orch-view", doc.view, cx, switch_view)),
    );

    // The flow: the editor's steps, or the YAML text's when it reads.
    let steps = match (&doc.view, &d.form) {
        (ViewMode::Form, Some(form)) => Some(form.def(cx).steps),
        _ => draft::parse_orchestration(&doc.text(cx))
            .ok()
            .map(|o| o.steps),
    };
    let flow = flow_column(steps.as_deref(), cx);

    let main = match doc.view {
        ViewMode::Form => match &d.form {
            Some(form) => {
                let mut main = div().flex().flex_col().gap_4();
                if draft::has_comments(&doc.base_text) {
                    main = main.child(quiet_line(tr("ui.catalog.comments_kept")));
                }
                if !form.base.overrides.is_empty()
                    || !form.base.inputs.is_empty()
                    || !form.base.outputs.is_empty()
                {
                    main = main.child(quiet_line(tr("ui.catalog.orch.yaml_only")));
                }
                if !doc.problems.is_empty() {
                    main = main.child(problems(&doc.problems, cx));
                }
                main.child(form_view(
                    form,
                    &doc.name,
                    &agents,
                    &others,
                    &form_errors,
                    cx,
                ))
            }
            None => div(),
        },
        ViewMode::Yaml => {
            let mut main = div().flex().flex_col().gap_3();
            if d.form.is_none() {
                main = main.child(quiet_line(tr("ui.catalog.form_unavailable")));
            }
            main = main.child(
                div()
                    .rounded(theme::radius())
                    .overflow_hidden()
                    .child(Editor::new(&doc.yaml).h(px(520.)).bordered(true)),
            );
            if doc.problems.is_empty() {
                main.child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1p5()
                        .text_size(theme::text_meta())
                        .text_color(c(theme::SUCCESS_TEXT))
                        .child(icon(AppIcon::CircleCheck, ICON_SMALL))
                        .child(tr("ui.catalog.yaml_ok")),
                )
            } else {
                main.child(problems(&doc.problems, cx))
            }
        }
    };
    let main = div().flex_1().min_w_0().child(main);
    let view = std::mem::discriminant(&doc.view);
    page = page.child(
        div()
            .flex()
            .items_start()
            .gap_5()
            .child((shell.veils).turning("orch-shows", view, theme::BG, main))
            .child(flow),
    );
    editor_frame("orch-page", head, notice, page)
}

pub(super) fn problems(list: &[Problem], cx: &mut Context<Shell>) -> Div {
    problem_list(
        "orch-problem",
        list,
        |this, line, column, window, cx| {
            if let Some(d) = this.orchestrations.doc.as_mut() {
                if d.doc.view == ViewMode::Form {
                    switch_view(this, ViewMode::Yaml, window, cx);
                }
                if let Some(d) = this.orchestrations.doc.as_mut() {
                    d.doc.go_to(line, column, window, cx);
                }
            }
            cx.notify();
        },
        cx,
    )
}

/// The steps in order, as a vertical flow; loops show their inner steps indented.
fn flow_column(steps: Option<&[Step]>, _cx: &mut Context<Shell>) -> Div {
    let mut column = div()
        .w(relative(0.3))
        .min_w(px(220.))
        .max_w(px(320.))
        .flex_none()
        .flex()
        .flex_col()
        .gap_2()
        .p_4()
        .rounded(theme::radius())
        .border_1()
        .border_color(c(theme::BORDER))
        .bg(c(theme::SURFACE_SOFT))
        .child(section_label(tr("ui.catalog.orch.flow")));
    match steps {
        None => column.child(muted(tr("ui.catalog.orch.flow_unavailable"))),
        Some([]) => column.child(muted(tr("ui.catalog.step.none"))),
        Some(steps) => {
            for (ix, step) in draft::flow(steps).iter().enumerate() {
                if ix > 0 {
                    column = column.child(
                        div()
                            .ml(px(13.))
                            .w(px(1.))
                            .h(px(10.))
                            .bg(c(theme::BORDER_STRONG)),
                    );
                }
                column = column.child(flow_item(step));
            }
            column
        }
    }
}

fn flow_item(step: &draft::FlowStep) -> Div {
    let (glyph, bg, fg) = kind_look(step.kind);
    let detail = if step.detail.is_empty() {
        tr(step.kind.key()).to_string()
    } else {
        format!("{} · {}", tr(step.kind.key()), step.detail)
    };
    let mut item = div().flex().flex_col().gap_1().child(
        div()
            .flex()
            .items_center()
            .gap_2()
            .min_w_0()
            .child(icon_badge(glyph, bg, fg))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .min_w_0()
                    .child(
                        div()
                            .truncate()
                            .font_weight(FontWeight::MEDIUM)
                            .child(step.id.clone()),
                    )
                    .child(
                        div()
                            .truncate()
                            .text_size(theme::text_meta())
                            .text_color(c(theme::TEXT_SUBTLE))
                            .child(detail),
                    ),
            ),
    );
    if !step.inner.is_empty() {
        let mut inner = div()
            .ml(px(13.))
            .pl_3()
            .border_l_1()
            .border_color(c(theme::BORDER_STRONG))
            .flex()
            .flex_col()
            .gap_2();
        for child in &step.inner {
            inner = inner.child(flow_item(child));
        }
        item = item.child(inner);
    }
    item
}
