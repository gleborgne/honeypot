//! The page of the decision queue, the bar that brings back to it, and what the Board says after.

use gpui_kit::component::input::Input;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use honeypot_core::{ExecutionId, TaskId};

use super::{is_elsewhere, pass, revisit, sent_id, take_arrivals};
use crate::app::{CloseDialog, Route, Shell};
use crate::screens::decisions::{self, sending};
use crate::screens::{board, task_filter};
use honeypot_client::{Decision, DecisionBody};
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trf, trn};
use honeypot_ui::theme::{self, c};
use honeypot_view::board::{Row, Tone, linked_text};
use honeypot_view::decision_queue::{Counts, Item, Key, Position, State};
use honeypot_view::dependents::{frees_them, held_by};
use honeypot_view::viewmodel::quick_review_of;

/// The width of the page: a line of text stays readable.
const PAGE: f32 = 860.;

/// "Task 2 of 8 · request 1 of 3"; a task that asks once does not count its requests.
fn position_text(at: Position) -> String {
    let of = |key: &str, n: usize, total: usize| {
        trf(key, &[("n", n.to_string()), ("total", total.to_string())]).to_string()
    };
    let task = of("ui.queue.task_of", at.task, at.tasks);
    if at.requests < 2 {
        return task;
    }
    let request = of("ui.queue.request_of", at.request, at.requests);
    format!("{task} · {request}")
}

/// What became of the visit, each number apart. A zero is left out.
fn counts_parts(counts: Counts) -> Vec<(AppIcon, SharedString)> {
    [
        (AppIcon::CircleCheck, "ui.queue.handled", counts.handled),
        (AppIcon::Waiting, "ui.queue.deferred", counts.deferred),
        (AppIcon::External, "ui.queue.elsewhere", counts.elsewhere),
        (AppIcon::Inbox, "ui.queue.new", counts.new),
    ]
    .into_iter()
    .filter(|(_, _, n)| *n > 0)
    .map(|(mark, key, n)| (mark, trn(key, n)))
    .collect()
}

fn counts_line(counts: Counts) -> Div {
    let mut line = div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap_x_4()
        .gap_y_1()
        .text_size(theme::text_secondary())
        .text_color(c(theme::TEXT_SUBTLE));
    for (mark, text) in counts_parts(counts) {
        line = line.child(
            div()
                .flex()
                .items_center()
                .gap_1p5()
                .child(icon(mark, ICON_SMALL))
                .child(text),
        );
    }
    line
}

/// Escape, one layer at a time: a dialog, then the field being typed in, then the queue.
fn escape(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    if shell.close_top_dialog(cx) {
        cx.notify();
    } else if shell.decisions.is_typing(window, cx) {
        shell.queue.heading.focus(window, cx);
    } else {
        shell.go(Route::Board, window, cx);
    }
}

pub fn render(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) -> AnyElement {
    crate::focus::claim_focus(shell, &shell.queue.heading, window, cx);
    let item = shell.queue.current().cloned();
    let counts = shell
        .queue
        .queue()
        .map(|queue| queue.counts())
        .unwrap_or_default();
    let title = match shell.queue.queue().and_then(|queue| queue.position()) {
        Some(at) => position_text(at),
        None => tr("ui.queue.done").to_string(),
    };
    let content = match &item {
        Some(item) => one(shell, item, window, cx),
        None => end(counts, cx),
    };
    // The first request comes once the queue is read: only the next ones are asked for.
    let id = ("queue-item", usize::from(shell.queue.queue().is_some()));
    let page = div()
        .flex()
        .flex_col()
        .gap_5()
        .w_full()
        .max_w(px(PAGE))
        .mx_auto()
        .px_6()
        .pt_6()
        .pb(px(40.))
        .child(head(shell, title, counts, item.as_ref(), cx))
        .child((shell.veils).turning(id, item.map(|item| item.key), theme::BG, content));
    div()
        .id("decision-queue")
        .key_context("Decisions")
        .size_full()
        .overflow_y_scroll()
        .track_scroll(&shell.queue.scroll)
        .on_action(cx.listener(|this, _: &CloseDialog, window, cx| escape(this, window, cx)))
        .child(page)
        .into_any_element()
}

