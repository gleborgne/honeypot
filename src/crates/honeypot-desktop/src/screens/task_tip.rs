//! The card shown when the pointer rests on a task.
//! In the list and the rail of the Thread it opens beside the task, so that it never covers the
//! buttons of the list. The pointer can go to it: when the task waits for the human, it takes the
//! answer.
//! On the Board a task leaves no room beside it: the card opens under it. It only shows, and the
//! pointer goes through it to the next task; the answers are on the Board already.

use std::time::Duration;

use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use honeypot_core::TaskId;

use crate::app::Shell;
use crate::screens::board::card_actions;
use crate::screens::decisions::{kind_colors, kind_icon};
use honeypot_ui::components::*;
use honeypot_ui::theme::{self, c};
use honeypot_view::board::{Group, Row};
use honeypot_view::hover_card::{HoverCard, Spot, Timer};
use honeypot_view::task_preview::{Part, TaskPreview, task_preview};

const WIDTH: f32 = 400.;
/// Between the task and the card.
const GAP: f32 = 8.;
/// How long the pointer rests on a task before its card opens.
const OPEN_AFTER: Duration = Duration::from_millis(500);
/// How long the card waits for the pointer that left: time to cross the gap.
const CLOSE_AFTER: Duration = Duration::from_millis(300);

/// Which task shows its card.
#[derive(Default)]
pub struct TaskTip {
    card: HoverCard<TaskId>,
    /// Where the pointer was when the card opened.
    pointer: Point<Pixels>,
    /// Dropped, it no longer opens nor closes anything.
    timer: Option<Task<()>>,
}

impl TaskTip {
    /// Returns whether a card was shown.
    pub fn hide(&mut self) -> bool {
        self.timer = None;
        self.card.hide()
    }
}

fn hide(shell: &mut Shell, cx: &mut Context<Shell>) {
    if shell.thread.tip.hide() {
        cx.notify();
    }
}

/// The pointer comes on a task or on its card, or leaves it.
fn moved(
    shell: &mut Shell,
    task: &TaskId,
    spot: Spot,
    on: bool,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    let tip = &mut shell.thread.tip;
    let timer = if on {
        tip.card.enter(task.clone(), spot)
    } else {
        tip.card.leave(task, spot)
    };
    let (after, open) = match timer {
        Timer::Keep => return,
        Timer::Stop => {
            tip.timer = None;
            return;
        }
        Timer::Open => (OPEN_AFTER, Some(task.clone())),
        Timer::Close => (CLOSE_AFTER, None),
    };
    tip.timer = Some(cx.spawn_in(window, async move |this, cx| {
        cx.background_executor().timer(after).await;
        let _ = this.update_in(cx, |shell, window, cx| {
            let tip = &mut shell.thread.tip;
            match open {
                Some(task) => {
                    tip.pointer = window.mouse_position();
                    tip.card.open(task);
                }
                None => {
                    tip.card.hide();
                }
            }
            cx.notify();
        });
    }));
}

/// Shows the card of `row` beside `element` when the pointer rests on it.
pub fn with_task_tip(
    element: Stateful<Div>,
    row: &Row,
    shell: &Shell,
    cx: &mut Context<Shell>,
) -> Stateful<Div> {
    let card = shows(row, shell).then(|| beside(row, shell, cx));
    watched(element, row, cx).children(card)
}

/// The same for an element that leaves no room beside it, as on the Board: the card opens under
/// it, at the pointer, or above it at the bottom of the window.
pub fn with_task_tip_under(
    element: Stateful<Div>,
    row: &Row,
    shell: &Shell,
    cx: &mut Context<Shell>,
) -> Stateful<Div> {
    let card = shows(row, shell).then(|| under(row, shell));
    watched(element, row, cx).children(card)
}

fn shows(row: &Row, shell: &Shell) -> bool {
    shell.thread.tip.card.shows(&row.task.id)
}

/// Follows the pointer over a task.
fn watched(element: Stateful<Div>, row: &Row, cx: &mut Context<Shell>) -> Stateful<Div> {
    let id = row.task.id.clone();
    element
        .relative()
        .on_hover(cx.listener(move |this, on: &bool, window, cx| {
            moved(this, &id, Spot::Item, *on, window, cx);
        }))
        // A click or the wheel: the human does something else than reading the card.
        .on_any_mouse_down(cx.listener(|this, _, _, cx| hide(this, cx)))
        .on_scroll(cx.listener(|this, _, _, cx| hide(this, cx)))
}

/// The card at the right of its task, kept inside the window.
fn beside(row: &Row, shell: &Shell, cx: &mut Context<Shell>) -> Div {
    let id = row.task.id.clone();
    let preview = task_preview(row, |id| shell.store.at(&row.task.id).project_name(id));
    let point = crate::screens::points::entry(&row.task, cx);
    let actions = (row.group == Group::YourTurn || point.is_some()).then(|| {
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .pt_1()
            .when(row.group == Group::YourTurn, |bar| {
                bar.children(card_actions(shell, row, cx))
            })
            .children(point)
    });
    let card = body(&preview)
        .id(SharedString::from(format!("task-tip-{id}")))
        .occlude()
        .font_family(theme::sans())
        .on_hover(cx.listener(move |this, on: &bool, window, cx| {
            moved(this, &id, Spot::Card, *on, window, cx);
        }))
        .children(actions.map(|actions| {
            // Before the button gets its click, which goes no further.
            actions.capture_any_mouse_up(cx.listener(|this, _, _, cx| hide(this, cx)))
        }));
    div()
        .absolute()
        .top_0()
        .left(relative(1.))
        .ml(px(GAP))
        .child(deferred(
            anchored().snap_to_window_with_margin(px(GAP)).child(card),
        ))
}

