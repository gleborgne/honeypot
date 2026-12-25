//! Parts of the first page: the documents the agents publish, their notes, the linked projects.

use gpui_kit::*;
use jiff::Timestamp;

pub(super) use super::document_items::item_sign;
use super::open_tab;
use super::page_parts::segment_line;
use crate::app::Shell;
use crate::screens::link_picker;
use crate::screens::pickers::Place;
use honeypot_client::Links;
use honeypot_client::board::DocumentSummary;
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trn};
use honeypot_ui::markdown::markdown;
use honeypot_ui::theme::{self, c};
use honeypot_view::board::Row;
use honeypot_view::tabs::Tab;
use honeypot_view::thread::{self as model};

/// "Audit, yesterday at 16:05".
fn signature(document: &DocumentSummary) -> String {
    format!(
        "{}, {}",
        model::author_name(&document.updated_by),
        model::stamp(document.updated_at, Timestamp::now())
    )
}

pub(super) fn heading(text: SharedString) -> Div {
    div()
        .text_size(theme::text_lead())
        .font_weight(FontWeight::SEMIBOLD)
        .child(text)
}

fn section(title: SharedString) -> Div {
    div().flex().flex_col().gap_3().child(heading(title))
}

// ---------------------------------------------------------------- on the first page

/// The documents the agents published, without the one whose text already shows.
pub(super) fn published(
    shell: &Shell,
    shown: Option<&str>,
    cx: &mut Context<Shell>,
) -> Option<Div> {
    let documents = &shell.thread.documents;
    let mut listed = documents
        .iter()
        .filter(|d| Some(d.name.as_str()) != shown)
        .peekable();
    listed.peek()?;
    let mut list = card().overflow_hidden();
    for (ix, document) in listed.enumerate() {
        let line = document_row(document, cx);
        list = list.child(if ix > 0 {
            line.border_t_1().border_color(c(theme::BORDER))
        } else {
            line
        });
    }
    Some(section(tr("ui.thread.documents")).child(list))
}

fn document_row(document: &DocumentSummary, cx: &mut Context<Shell>) -> Stateful<Div> {
    let name = document.name.clone();
    let counts = &document.counts;
    let progress = (counts.total > 0).then(|| {
        let mut text = model::handled_text(counts);
        if counts.verified > 0 {
            text = format!(
                "{text}, {}",
                trn("ui.thread.items.verified_count", counts.verified)
            );
        }
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_x_3()
            .gap_y_1()
            .pt_1p5()
            .children(
                (counts.total <= 30)
                    .then(|| segment_line(&model::item_segments(counts), 18., true)),
            )
            .child(
                div()
                    .text_size(theme::text_secondary())
                    .text_color(c(theme::TEXT_STRONG_MUTED))
                    .child(text),
            )
    });
    focusable(
        div()
            .id(SharedString::from(format!("document-{name}")))
            .flex()
            .items_start()
            .gap(px(14.))
            .px(px(18.))
            .py(px(14.))
            .cursor_pointer()
            .role(Role::Button)
            .aria_label(document.title.clone())
            .hover(|s| s.bg(c(theme::SURFACE_SOFT)))
            .on_click(cx.listener(move |this, _, _, cx| {
                open_tab(this, Tab::Document(name.clone()), cx);
            })),
    )
    .child(
        div()
            .flex_none()
            .mt(px(2.))
            .child(icon(AppIcon::FileRead, ICON)),
    )
    .child(
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .gap_0p5()
            .child(
                div()
                    .text_size(theme::text_lead())
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(document.title.clone()),
            )
            .children((!document.summary.trim().is_empty()).then(|| {
                div()
                    .text_color(c(theme::TEXT_STRONG_MUTED))
                    .child(document.summary.trim().to_owned())
            }))
            .child(muted(signature(document)))
            .children(progress),
    )
    .child(
        div()
            .flex_none()
            .mt(px(2.))
            .child(icon(AppIcon::ChevronRight, ICON)),
    )
}

/// What the agents wrote for each other: folded, it is not meant for the human.
pub(super) fn notes(shell: &Shell, cx: &mut Context<Shell>) -> Option<Div> {
    if shell.thread.notes.is_empty() {
        return None;
    }
    let open = shell.thread.page(&Tab::Home).show_notes;
    let title = trn("ui.thread.notes", shell.thread.notes.len());
    let head = focusable(
        div()
            .id("notes-fold")
            .flex()
            .items_center()
            .gap_2()
            .text_color(c(theme::TEXT_STRONG_MUTED))
            .cursor_pointer()
            .role(Role::Button)
            .aria_label(title.clone())
            .aria_expanded(open)
            .on_click(cx.listener(|this, _, _, cx| {
                let page = this.thread.page_mut(&Tab::Home);
                page.show_notes = !page.show_notes;
                cx.notify();
            })),
    )
    .child(icon(
        if open {
            AppIcon::ChevronDown
        } else {
            AppIcon::ChevronRight
        },
        ICON_SMALL,
    ))
    .child(title);
    let mut column = div()
        .flex()
        .flex_col()
        .gap_3()
        .child(div().flex().child(head));
    if open {
        for note in &shell.thread.notes {
            column = column.child(
                card()
                    .gap_1()
                    .px_4()
                    .py_3()
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(note.topic.clone()),
                    )
                    .child(markdown(
                        SharedString::from(format!("note-{}", note.topic)),
                        note.text.clone(),
                    )),
            );
        }
    }
    Some(column)
}

fn set_links(shell: &mut Shell, links: Links, window: &mut Window, cx: &mut Context<Shell>) {
    if let Some(task) = shell.cockpit.selected.clone() {
        shell.call_to(
            shell.machine_of(&task),
            window,
            cx,
            move |client| client.link_task(&task, links),
            |_, (), _, _| {},
        );
    }
}

/// The groups and projects of the task: remove one, add one. A closed task only names them.
pub(super) fn projects(shell: &Shell, row: &Row, cx: &mut Context<Shell>) -> Div {
    let linked = row.task.links();
    let block = section(tr("ui.thread.projects"));
    if row.task.closed_at.is_some() {
        let projects = linked.projects.iter();
        let mut names = row.task.group_names.clone();
        names.extend(projects.map(|p| shell.store.at(&row.task.id).project_name(p)));
        return block.child(names.join(", "));
    }
    block
        .child(link_picker::chips(
            shell,
            Place::Description,
            &linked,
            set_links,
            cx,
        ))
        .child(muted(tr("ui.thread.projects.hint")))
}
