//! Parts of the first page: the notes of the agents, the linked projects.

use gpui_kit::*;

use crate::app::Shell;
use crate::screens::link_picker;
use crate::screens::pickers::Place;
use honeypot_client::Links;
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trn};
use honeypot_ui::markdown::markdown;
use honeypot_ui::theme::{self, c};
use honeypot_view::board::Row;
use honeypot_view::tabs::Tab;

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
    let column = div()
        .flex()
        .flex_col()
        .gap_3()
        .child(div().flex().child(head));
    let notes = open.then(|| {
        let mut notes = div().flex().flex_col().gap_3();
        for note in &shell.thread.notes {
            notes = notes.child(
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
        notes
    });
    Some(column.child((shell.veils).unfolding("notes-unfold", theme::SURFACE, notes)))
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

/// The groups and projects of the task: remove one, add one.
pub(super) fn projects(shell: &Shell, row: &Row, cx: &mut Context<Shell>) -> Div {
    let linked = row.task.links();
    let block = section(tr("ui.thread.projects"));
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
