//! The page of the open file: its head, banners, views and the notes over the form.

use gpui_kit::component::input::Editor;
use gpui_kit::*;

use super::AgentDoc;
use super::form_view::form_view;
use super::new_delete::{ask_delete, open_new};
use super::opening::{discard, go_on, request};
use super::saving::{overwrite, reread, save};
use super::views::switch_view;
use crate::app::Shell;
use crate::screens::catalog_kit::*;
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trf};
use honeypot_ui::theme::{self, c};
use honeypot_view::catalog_draft as draft;

pub(super) fn detail(shell: &mut Shell, dirty: bool, cx: &mut Context<Shell>) -> AnyElement {
    let health = shell.agents.health.clone();
    // Once saved, nothing holds the person here: the question has no object left.
    if !dirty {
        shell.agents.pending = None;
    }
    let pending = shell.agents.pending.clone();
    let fallbacks: Vec<String> = shell.agents.list.iter().map(|a| a.name.clone()).collect();
    let Some(d) = shell.agents.doc.as_ref() else {
        return div().into_any_element();
    };
    let doc = &d.doc;
    let form_errors = d.form.as_ref().map(|f| f.errors(cx)).unwrap_or_default();
    let blocked = match doc.view {
        ViewMode::Form => !form_errors.is_empty(),
        ViewMode::Yaml => doc.problems.iter().any(|p| !p.warning),
    };
    let (save_btn, usable) = save_button("agent-save", dirty, doc.saving, blocked);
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
        .child(
            icon_button(
                "agent-duplicate",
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
                "agent-open-editor",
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
                "agent-delete",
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
                "agent-discard",
                AppIcon::Rollback,
                tr("ui.catalog.discard"),
                IconBtnKind::Ghost,
            )
            .on_click(
                cx.listener(|this, _, window, cx| request(this, Pending::Discard, window, cx)),
            )
        } else {
            icon_button_disabled("agent-discard", AppIcon::Rollback, tr("ui.catalog.discard"))
        })
        .child(save_btn);

    let mut meta = doc_meta(doc);
    if let Some(form) = &d.form {
        let harness = form.harness.to_string();
        meta = meta.child(
            div()
                .text_color(c(theme::TEXT_STRONG_MUTED))
                .child(harness_label(&harness)),
        );
        let model = form.model.read(cx).value().trim().to_owned();
        if !model.is_empty() {
            meta = meta.child(div().child(model));
        }
        meta = meta.children(harness_health_tag(&harness, &health));
    }

    let head = editor_head(
        icon_badge(AppIcon::Agent, theme::RUNNING_BG, theme::RUNNING_TEXT),
        doc.name.clone(),
        meta,
        used_by_row("ui.catalog.used_by.label", &doc.used_by, &doc.tasks),
        actions,
        save_bar,
        960.,
    );
    let mut page = div()
        .w_full()
        .max_w(px(960.))
        .flex()
        .flex_col()
        .gap_4()
        .p_6();

    let notice = pending.as_ref().map(|pending| {
        pending_banner(
            &doc.name,
            pending,
            |this, window, cx| {
                if let Some(next) = this.agents.pending.take() {
                    if next == Pending::Discard {
                        discard(this, window, cx);
                    } else {
                        if let Pending::Open(_) = next {
                            // Dropped: the list will show the file as it is on disk.
                        }
                        go_on(this, next, window, cx);
                    }
                }
            },
            |this, _, cx| {
                this.agents.pending = None;
                cx.notify();
            },
            cx,
        )
    });
    if let Some(conflict) = &doc.conflict {
        page = page.child(conflict_banner(
            conflict.is_none(),
            |this, window, cx| {
                if let Some(d) = this.agents.doc.as_mut() {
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
            .child(view_switch("agent-view", doc.view, cx, switch_view)),
    );
    let (top, mut page) = (page, div().flex().flex_col().gap_4());

    match doc.view {
        ViewMode::Form => {
            if let Some(form) = &d.form {
                page = page.children(form_notes(d, &doc.base_text));
                page = page.child(form_view(
                    shell,
                    form,
                    &doc.name,
                    &fallbacks,
                    &form_errors,
                    cx,
                ));
            }
        }
        ViewMode::Yaml => {
            if d.form.is_none() {
                page = page.child(quiet_line(tr("ui.catalog.form_unavailable")));
            }
            page = page.child(
                div()
                    .rounded(theme::radius())
                    .overflow_hidden()
                    .child(Editor::new(&doc.yaml).h(px(460.)).bordered(true)),
            );
            if !doc.problems.is_empty() {
                page = page.child(problem_list(
                    "agent-problem",
                    &doc.problems,
                    |this, line, column, window, cx| {
                        if let Some(d) = this.agents.doc.as_mut() {
                            d.doc.go_to(line, column, window, cx);
                        }
                        cx.notify();
                    },
                    cx,
                ));
            } else {
                page = page.child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1p5()
                        .text_size(theme::text_meta())
                        .text_color(c(theme::SUCCESS_TEXT))
                        .child(icon(AppIcon::CircleCheck, ICON_SMALL))
                        .child(tr("ui.catalog.yaml_ok")),
                );
            }
        }
    }
    let view = std::mem::discriminant(&doc.view);
    let page = (shell.veils).turning("agent-shows", view, theme::BG, page);
    editor_frame("agent-page", head, notice, top.child(page))
}

/// Quiet lines over the form: what it cannot show, what a save from it does to comments.
fn form_notes(d: &AgentDoc, base_text: &str) -> Vec<Div> {
    let mut notes = Vec::new();
    if let Some(form) = &d.form
        && !form.base.mcp_servers.is_empty()
    {
        notes.push(quiet_line(tr("ui.catalog.agent.yaml_only")));
    }
    // Agents are saved field by field: the service writes the file again.
    if draft::has_comments(base_text) {
        notes.push(quiet_line(tr("ui.catalog.agent.comments_lost")));
    }
    if !d.unsupported.is_empty() {
        notes.push(quiet_line(trf(
            "ui.agents.unsupported",
            &[("fields", d.unsupported.join(", "))],
        )));
    }
    notes
}
