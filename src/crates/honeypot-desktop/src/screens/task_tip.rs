//! The card shown when the pointer rests on a task, in the list and the rail of the Thread. It
//! opens beside the task, so that it never covers the buttons of the list. The pointer can go to
//! it: when the task waits for the human, it takes the answer. The Board has its own preview.

use std::sync::Arc;
use std::time::Duration;

use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use honeypot_core::TaskId;

use crate::app::Shell;
use crate::screens::board::card_actions;
use crate::screens::decisions::{kind_colors, kind_icon};
use crate::screens::project_sheet;
use honeypot_ui::components::*;
use honeypot_ui::i18n::tr;
use honeypot_ui::markdown::markdown;
use honeypot_ui::theme::{self, c};
use honeypot_ui::view_switch::segmented_with;
use honeypot_view::board::{Group, Row, is_finished};
use honeypot_view::hover_card::{HoverCard, Spot, Timer};
use honeypot_view::task_preview::{Ending, Part, TaskPreview, ending_of, task_preview};
use honeypot_view::thread::without_title;

const WIDTH: f32 = 400.;
/// The text of a finished task; what is longer scrolls.
const TALLEST: f32 = 280.;
/// Between the task and the card.
pub const GAP: f32 = 8.;
/// How long the pointer rests on a task before its card opens.
pub const OPEN_AFTER: Duration = Duration::from_millis(500);
/// How long the card waits for the pointer that left: time to cross the gap.
pub const CLOSE_AFTER: Duration = Duration::from_millis(300);

/// Which task shows its card.
#[derive(Default)]
pub struct TaskTip {
    card: HoverCard<TaskId>,
    /// Dropped, it no longer opens nor closes anything.
    timer: Option<Task<()>>,
    /// What the card of a finished task shows.
    tab: Reading,
    /// The summary of this task; `None` while it is read.
    summary: Option<(TaskId, Option<Read>)>,
}

/// `Err`: it could not be read.
type Read = Result<SharedString, ()>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum Reading {
    #[default]
    Summary,
    Request,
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
        let _ = this.update(cx, |shell, cx| {
            let tip = &mut shell.thread.tip;
            match open {
                Some(task) => {
                    tip.card.open(task.clone());
                    tip.tab = Reading::default();
                    read_summary(shell, task, cx);
                }
                None => {
                    tip.card.hide();
                }
            }
            cx.notify();
        });
    }));
}

/// Loads the summary of a finished task, once its card opens.
fn read_summary(shell: &mut Shell, task: TaskId, cx: &mut Context<Shell>) {
    let Some(card) = shell.store.board_task(&task) else {
        return;
    };
    let Ending::Document(name) = ending_of(card) else {
        return;
    };
    if !is_finished(card) && card.closed_at.is_none() {
        return;
    }
    // The text read before shows until the new one comes.
    if !matches!(&shell.thread.tip.summary, Some((of, Some(Ok(_)))) if *of == task) {
        shell.thread.tip.summary = Some((task.clone(), None));
    }
    let client = Arc::clone(&shell.store.at(&task).client);
    let of = task.clone();
    let reading = cx
        .background_executor()
        .spawn(async move { client.document(&of, &name) });
    cx.spawn(async move |this, cx| {
        let read = reading.await;
        let _ = this.update(cx, |shell, cx| {
            // Another card may be open by now.
            if let Some((of, text)) = &mut shell.thread.tip.summary
                && *of == task
            {
                let read = read.map(|read| without_title(&read.text).to_owned().into());
                *text = Some(read.map_err(|_| ()));
                cx.notify();
            }
        });
    })
    .detach();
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
    let ending = (preview.ending.as_ref()).map(|ending| finished(shell, &id, &preview, ending, cx));
    let links = links(shell, row, &preview, cx);
    let card = body(&preview, links, ending)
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

/// The projects and the groups of the task. A click on a project opens its sheet.
fn links(shell: &Shell, row: &Row, preview: &TaskPreview, cx: &mut Context<Shell>) -> Div {
    let mut line = div()
        .flex()
        .flex_wrap()
        .gap_x_2()
        .font_family(theme::mono())
        .text_size(theme::text_meta())
        .text_color(c(theme::TEXT_SUBTLE))
        // The sheet takes the place of the card.
        .capture_any_mouse_up(cx.listener(|this, _, _, cx| hide(this, cx)));
    for (ix, link) in preview.links.iter().enumerate() {
        let words = div().child(link.name.clone());
        let words = match &link.project {
            Some(id) => project_sheet::one_of_projects(shell, &row.task, id, "tip", words, cx),
            None => words.into_any_element(),
        };
        let dot = (ix > 0).then(|| div().child("·"));
        line = line.child(div().flex().gap_2().children(dot).child(words));
    }
    line
}

/// The two texts of a finished task, one at a time: what was done, then what was asked.
fn finished(
    shell: &Shell,
    task: &TaskId,
    preview: &TaskPreview,
    ending: &Ending,
    cx: &mut Context<Shell>,
) -> Div {
    let tip = &shell.thread.tip;
    let choices = [
        (Reading::Summary, None, tr("ui.preview.summary")),
        (Reading::Request, None, tr("ui.preview.request")),
    ];
    let tabs = segmented_with(
        "task-tip-tab",
        tip.tab,
        &choices,
        cx,
        |shell, tab, _, cx| {
            shell.thread.tip.tab = tab;
            cx.notify();
        },
    );
    let read = tip.summary.as_ref().filter(|(of, _)| of == task);
    let shown: Result<SharedString, SharedString> = match (tip.tab, ending) {
        (Reading::Request, _) => (preview.description.clone())
            .map(Into::into)
            .ok_or_else(|| tr("ui.preview.title_only")),
        (_, Ending::Words(words)) => Ok(words.clone().into()),
        (_, Ending::Nothing) => Err(tr("ui.preview.no_summary")),
        (_, Ending::Document(_)) => match read.and_then(|(_, text)| text.clone()) {
            Some(Ok(text)) if text.is_empty() => Err(tr("ui.preview.no_summary")),
            Some(Ok(text)) => Ok(text),
            Some(Err(())) => Err(tr("ui.preview.unread")),
            None => Err(tr("ui.project.loading")),
        },
    };
    let text = match shown {
        Ok(text) => {
            let id = SharedString::from(format!("task-tip-text-{task}-{:?}", tip.tab));
            markdown(id, text).into_any_element()
        }
        Err(line) => muted(line).into_any_element(),
    };
    div()
        .flex()
        .flex_col()
        .gap_2()
        .child(
            div()
                .id("task-tip-tabs")
                .flex()
                .role(Role::TabList)
                .aria_label(tr("ui.preview.tabs"))
                .child(tabs),
        )
        .child(
            div()
                .id(SharedString::from(format!("task-tip-{:?}", tip.tab)))
                .max_h(px(TALLEST))
                .overflow_y_scroll()
                .child(text),
        )
}

/// `ending`: the texts of a finished task, in place of its description.
fn body(preview: &TaskPreview, links: Div, ending: Option<Div>) -> Div {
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
        .child(links)
        .child(
            div()
                .text_size(theme::text_body())
                .font_weight(FontWeight::SEMIBOLD)
                .line_clamp(3)
                .text_ellipsis()
                .child(preview.title.clone()),
        )
        .children(
            (preview.description.clone())
                .filter(|_| ending.is_none())
                .map(|text| div().text_color(c(theme::TEXT_STRONG_MUTED)).child(text)),
        )
        .children(ending)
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