/// Always at the same place, however long the request is, and before its answers for the keyboard.
fn moves(item: &Item, cx: &mut Context<Shell>) -> Div {
    let task = item.task.clone();
    let open = square_button(
        "queue-open",
        AppIcon::OpenTask,
        vec![tr("ui.board.act.open")],
        SquareKind::Outline,
    )
    .on_click(cx.listener(move |this, _, window, cx| this.open_task(&task, window, cx)));
    let pass_button = with_tooltip(
        // As high as the square buttons beside it.
        tall(button_with_icon(
            "queue-pass",
            AppIcon::Waiting,
            tr("ui.queue.pass"),
            BtnKind::Secondary,
        )),
        tr("ui.queue.pass_tip"),
    );
    let pass_button = if item.state == State::Sending {
        disabled(pass_button)
    } else {
        pass_button.on_click(cx.listener(|this, _, window, cx| pass(this, window, cx)))
    };
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap_2()
        .child(pass_button)
        // The card of a stopped run already opens the task.
        .children(matches!(item.key, Key::Request { .. }).then_some(open))
}

fn head(
    shell: &Shell,
    title: String,
    counts: Counts,
    item: Option<&Item>,
    cx: &mut Context<Shell>,
) -> Div {
    let going = item.is_some();
    // Their button already says how many came.
    let said = Counts { new: 0, ..counts };
    let back = square_button(
        "queue-leave",
        AppIcon::Back,
        vec![tr("ui.queue.leave"), tr("ui.queue.leave_tip")],
        SquareKind::Outline,
    )
    .on_click(cx.listener(|this, _, window, cx| this.go(Route::Board, window, cx)));
    let heading = div()
        .id("queue-heading")
        .track_focus(&shell.queue.heading)
        .focus_visible(theme::focus_ring)
        .rounded(theme::radius_tiny())
        .role(Role::Heading)
        .aria_level(1)
        .aria_label(title.clone())
        .min_w_0()
        .child(page_title(title));
    div()
        .flex()
        .flex_col()
        .gap_2()
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_3()
                .child(back)
                .child(div().flex_1().min_w_0().child(div().flex().child(heading)))
                // At the end of the visit, the page itself offers them.
                .children((going && counts.new > 0).then(|| arrivals_button(counts.new, cx)))
                .children(
                    item.filter(|item| !is_elsewhere(item))
                        .map(|item| moves(item, cx)),
                ),
        )
        // The end page gives the same numbers, larger.
        .children((going && !counts_parts(said).is_empty()).then(|| counts_line(said)))
}

fn arrivals_button(new: usize, cx: &mut Context<Shell>) -> Stateful<Div> {
    with_tooltip(
        button_with_icon(
            "queue-new",
            AppIcon::Inbox,
            trf("ui.queue.take_new", &[("n", new.to_string())]),
            BtnKind::Secondary,
        ),
        tr("ui.queue.take_new_tip"),
    )
    .on_click(cx.listener(|this, _, window, cx| take_arrivals(this, window, cx)))
}

// ---------------------------------------------------------------- one item

