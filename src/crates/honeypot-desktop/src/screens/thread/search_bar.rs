//! The bar of a search in a page: a field, "1 of 4", the arrows, the cross. Enter goes to the
//! match before (the search starts from the end), Esc closes it.

use gpui_kit::component::Sizable as _;
use gpui_kit::component::input::{Escape, Input, InputState};
use gpui_kit::*;

use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trf};
use honeypot_ui::theme::{self, c};

/// `at`: the match shown, from 0, among `total`. `step`: goes to another one, -1 before, 1 after.
pub(super) fn search_bar(
    input: &Entity<InputState>,
    (at, total): (usize, usize),
    step: impl Fn(isize, &mut App) + Clone + 'static,
    close: impl Fn(&mut Window, &mut App) + Clone + 'static,
    cx: &App,
) -> Div {
    let written = !input.read(cx).value().trim().is_empty();
    let count = match total {
        _ if !written => SharedString::default(),
        0 => tr("ui.talk.search.none"),
        total => trf(
            "ui.talk.search.count",
            &[("n", (at + 1).to_string()), ("total", total.to_string())],
        ),
    };
    let arrow = |id: &'static str, name, label, by: isize| {
        let (step, field) = (step.clone(), input.clone());
        icon_button(id, name, tr(label), IconBtnKind::Ghost).on_click(move |_, window, cx| {
            step(by, cx);
            // Enter and Esc still work after a click.
            field.update(cx, |field, cx| field.focus(window, cx));
        })
    };
    let escaped = close.clone();
    div()
        .flex()
        .flex_1()
        .min_w_0()
        .items_center()
        .justify_end()
        .gap_1()
        .on_action(move |_: &Escape, window, cx| escaped(window, cx))
        .child(div().flex_1().min_w(px(120.)).max_w(px(320.)).child(
            Input::new(input).small().prefix(icon_colored(
                AppIcon::Search,
                ICON_SMALL,
                theme::TEXT_SUBTLE,
            )),
        ))
        .child(
            div()
                .flex_none()
                .min_w(px(70.))
                .px_1()
                .text_size(px(theme::TEXT_META))
                .text_color(c(theme::TEXT_SUBTLE))
                .child(count),
        )
        .child(arrow(
            "search-previous",
            AppIcon::ChevronUp,
            "ui.talk.search.previous",
            -1,
        ))
        .child(arrow(
            "search-next",
            AppIcon::ChevronDown,
            "ui.talk.search.next",
            1,
        ))
        .child(
            icon_button(
                "search-close",
                AppIcon::Close,
                tr("ui.talk.search.close"),
                IconBtnKind::Ghost,
            )
            .on_click(move |_, window, cx| close(window, cx)),
        )
}
