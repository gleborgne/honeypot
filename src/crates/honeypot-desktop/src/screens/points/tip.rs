//! The card shown when the pointer rests on a point of the first page of a task: the whole request
//! with its pictures, then each round with its answer and its proof, as the tab "Points" tells
//! them. The pointer can go to it, to scroll it or to enlarge a picture.

use gpui_kit::*;
use honeypot_core::TaskId;
use honeypot_core::projection::PointView;

use super::{Eyes, open};
use crate::app::Shell;
use crate::screens::task_tip::{CLOSE_AFTER, GAP, OPEN_AFTER};
use honeypot_ui::motion;
use honeypot_ui::theme::{self, c};
use honeypot_view::hover_card::{HoverCard, Spot, Timer};
use honeypot_view::points::{self as model, PointKey};

const WIDTH: f32 = 480.;
/// What is longer scrolls.
const TALLEST: f32 = 420.;

/// Which point shows its card.
#[derive(Default)]
pub struct PointTip {
    card: HoverCard<(TaskId, u64)>,
    /// Dropped, it no longer opens nor closes anything.
    timer: Option<Task<()>>,
}

impl PointTip {
    pub fn hide(&mut self) -> bool {
        self.timer = None;
        self.card.hide()
    }
}

fn hide(shell: &mut Shell, cx: &mut Context<Shell>) {
    if shell.points.tip.hide() {
        cx.notify();
    }
}

/// The pointer comes on a point or on its card, or leaves it.
fn moved(
    shell: &mut Shell,
    key: &(TaskId, u64),
    spot: Spot,
    on: bool,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    let tip = &mut shell.points.tip;
    let timer = if on {
        tip.card.enter(key.clone(), spot)
    } else {
        tip.card.leave(key, spot)
    };
    let (after, open) = match timer {
        Timer::Keep => return,
        Timer::Stop => {
            tip.timer = None;
            return;
        }
        Timer::Open => (OPEN_AFTER, Some(key.clone())),
        Timer::Close => (CLOSE_AFTER, None),
    };
    tip.timer = Some(cx.spawn_in(window, async move |this, cx| {
        cx.background_executor().timer(after).await;
        let _ = this.update(cx, |shell, cx| {
            match open {
                Some(key) => shell.points.tip.card.open(key),
                None => {
                    shell.points.tip.card.hide();
                }
            }
            cx.notify();
        });
    }));
}

/// Shows the card of `point` beside `element` when the pointer rests on it.
pub fn with_point_tip(
    element: Stateful<Div>,
    shell: &Shell,
    task: &TaskId,
    point: &PointView,
    cx: &mut Context<Shell>,
) -> Stateful<Div> {
    let key = (task.clone(), point.id);
    let card = (shell.points.tip.card.shows(&key))
        .then(|| beside(shell, &key, point, cx))
        .flatten();
    element
        .relative()
        .on_hover(cx.listener(move |this, on: &bool, window, cx| {
            moved(this, &key, Spot::Item, *on, window, cx);
        }))
        // A click or the wheel: the human does something else than reading the card.
        .on_any_mouse_down(cx.listener(|this, _, _, cx| hide(this, cx)))
        .on_scroll(cx.listener(|this, _, _, cx| hide(this, cx)))
        .children(card)
}

/// The card at the right of its point, kept inside the window.
fn beside(
    shell: &Shell,
    key: &(TaskId, u64),
    point: &PointView,
    cx: &mut Context<Shell>,
) -> Option<Div> {
    let eyes = Eyes::of(shell, &key.0)?;
    let sight = eyes.sight(shell);
    let told = open::told(&sight, &PointKey::Shared(point.id))?;
    let head = div()
        .flex()
        .items_start()
        .gap_2()
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_size(theme::text_body())
                .font_weight(FontWeight::SEMIBOLD)
                .line_clamp(3)
                .text_ellipsis()
                .child(format!("{}. {}", point.number, point.item.title)),
        )
        .child(
            div()
                .flex_none()
                .text_size(theme::text_meta())
                .text_color(c(theme::TEXT_SUBTLE))
                .child(model::state_word(point.state)),
        );
    let of = key.clone();
    let card = div()
        .id(SharedString::from(format!("point-tip-{}", point.id)))
        .occlude()
        .flex()
        .flex_col()
        .gap_3()
        .w(px(WIDTH))
        .p_3()
        .rounded(theme::radius())
        .bg(c(theme::SURFACE))
        .border_1()
        .border_color(c(theme::BORDER_STRONG))
        .shadow(theme::shadow_floating())
        .font_family(theme::sans())
        .text_size(theme::text_secondary())
        .text_color(c(theme::TEXT))
        .cursor_default()
        .on_hover(cx.listener(move |this, on: &bool, window, cx| {
            moved(this, &of, Spot::Card, *on, window, cx);
        }))
        .child(head)
        .child(
            div()
                .id("point-tip-text")
                .max_h(px(TALLEST))
                .overflow_y_scroll()
                .child(open::rounds(shell, &sight, &told, false, cx)),
        );
    let appears = SharedString::from(format!("point-tip-appears-{}", point.id));
    let card = motion::appear(appears, motion::TIP, card);
    Some(
        div()
            .absolute()
            .top_0()
            .left(relative(1.))
            .ml(px(GAP))
            .child(deferred(
                anchored().snap_to_window_with_margin(px(GAP)).child(card),
            )),
    )
}