fn one(shell: &mut Shell, item: &Item, window: &mut Window, cx: &mut Context<Shell>) -> Div {
    if is_elsewhere(item) {
        return elsewhere(shell, item, cx);
    }
    let run = match &item.key {
        Key::Request { run, .. } => Some(run.clone()),
        Key::Recovery { run, .. } => run.clone(),
    };
    let mut decision = shell
        .store
        .inbox
        .iter()
        .find(|decision| Key::of(decision) == item.key)
        .cloned();
    // The service may drop the request before it confirms the answer: the card stays till then.
    match &decision {
        Some(decision) => shell.queue.keep_shown(decision),
        None if item.state == State::Sending => decision = shell.queue.kept(&item.key),
        None => {}
    }
    let ask = match (&item.key, &decision) {
        (Key::Recovery { .. }, _) => stopped(shell, &item.task, cx),
        (_, Some(decision)) => decisions::decision_card(shell, decision, window, cx)
            .border_color(c(theme::ACCENT))
            .children(consequence(decision)),
        (_, None) => card()
            .p_4()
            .children(sending::busy_line(shell, sent_id(&item.key))),
    };
    div()
        .flex()
        .flex_col()
        .gap_4()
        .child(ask)
        .children(alerts(shell, &item.task, run.as_ref(), cx))
        .children(dependents(shell, &item.task, decision.as_ref(), cx))
}

/// What a yes starts, written on the card: a tooltip is not read by everyone.
fn consequence(decision: &Decision) -> Option<Div> {
    // A blocker: the card does not offer the yes.
    if quick_review_of(&decision.body).is_some_and(|rule| rule.is_blocked()) {
        return None;
    }
    let key = match &decision.body {
        DecisionBody::DiffReview {
            last_step: true, ..
        } => "ui.queue.then.last",
        DecisionBody::DiffReview { .. } => "ui.queue.then.next",
        DecisionBody::PlanReview { .. } => "ui.queue.then.plan",
        _ => return None,
    };
    Some(note(AppIcon::Info, tr(key)))
}

fn note(mark: AppIcon, text: SharedString) -> Div {
    div()
        .flex()
        .gap_1p5()
        .text_size(theme::text_secondary())
        .text_color(c(theme::TEXT_SUBTLE))
        .child(div().flex_none().pt(px(2.)).child(icon(mark, ICON_SMALL)))
        .child(div().flex_1().min_w_0().child(text))
}

fn row_of(shell: &Shell, task: &TaskId) -> Option<Row> {
    let board = task_filter::board_of(shell, None);
    board.your_turn.into_iter().find(|row| &row.task.id == task)
}

/// A run that stopped, or that waits for a review, without a request: what the Board offers.
fn stopped(shell: &Shell, task: &TaskId, cx: &mut Context<Shell>) -> Div {
    let Some(row) = row_of(shell, task) else {
        return card()
            .p_4()
            .children(sending::busy_line(shell, task.as_str()));
    };
    let alert = row.tone == Tone::Alert;
    let (mark, bg, fg) = if alert {
        (AppIcon::Failure, theme::DANGER_BG, theme::DANGER)
    } else {
        (AppIcon::HumanGate, theme::KIND_REVIEW_BG, theme::LINK)
    };
    card()
        .gap_3()
        .p_4()
        .border_color(c(theme::ACCENT))
        .child(
            div()
                .flex()
                .items_center()
                .gap_3()
                .child(icon_badge(mark, bg, fg))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(row.task.title.clone()),
                        )
                        .child(
                            div()
                                .text_size(theme::text_meta())
                                .text_color(c(theme::TEXT_SUBTLE))
                                .child(format!("{} · {}", linked_text(&row.task), row.progress)),
                        ),
                )
                .child(muted(row.when.clone()).flex_none()),
        )
        .child(
            div()
                .when(alert, |text| text.text_color(c(theme::DANGER)))
                .child(row.sentence.clone()),
        )
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_2()
                .children(board::card_actions(shell, &row, cx)),
        )
}

