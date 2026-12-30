//! The preview beside a card includes the whole decision, even over a truncated line.

use gpui_kit::*;
use honeypot_core::TaskId;

use super::preview::{keys, moved, pin, rect_of};
use super::{Drawn, meta, preview_body};
use crate::app::Shell;
use crate::screens::task_filter;
use honeypot_ui::components::*;
use honeypot_ui::i18n::tr;
use honeypot_ui::theme::{self, c};
use honeypot_view::board::{Group, preview as told};
use honeypot_view::board_layout::can_pin;
use honeypot_view::hover_card::Spot;
use honeypot_view::preview_place::{Rect, place};

const WIDTH: f32 = 400.;

/// What stays free above and under one that is as high as the Board.
const MARGIN: f32 = 60.;

/// Laid over the whole Board: where the card is comes from the page, already laid out.
/// `width`, `height`: of the window.
pub(super) fn preview(
    drawn: &Drawn,
    width: f32,
    height: f32,
    cx: &mut Context<Shell>,
) -> Option<impl IntoElement + use<>> {
    let state = &drawn.shell.board.preview;
    let id = state.floating()?;
    let board = task_filter::board_of(drawn.shell, None);
    let preview = told(board.find(id)?, &drawn.scene);
    let panel = panel(drawn, id, &preview, width, height, cx);
    let spots = state.spots.clone();
    let page = drawn.page;
    let list = drawn.shell.board.list;
    let x = state.anchor_x;
    let shell = cx.weak_entity();
    let row = board.find(id)?;
    let (yours, by_key) = (row.group == Group::YourTurn, state.is_by_key());
    let layer = canvas(
        move |bounds, window, cx| {
            let spots = spots.borrow();
            // Its card is folded, or filtered away.
            let Some(card) = spots.card else { return };
            let mut panel = panel.into_any_element();
            let size = panel.layout_as_root(AvailableSpace::min_size(), window, cx);
            let view = Rect {
                w: page,
                ..rect_of(bounds)
            };
            let size = (size.width.into(), size.height.into());
            // In a dense list every neighbouring line can have actions. Keep the
            // pointer clear and let the panel occlude the lines underneath.
            let (card, avoid) = if list {
                let anchor = if by_key {
                    card
                } else {
                    Rect {
                        x: x.clamp(card.x, card.x + card.w),
                        w: 1.,
                        ..card
                    }
                };
                (anchor, &[][..])
            } else {
                (card, spots.avoid.as_slice())
            };
            let Some(place) = place(card, size, view, avoid) else {
                return;
            };
            // It would cover the buttons the pointer goes to. Space still shows it.
            if yours && !by_key && !place.free && !list {
                cx.defer(move |cx| {
                    let _ = shell.update(cx, |shell, cx| {
                        if shell.board.preview.hide_from_pointer() {
                            cx.notify();
                        }
                    });
                });
                return;
            }
            window.defer_draw(panel, point(px(place.x), px(place.y)), 0, None);
        },
        |_, _, _, _| {},
    );
    Some(layer.absolute().inset_0())
}

fn panel(
    drawn: &Drawn,
    id: &TaskId,
    preview: &honeypot_view::board::Preview,
    width: f32,
    height: f32,
    cx: &mut Context<Shell>,
) -> Stateful<Div> {
    let state = &drawn.shell.board.preview;
    let first = match &preview.current {
        Some(current) => div().child(preview_body::led_text(current, false)),
        None => meta(preview.place.clone()),
    };
    let task = id.clone();
    let open = icon_button(
        "preview-open",
        AppIcon::OpenTask,
        tr("ui.board.act.open"),
        IconBtnKind::Ghost,
    )
    .track_focus(&state.inside)
    .on_click(cx.listener(move |this, _, window, cx| this.open_task(&task, window, cx)));
    let keep = can_pin(width).then(|| {
        let task = id.clone();
        icon_button(
            "preview-pin",
            AppIcon::Pin,
            tr("ui.board.preview.pin"),
            IconBtnKind::Ghost,
        )
        .on_click(cx.listener(move |this, _, window, cx| pin(this, &task, window, cx)))
    });
    let over = id.clone();
    keys(div(), cx)
        .id("board-preview")
        .track_focus(&state.area)
        .occlude()
        .on_hover(cx.listener(move |this, on: &bool, window, cx| {
            moved(this, &over, Spot::Card, *on, window, cx);
        }))
        .role(Role::Group)
        .aria_label(preview.title.clone())
        .flex()
        .flex_col()
        .gap_3()
        .w(px(WIDTH))
        .max_h(px(height - 2. * MARGIN))
        .overflow_y_scroll()
        .track_scroll(&state.scroll)
        .px_4()
        .py(px(14.))
        .rounded(theme::radius_section())
        .bg(c(theme::SURFACE))
        .border_1()
        .border_color(c(theme::BORDER_STRONG))
        .shadow(theme::shadow_floating())
        .font_family(theme::sans())
        .text_size(theme::text_secondary())
        .text_color(c(theme::TEXT))
        .child(
            div()
                .flex()
                .flex_none()
                .items_center()
                .gap_1()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(preview.title.clone()),
                        )
                        .child(first),
                )
                .child(open)
                .children(keep),
        )
        .children((!state.reading.active(id)).then(|| div().flex_none().child(preview.say.whole())))
        .child(preview_body::attention(
            id,
            preview,
            state.reading.active(id),
            cx,
        ))
        .children(super::reading::contents(drawn, id, preview, cx))
}
