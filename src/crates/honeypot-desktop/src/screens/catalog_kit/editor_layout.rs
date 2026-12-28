//! The layout of an editor: the list column, the pinned head with Save, and the scrolling page.

use gpui_kit::*;

use super::doc::Doc;
use super::labels::{scope_label, short_path};
use crate::app::Shell;
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trf};
use honeypot_ui::theme::{self, c};
use honeypot_view::viewmodel::TagKind;

/// Header line of an open file: where it lives, the file, and what uses it.
pub fn doc_meta(doc: &Doc) -> Div {
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap_2()
        .text_size(theme::text_meta())
        .text_color(c(theme::TEXT_SUBTLE))
        .child(tag(
            scope_label(doc.scope, doc.location.as_ref()),
            TagKind::Info,
        ))
        .child(
            div()
                .font_family(theme::mono())
                .child(short_path(&doc.path)),
        )
}

/// The status next to Save: problems to fix first, else unsaved changes, else "Saved".
pub fn save_status(dirty: bool, saved: bool, problems: usize) -> Option<Div> {
    let line = || {
        div()
            .flex()
            .items_center()
            .gap_1p5()
            .text_size(theme::text_secondary())
    };
    if problems > 0 {
        return Some(
            line()
                .text_color(c(theme::DANGER))
                .child(icon(AppIcon::CircleAlert, ICON_SMALL))
                .child(trf(
                    "ui.catalog.problems_count",
                    &[("n", problems.to_string())],
                )),
        );
    }
    if dirty {
        return Some(
            line()
                .text_color(c(theme::TEXT_STRONG_MUTED))
                .child(
                    div()
                        .flex_none()
                        .size(px(7.))
                        .rounded_full()
                        .bg(c(theme::ACCENT)),
                )
                .child(tr("ui.catalog.unsaved")),
        );
    }
    saved.then(saved_note)
}

/// The pinned top of an editor: who the file is (badge, name, place, users) on the left, the
/// file actions and the save bar on the right. It stays in view while the form scrolls, so
/// Save is never below the fold.
pub fn editor_head(
    badge: Div,
    name: String,
    meta: Div,
    used_by: Div,
    file_actions: Div,
    save_bar: Div,
    max_w: f32,
) -> Div {
    div()
        .flex_none()
        .w_full()
        .flex()
        .justify_center()
        .border_b_1()
        .border_color(c(theme::BORDER))
        .child(
            div()
                .w_full()
                .max_w(px(max_w))
                .px_6()
                .pt_5()
                .pb_3()
                .flex()
                .flex_col()
                .gap_2()
                .child(
                    div()
                        .flex()
                        .items_start()
                        .gap_3()
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap_1p5()
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap_2()
                                        .min_w_0()
                                        .child(badge)
                                        .child(
                                            div()
                                                .min_w_0()
                                                .truncate()
                                                .font_family(theme::display())
                                                .text_size(theme::text_headline())
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .child(name),
                                        ),
                                )
                                .child(meta),
                        )
                        .child(file_actions.flex_none()),
                )
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap_3()
                        .child(div().flex_1().min_w_0().child(used_by))
                        .child(save_bar.flex_none()),
                ),
        )
}

/// An editor: the pinned head over the scrolling page. `notice` stays in view between the two,
/// wherever the page is scrolled: it answers a click made outside the page.
pub fn editor_frame(id: &'static str, head: Div, notice: Option<Div>, page: Div) -> AnyElement {
    div()
        .flex_1()
        .min_w_0()
        .h_full()
        .flex()
        .flex_col()
        .child(head)
        .children(notice.map(|n| {
            div()
                .flex_none()
                .flex()
                .justify_center()
                .child(div().w_full().max_w(px(960.)).px_6().pt_4().child(n))
        }))
        .child(div().flex_1().min_h_0().child(page_scroller(id, page)))
        .into_any_element()
}

/// The Save button with its states: nothing to save, saving, saved, blocked by an error.
pub fn save_button(
    id: &'static str,
    dirty: bool,
    saving: bool,
    blocked: bool,
) -> (Stateful<Div>, bool) {
    if saving {
        return (
            disabled(button(id, tr("ui.catalog.saving"), BtnKind::Primary)),
            false,
        );
    }
    let usable = dirty && !blocked;
    let b = button(id, tr("ui.common.save"), BtnKind::Primary);
    if usable {
        (b, true)
    } else {
        (disabled(b), false)
    }
}

/// "Saved" next to the Save button.
pub fn saved_note() -> Div {
    div()
        .flex()
        .items_center()
        .gap_1()
        .text_size(theme::text_secondary())
        .text_color(c(theme::SUCCESS_TEXT))
        .child(icon(AppIcon::CircleCheck, ICON_SMALL))
        .child(tr("ui.catalog.saved"))
}

/// The left column: a title, a "new" icon button, and the rows.
pub fn list_column(
    id: &'static str,
    title: SharedString,
    new_label: SharedString,
    on_new: impl Fn(&mut Shell, &mut Window, &mut Context<Shell>) + 'static,
    rows: Vec<AnyElement>,
    empty: Option<AnyElement>,
    cx: &mut Context<Shell>,
) -> Stateful<Div> {
    div()
        .id(id)
        .flex()
        .flex_col()
        .gap_1()
        .w(relative(0.2))
        .min_w(px(260.))
        .max_w(px(380.))
        .flex_none()
        .p_3()
        .border_r_1()
        .border_color(c(theme::BORDER))
        .overflow_y_scroll()
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .pl_2()
                .pb_1()
                .child(section_label(title))
                .child(
                    icon_button(
                        SharedString::from(format!("{id}-new")),
                        AppIcon::Plus,
                        new_label,
                        IconBtnKind::Ghost,
                    )
                    .on_click(cx.listener(move |this, _, window, cx| on_new(this, window, cx))),
                ),
        )
        .children(rows)
        .children(empty)
}

/// One row of the left column.
pub fn list_row(
    id: SharedString,
    title: String,
    subtitle: String,
    tags: Vec<Div>,
    selected: bool,
    dirty: bool,
) -> Stateful<Div> {
    let mut head = div().flex().items_center().gap_2().min_w_0().child(
        div()
            .min_w_0()
            .flex_shrink(1.)
            .truncate()
            .font_weight(FontWeight::MEDIUM)
            .child(title),
    );
    if dirty {
        head = head.child(
            div()
                .flex_none()
                .size(px(7.))
                .rounded_full()
                .bg(c(theme::ACCENT)),
        );
    }
    head = head.children(tags);
    let mut row = focusable(div().id(id))
        .flex()
        .flex_col()
        .gap_0p5()
        .px_2()
        .py(px(7.))
        .rounded(theme::radius_small())
        .border_1()
        .border_color(gpui_kit::transparent_black())
        .cursor_pointer()
        .hover(|s| s.bg(c(theme::SURFACE_MUTED)))
        .child(head)
        .child(
            div()
                .text_size(theme::text_meta())
                .text_color(c(theme::TEXT_SUBTLE))
                .truncate()
                .child(subtitle),
        );
    if selected {
        row = row.bg(c(theme::SURFACE)).border_color(c(theme::BORDER));
    }
    row
}

/// The scrolling right side: the page is centered and keeps its width.
pub fn page_scroller(id: &'static str, page: Div) -> AnyElement {
    div()
        .id(id)
        .flex_1()
        .min_w_0()
        .h_full()
        .overflow_y_scroll()
        .flex()
        .flex_col()
        .items_center()
        .child(page.flex_none())
        .into_any_element()
}
