//! The preview beside a card includes the whole decision, even over a truncated line.

use gpui_kit::*;

use super::preview::{keys, moved, pin, rect_of};
use super::{Drawn, meta, preview_body};
use crate::app::Shell;
use crate::screens::{task_filter, task_tools};
use honeypot_ui::components::*;
use honeypot_ui::i18n::tr;
use honeypot_ui::theme::{self, c};
use honeypot_view::board::{Group, Row, preview as told};
use honeypot_view::board_layout::can_pin;
use honeypot_view::hover_card::Spot;
use honeypot_view::preview_place::{Rect, place};

const WIDTH: f32 = 400.;
/// What is longer scrolls, under the head.
const TALLEST: f32 = 360.;

/// What stays free above and under it in a low window.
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
    let row = board.find(id)?;
    let preview = told(row, &drawn.scene);
    let panel = panel(drawn, row, &preview, width, height, cx);
    let spots = state.spots.clone();
    let page = drawn.page;
    let list = drawn.shell.board.list;
    let x = state.anchor_x;
    let shell = cx.weak_entity();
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
            // The actions of the task are in its preview: it shows, over another card if it must.
            let found = place(card, size, view, avoid);
            let found = found.filter(|place| !(yours && place.on_card));
            let Some(place) = found.or_else(|| place(card, size, view, &[])) else {
                return;
            };
            // It would cover the answers on its own card. Space still shows it.
            if yours && !by_key && place.on_card && !list {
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
    row: &Row,
    preview: &honeypot_view::board::Preview,
    width: f32,
    height: f32,
    cx: &mut Context<Shell>,
) -> Stateful<Div> {
    let state = &drawn.shell.board.preview;
    let id = &row.task.id;
    let first = match &preview.current {
        Some(current) => div().child(preview_body::led_text(current, false)),
        None => meta(preview.place.clone()),
    };
    let keep = can_pin(width).then(|| {
        let task = id.clone();
        icon_button(
            "preview-pin",
            AppIcon::PanelDetails,
            tr("ui.board.preview.pin"),
            IconBtnKind::Ghost,
        )
        .on_click(cx.listener(move |this, _, window, cx| pin(this, &task, window, cx)))
        .into_any_element()
    });
    let head = task_tools::head(drawn.shell, row, Some(&state.inside), keep, cx);
    let body = div()
        .flex()
        .flex_col()
        .gap_3()
        .px_4()
        .py_3()
        .child(
            div()
                .child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(preview.title.clone()),
                )
                .child(first),
        )
        .children((!state.reading.active(id)).then(|| div().flex_none().child(preview.say.whole())))
        .children(preview_body::attention(preview))
        .children(head.said)
        .children(super::reading::contents(drawn, id, preview, cx));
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
        .w(px(WIDTH))
        .rounded(theme::radius_section())
        .bg(c(theme::SURFACE))
        .border_1()
        .border_color(c(theme::BORDER_STRONG))
        .shadow(theme::shadow_floating())
        .font_family(theme::sans())
        .text_size(theme::text_secondary())
        .text_color(c(theme::TEXT))
        .child(head.bar)
        .child(
            div()
                .id("board-preview-body")
                .max_h(px(TALLEST.min(height - 2. * MARGIN)))
                .overflow_y_scroll()
                .track_scroll(&state.scroll)
                .child(body),
        )
}