/// The stall alerts of the task: those of the same run, then the others, whose run is named.
fn alerts(
    shell: &Shell,
    task: &TaskId,
    run: Option<&ExecutionId>,
    cx: &mut Context<Shell>,
) -> Vec<Div> {
    let mut runs: Vec<(ExecutionId, Vec<Decision>)> = Vec::new();
    for alert in &shell.store.inbox {
        if &alert.task != task || !matches!(alert.body, DecisionBody::StuckAlert { .. }) {
            continue;
        }
        match runs.iter_mut().find(|(id, _)| *id == alert.execution) {
            Some((_, alerts)) => alerts.push(alert.clone()),
            None => runs.push((alert.execution.clone(), vec![alert.clone()])),
        }
    }
    runs.sort_by_key(|(id, _)| Some(id) != run);
    runs.iter()
        .map(|(id, alerts)| {
            let other = Some(id) != run;
            div()
                .flex()
                .flex_col()
                .gap_1()
                .children(
                    other.then(|| {
                        section_label(trf("ui.queue.other_run", &[("run", id.to_string())]))
                    }),
                )
                .child(decisions::alerts_card(alerts, cx))
        })
        .collect()
}

/// The tasks this one holds, and whether the answer frees them.
fn dependents(
    shell: &Shell,
    task: &TaskId,
    decision: Option<&Decision>,
    cx: &mut Context<Shell>,
) -> Option<Div> {
    let held = held_by(task, &shell.store.board);
    if held.is_empty() {
        return None;
    }
    let key = if decision.is_some_and(frees_them) {
        "ui.queue.held.freed"
    } else {
        "ui.queue.held.still"
    };
    Some(
        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(section_label_icon(
                AppIcon::Workflow,
                trn("ui.board.held", held.len()),
            ))
            .child(board::held_links("queue", &held, cx))
            .child(muted(tr(key))),
    )
}

/// The request is no longer asked: say so, and what became of the answer the human was giving.
fn elsewhere(shell: &mut Shell, item: &Item, cx: &mut Context<Shell>) -> Div {
    let id = sent_id(&item.key).to_owned();
    let title = shell
        .store
        .board_task(&item.task)
        .map(|task| task.title.clone())
        .unwrap_or_default();
    let unused = sending::unused(shell, &id)
        .map(|words| div().child(trf("ui.queue.unused", &[("answer", words.to_string())])));
    // The words typed and not sent: they can still be copied.
    let draft = shell.decisions.draft(&id, cx);
    let task = item.task.clone();
    card()
        .gap_3()
        .p_4()
        .child(
            div()
                .flex()
                .items_center()
                .gap_3()
                .child(icon_badge(
                    AppIcon::CircleCheck,
                    theme::SUCCESS_BG,
                    theme::SUCCESS_TEXT,
                ))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(tr("ui.queue.gone")),
                        )
                        .child(muted(title)),
                ),
        )
        .child(div().child(tr("ui.queue.gone_text")))
        .children(unused)
        .children(draft.map(|input| {
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(section_label(tr("ui.queue.draft")))
                .child(Input::new(&input))
        }))
        .child(
            div()
                .flex()
                .flex_wrap()
                .gap_2()
                .child(
                    button("queue-continue", tr("ui.queue.continue"), BtnKind::Primary)
                        .on_click(cx.listener(|this, _, window, cx| pass(this, window, cx))),
                )
                .child(
                    button_with_icon(
                        "queue-open",
                        AppIcon::OpenTask,
                        tr("ui.board.act.open"),
                        BtnKind::Ghost,
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.open_task(&task, window, cx);
                    })),
                ),
        )
}

// ---------------------------------------------------------------- the end

