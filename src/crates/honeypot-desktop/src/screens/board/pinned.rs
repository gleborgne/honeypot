//! The preview kept on the right of the Board. It follows its task while the human looks at the
//! others, and says everything: its card may be out of view.

use gpui_kit::*;

use super::card_head::sentence;
use super::preview::unpin;
use super::{Drawn, measure, meta, preview_body};
use crate::app::Shell;
use crate::screens::{task_filter, task_tools};
use honeypot_ui::components::*;
use honeypot_ui::i18n::tr;
use honeypot_ui::theme::{self, c};
use honeypot_view::board::preview as told;
use honeypot_view::board_layout::PINNED;

pub(super) fn panel(drawn: &Drawn, cx: &mut Context<Shell>) -> Option<Stateful<Div>> {
    let state = &drawn.shell.board.preview;
    let id = state.pinned()?;
    let board = task_filter::board_of(drawn.shell, None);
    let row = board.find(id)?;
    let preview = told(row, &drawn.scene);
    let faded = drawn.cut_for(id).is_some();
    let away = icon_button(
        "pinned-unpin",
        AppIcon::Unpin,
        tr("ui.board.preview.unpin"),
        IconBtnKind::Ghost,
    )
    .bg(c(theme::SURFACE_MUTED))
    .text_color(c(theme::TEXT))
    .track_focus(&state.unpin_focus)
    .on_click(cx.listener(|this, _, _, cx| unpin(this, cx)));
    let head = task_tools::head(drawn.shell, row, None, Some(away.into_any_element()), cx);
    let name = div()
        .flex()
        .flex_col()
        .flex_none()
        .gap_0p5()
        .child(
            div()
                .line_clamp(2)
                .text_ellipsis()
                .text_size(theme::text_lead())
                .font_weight(FontWeight::SEMIBOLD)
                .child(preview.title.clone()),
        )
        .child(meta(preview.place.clone()));
    let far = preview.measure.as_ref().map(|measure| {
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap_3()
            .child(measure::bar(measure, faded))
            .child(measure::words(measure))
    });
    let current = preview.current.as_ref();
    let current = current.map(|led| div().flex_none().child(preview_body::led_text(led, false)));
    let body = div()
        .flex()
        .flex_col()
        .gap_3()
        .p_5()
        .child(name)
        .child(
            sentence(&preview.say)
                .flex_none()
                .text_size(theme::text_body()),
        )
        .children(far)
        .children(current)
        .children(preview_body::attention(&preview))
        .children(head.said)
        .children(super::reading::contents(drawn, id, &preview, cx));
    Some(
        div()
            .id("board-pinned")
            .role(Role::Group)
            .aria_label(preview.title.clone())
            .flex()
            .flex_col()
            .flex_none()
            .w(px(PINNED))
            .h_full()
            .bg(c(theme::SURFACE))
            .border_l_1()
            .border_color(c(theme::BORDER))
            .text_size(theme::text_secondary())
            .child(head.bar.px_3())
            .child(
                div()
                    .id("board-pinned-body")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&state.pinned_scroll)
                    .child(body),
            ),
    )
}
