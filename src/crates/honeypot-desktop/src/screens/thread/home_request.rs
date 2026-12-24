//! "The request", on the first page of a task: what was asked, its images, its success criteria,
//! its projects. In a column of its own, or folded on top of the conversation.

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::documents::{notes, projects, published};
use super::home_status::column_title;
use super::open_tab;
use crate::app::Shell;
use crate::screens::{delete_task, description, prepare};
use honeypot_ui::components::*;
use honeypot_ui::i18n::tr;
use honeypot_ui::markdown::markdown;
use honeypot_ui::theme::{self, c};
use honeypot_view::board::Row;
use honeypot_view::tabs::Tab;
use honeypot_view::thread::excerpt;

/// Widest text: a longer line is tiring to read.
const TEXT: f32 = 760.;

/// The request in its column.
pub(super) fn request(
    shell: &mut Shell,
    row: &Row,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> Div {
    let title = column_title(tr("ui.thread.request")).into_any_element();
    body(shell, row, title, window, cx).child(delete(row, cx))
}

fn body(
    shell: &mut Shell,
    row: &Row,
    title: AnyElement,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> Div {
    let text = match shell.store.task(&row.task.id).cloned() {
        Some(card) => description::panel(shell, &card, Some(title), window, cx),
        // A closed task: nothing to write any more.
        None => div()
            .flex()
            .flex_col()
            .gap_3()
            .child(title)
            .child(markdown("closed-description", row.task.description.clone()).selectable(true))
            .into_any_element(),
    };
    let criteria = prepare::criteria_section(shell, &row.task, window, cx);
    div()
        .flex()
        .flex_col()
        .w_full()
        .max_w(px(TEXT))
        .gap(px(26.))
        .child(text)
        .children(crate::screens::points::entry(&row.task, cx))
        .children(criteria)
        .child(projects(shell, row, cx))
}

/// Quiet: nobody comes here to delete.
fn delete(row: &Row, cx: &mut Context<Shell>) -> Div {
    let (id, title) = (row.task.id.clone(), row.task.title.clone());
    let label = tr("ui.delete_task.button");
    div().flex().child(
        focusable(
            div()
                .id("request-delete")
                .flex()
                .items_center()
                .gap_2()
                .min_h(px(32.))
                .rounded(theme::radius_small())
                .text_color(c(theme::DANGER))
                .cursor_pointer()
                .role(Role::Button)
                .aria_label(label.clone())
                .hover(|s| s.underline())
                .on_click(cx.listener(move |this, _, window, cx| {
                    delete_task::ask(this, &id, &title, window, cx);
                })),
        )
        .child(icon(AppIcon::Trash, ICON_SMALL))
        .child(label),
    )
}

/// The request in one column: two lines, its first image and the documents; unfolded, all of it.
pub(super) fn folded(
    shell: &mut Shell,
    row: &Row,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> Div {
    let open = shell.thread.page(&Tab::Home).show_request;
    let head = focusable(
        div()
            .id("request-fold")
            .flex()
            .items_center()
            .gap(px(10.))
            .min_h(px(TALL))
            .cursor_pointer()
            .role(Role::Button)
            .aria_label(tr("ui.thread.request"))
            .aria_expanded(open)
            .on_click(cx.listener(|this, _, _, cx| {
                let page = this.thread.page_mut(&Tab::Home);
                page.show_request = !page.show_request;
                cx.notify();
            })),
    )
    .child(div().flex_none().when(!open, |s| s.mt(px(5.))).child(icon(
        if open {
            AppIcon::ChevronDown
        } else {
            AppIcon::ChevronRight
        },
        ICON_SMALL,
    )));
    let title = column_title(tr("ui.thread.request"));
    let card = card().rounded(theme::radius_section()).px_4();
    if open {
        let head = head.child(title).into_any_element();
        return card
            .gap(px(26.))
            .pt(px(6.))
            .pb_4()
            .child(body(shell, row, head, window, cx))
            .children(published(shell, cx))
            .children(notes(shell, cx))
            .child(delete(row, cx));
    }
    let text = excerpt(&row.task.description);
    let image = shell
        .store
        .task(&row.task.id)
        .and_then(|card| description::first_image(shell, card, &row.task.description));
    let words = div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w_0()
        .gap_0p5()
        .child(
            div()
                .text_size(theme::text_heading())
                .font_weight(FontWeight::SEMIBOLD)
                .child(tr("ui.thread.request")),
        )
        .children((!text.is_empty()).then(|| {
            div()
                .text_color(c(theme::TEXT_STRONG_MUTED))
                .line_clamp(2)
                .text_ellipsis()
                .child(text)
        }));
    let picture = image.map(|image| {
        img(image)
            .flex_none()
            .w(px(88.))
            .h(px(56.))
            .rounded(theme::radius_small())
            .object_fit(ObjectFit::Cover)
    });
    // The arrow stays beside the title, not halfway down the text.
    let head = head.items_start().child(words).children(picture);
    let card = card.py(px(10.)).child(head);
    if shell.thread.documents.is_empty() {
        return card;
    }
    card.child(chips(shell, cx))
}

/// The documents of the task, one click away.
fn chips(shell: &Shell, cx: &mut Context<Shell>) -> Div {
    let mut chips = div().flex().flex_wrap().gap_2().pt(px(10.));
    for document in &shell.thread.documents {
        let tab = Tab::Document(document.name.clone());
        chips = chips.child(
            focusable(
                div()
                    .id(SharedString::from(format!("chip-{}", document.name)))
                    .flex()
                    .items_center()
                    .gap_2()
                    .max_w_full()
                    .h(px(36.))
                    .px_3()
                    .rounded(theme::radius_small())
                    .border_1()
                    .border_color(c(theme::BORDER_STRONG))
                    .cursor_pointer()
                    .role(Role::Button)
                    .aria_label(document.title.clone())
                    .hover(|s| s.bg(c(theme::SURFACE_MUTED)))
                    .on_click(cx.listener(move |this, _, _, cx| open_tab(this, tab.clone(), cx))),
            )
            .child(icon(AppIcon::FileRead, ICON_SMALL))
            .child(div().min_w_0().truncate().child(document.title.clone())),
        );
    }
    chips
}