/// Everything was seen once: the numbers, then what can still be done.
fn end(counts: Counts, cx: &mut Context<Shell>) -> Div {
    let mut lines = div().flex().flex_col().gap_2();
    for (mark, text) in counts_parts(counts) {
        lines = lines.child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(icon_colored(mark, ICON, theme::TEXT_SUBTLE))
                .child(text),
        );
    }
    let again = (counts.deferred > 0).then(|| {
        button_with_icon(
            "queue-again",
            AppIcon::Refresh,
            trn("ui.queue.again", counts.deferred),
            BtnKind::Secondary,
        )
        .on_click(cx.listener(|this, _, window, cx| revisit(this, window, cx)))
    });
    let new = (counts.new > 0).then(|| arrivals_button(counts.new, cx));
    card()
        .gap_4()
        .p_5()
        .child(lines)
        .children((counts.deferred > 0).then(|| muted(tr("ui.queue.still_open"))))
        .child(
            div()
                .flex()
                .flex_wrap()
                .gap_2()
                .child(
                    button_with_icon(
                        "queue-board",
                        AppIcon::NavBoard,
                        tr("ui.queue.to_board"),
                        BtnKind::Primary,
                    )
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.go(Route::Board, window, cx);
                    })),
                )
                .children(new)
                .children(again),
        )
}

// ---------------------------------------------------------------- outside the page

/// Over the task, its details or its review, opened from the queue: where it stands, the way back.
pub fn bar(shell: &Shell, cx: &mut Context<Shell>) -> Option<Div> {
    let about = matches!(
        shell.route,
        Route::Thread | Route::Cockpit | Route::Review(_)
    );
    let queue = shell.queue.queue().filter(|_| about)?;
    let text = match queue.position() {
        Some(at) => position_text(at),
        None => tr("ui.queue.done").to_string(),
    };
    Some(
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap_3()
            .px_4()
            .py_2()
            .bg(c(theme::YOUR_TURN_BG))
            .border_b_1()
            .border_color(c(theme::BORDER))
            .child(
                button_with_icon(
                    "queue-back",
                    AppIcon::Back,
                    tr("ui.queue.back"),
                    BtnKind::Secondary,
                )
                .on_click(cx.listener(|this, _, window, cx| {
                    this.review.from = None;
                    this.go(Route::Decisions, window, cx);
                })),
            )
            .child(div().flex_1().min_w_0().truncate().child(text))
            .child(
                icon_button(
                    "queue-quit",
                    AppIcon::Close,
                    tr("ui.queue.leave"),
                    IconBtnKind::Ghost,
                )
                .on_click(cx.listener(|this, _, window, cx| {
                    this.review.from = None;
                    this.go(Route::Board, window, cx);
                })),
            ),
    )
}

/// On the Board after a visit: what was done, what still waits. Until the human closes it.
pub fn summary(shell: &Shell, cx: &mut Context<Shell>) -> Option<Div> {
    let counts = shell.queue.last?;
    // Left at once: there is nothing to say.
    if counts_parts(counts).is_empty() {
        return None;
    }
    Some(
        div()
            .flex()
            .items_center()
            .gap_3()
            .pl_4()
            .pr_2()
            .py_2()
            .rounded(theme::radius_small())
            .bg(c(theme::SURFACE_SOFT))
            .border_1()
            .border_color(c(theme::BORDER))
            .child(counts_line(counts).flex_1().min_w_0())
            .child(
                icon_button(
                    "queue-summary-close",
                    AppIcon::Close,
                    tr("ui.icons.close"),
                    IconBtnKind::Ghost,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.queue.last = None;
                    cx.notify();
                })),
            ),
    )
}

#[cfg(test)]
mod tests {
    use super::{Counts, Position, counts_parts, position_text};

    #[test]
    fn a_task_that_asks_once_does_not_count_its_requests() {
        honeypot_i18n::set_locale("en");
        let mut at = Position {
            task: 2,
            tasks: 8,
            request: 1,
            requests: 1,
        };
        assert_eq!(position_text(at), "Task 2 of 8");
        at.requests = 3;
        assert_eq!(position_text(at), "Task 2 of 8 · request 1 of 3");
    }

    #[test]
    fn the_numbers_of_a_visit_are_said_apart_and_zeros_left_out() {
        let counts = Counts {
            handled: 3,
            deferred: 1,
            left: 4,
            ..Counts::default()
        };
        assert_eq!(counts_parts(counts).len(), 2);
        assert!(counts_parts(Counts::default()).is_empty());
    }
}