/// The card under its task, or above it when there is more room there. It has no listener and does
/// not hide what is behind it from the pointer.
fn under(row: &Row, shell: &Shell) -> impl IntoElement {
    let preview = task_preview(row, |id| shell.store.at(&row.task.id).project_name(id));
    let pointer = shell.thread.tip.pointer;
    // Where the task is in the window is known only once the page is laid out.
    canvas(
        move |task, window, cx| {
            let target = Bounds::new(
                point(pointer.x, task.top()),
                size(Pixels::ZERO, task.size.height),
            );
            let mut card = anchored()
                .attach(target, Anchor::BottomLeft)
                .anchor(Anchor::TopLeft)
                .offset(point(Pixels::ZERO, px(GAP)))
                .snap_to_window_with_margin(px(GAP))
                .child(body(&preview).font_family(theme::sans()))
                .into_any_element();
            card.layout_as_root(AvailableSpace::min_size(), window, cx);
            window.defer_draw(card, Point::default(), 0, None);
        },
        |_, _, _, _| {},
    )
    .absolute()
    .inset_0()
}

fn body(preview: &TaskPreview) -> Div {
    let badge = preview.kind.map(|kind| {
        let (bg, fg) = kind_colors(kind);
        div()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(px(24.))
            .rounded_full()
            .bg(c(bg))
            .child(icon_colored(kind_icon(kind), ICON_SMALL, fg))
    });
    let head = div()
        .flex()
        .items_center()
        .gap_2()
        .children(badge)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .font_weight(FontWeight::MEDIUM)
                .child(preview.heading.clone()),
        )
        .child(
            div()
                .flex_none()
                .text_size(theme::text_meta())
                .text_color(c(theme::TEXT_SUBTLE))
                .child(preview.when.clone()),
        );
    div()
        .flex()
        .flex_col()
        .gap_2()
        .w(px(WIDTH))
        .p_3()
        .rounded(theme::radius())
        .bg(c(theme::SURFACE))
        .border_1()
        .border_color(c(theme::BORDER_STRONG))
        .shadow(theme::shadow_floating())
        .text_size(theme::text_secondary())
        .text_color(c(theme::TEXT))
        .child(head)
        .child(
            div()
                .font_family(theme::mono())
                .text_size(theme::text_meta())
                .text_color(c(theme::TEXT_SUBTLE))
                .child(preview.links.join(" · ")),
        )
        .child(
            div()
                .text_size(theme::text_body())
                .font_weight(FontWeight::SEMIBOLD)
                .line_clamp(3)
                .text_ellipsis()
                .child(preview.title.clone()),
        )
        .children(
            preview
                .description
                .clone()
                .map(|text| div().text_color(c(theme::TEXT_STRONG_MUTED)).child(text)),
        )
        .children((!preview.parts.is_empty()).then(|| {
            div()
                .flex()
                .flex_col()
                .gap_2()
                .pt_2()
                .border_t_1()
                .border_color(c(theme::BORDER))
                .children(preview.parts.iter().map(part))
        }))
}

fn part(part: &Part) -> Div {
    match part {
        Part::Text(text) => div().child(text.clone()),
        Part::Note(text) => muted(text.clone()),
        Part::Warning(text) => div()
            .flex()
            .items_center()
            .gap_1p5()
            .text_color(c(theme::DANGER))
            .child(icon_colored(AppIcon::Failure, ICON_SMALL, theme::DANGER))
            .child(div().flex_1().min_w_0().child(text.clone())),
        Part::Code(lines) => lines.iter().fold(
            div()
                .flex()
                .flex_col()
                .gap_1()
                .p_2()
                .rounded(theme::radius_small())
                .bg(c(theme::SURFACE_SOFT))
                .border_1()
                .border_color(c(theme::BORDER))
                .font_family(theme::mono())
                .text_size(theme::text_meta()),
            |block, line| block.child(div().min_w_0().child(line.clone())),
        ),
        Part::Choices(items) => list(items, |_| "•".into()),
        Part::Steps(items) => list(items, |ix| format!("{}.", ix + 1)),
    }
}

/// One item per line, after its mark. The "…" that ends a cut list takes none.
fn list(items: &[String], mark: impl Fn(usize) -> String) -> Div {
    let mut list = div().flex().flex_col().gap_1();
    for (ix, item) in items.iter().enumerate() {
        let mark = if item == "…" {
            String::new()
        } else {
            mark(ix)
        };
        list = list.child(
            div()
                .flex()
                .gap_1p5()
                .child(
                    div()
                        .flex_none()
                        .w(px(16.))
                        .text_color(c(theme::TEXT_SUBTLE))
                        .child(mark),
                )
                .child(div().flex_1().min_w_0().child(item.clone())),
        );
    }
    list
}
