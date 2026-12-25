//! The cards of the tasks in progress. The ones that wait for the human take the answer on the spot.

use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use super::{Ruler, counts, group_color, held, mono_label};
use crate::app::{Route, Shell};
use crate::screens::decisions::sending;
use crate::screens::task_tip::with_task_tip_under;
use crate::screens::{decision_queue, decisions, lifecycle, machine_notice};
use honeypot_client::{Decision, DecisionBody, TaskCard};
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trn};
use honeypot_ui::theme::{self, c};
use honeypot_view::board::{Group, Row, Tone};
use honeypot_view::board_layout::filled_columns;
use honeypot_view::task_mark::has_progress;
use honeypot_view::viewmodel::{Choice, TaskState, decision_choices};

/// The longest option of a question that still fits a button of a card.
const SHORT_OPTION: usize = 28;

/// Tasks stopped together (the computer restarted): one button takes them all up again.
pub(super) fn resume_all(
    shell: &Shell,
    rows: &[Row],
    cx: &mut Context<Shell>,
) -> Option<AnyElement> {
    let stopped: Vec<&TaskCard> = rows
        .iter()
        .filter(|row| row.decision.is_none())
        .filter(|row| shell.store.silent_place(&row.task.id).is_none())
        .filter_map(|row| shell.store.task(&row.task.id))
        .collect();
    lifecycle::resume_all_button(shell, "board-resume-all", &stopped, cx)
        .map(|b| b.into_any_element())
}

pub(super) fn grid(
    shell: &Shell,
    rows: &[Row],
    content: f32,
    ruler: &Ruler,
    cx: &mut Context<Shell>,
) -> Div {
    let columns = filled_columns(content, rows.len());
    let mut cards = div().grid().grid_cols(columns).gap_4();
    for (ix, row) in rows.iter().enumerate() {
        let first = ix < usize::from(columns);
        let view = card(shell, row, first.then_some((ruler, ix)), cx);
        cards = cards.child(with_task_tip_under(view, row, shell, cx));
    }
    cards
}

/// The place of the buttons among the children of a card.
const BUTTONS: usize = 3;

/// The space left around a card the Board scrolls to.
const REVEAL_MARGIN: Pixels = px(12.);

/// One task: where it stands and, when it waits for the human, the answers. `first`: its place
/// in the first row, whose buttons must stay in view.
/// Scrolls the Board, once, just enough to show the card it is laid over.
fn reveal(shell: &Shell) -> impl IntoElement {
    let hidden = shell.queue.back_hidden.clone();
    let scroll = shell.board.scroll.clone();
    canvas(
        move |bounds, window, _| {
            if !hidden.replace(false) {
                return;
            }
            let (view, mut offset) = (scroll.bounds(), scroll.offset());
            if bounds.top() < view.top() {
                offset.y += view.top() - bounds.top() + REVEAL_MARGIN;
            } else if bounds.bottom() > view.bottom() {
                offset.y -= bounds.bottom() - view.bottom() + REVEAL_MARGIN;
            } else {
                return;
            }
            window.on_next_frame(move |window, _| {
                scroll.set_offset(offset);
                window.refresh();
            });
        },
        |_, _, _, _| {},
    )
    .absolute()
    .inset_0()
}

fn card(
    shell: &Shell,
    row: &Row,
    first: Option<(&Ruler, usize)>,
    cx: &mut Context<Shell>,
) -> Stateful<Div> {
    let task = &row.task;
    let id = task.id.clone();
    let yours = row.group == Group::YourTurn;
    // Its machine does not answer: what is shown may be over.
    let silent = shell.store.silent_place(&task.id);
    let alert = !yours && silent.is_none() && row.tone == Tone::Alert;
    let color = silent.is_none().then(|| group_color(row.group));
    let shape = match first.filter(|_| yours) {
        Some((ruler, ix)) => ruler.card(div(), ix, BUTTONS),
        None => div(),
    };
    let shape = shape
        .id(format!("card-{}", task.id))
        .flex()
        .flex_col()
        .min_w_0()
        .rounded(theme::radius_section())
        .border_1()
        .cursor_pointer()
        .role(Role::Button)
        .aria_label(task.title.clone())
        .on_click(cx.listener(move |this, _, window, cx| this.open_task(&id, window, cx)));
    let shape = if yours {
        shape
            .gap_3()
            .p(px(18.))
            .border_color(c(theme::ACCENT))
            .bg(c(theme::SURFACE))
    } else {
        shape
            .gap_2()
            .px(px(18.))
            .py(px(14.))
            .border_color(c(theme::BORDER))
            .bg(c(theme::SURFACE))
            .hover(|s| s.bg(c(theme::SURFACE_SOFT)))
    };
    let shape = match silent {
        Some(_) => machine_notice::stale(shape),
        None => shape,
    };
    // Two lines at most; the task shows the whole text.
    let sentence = div()
        .flex_1()
        .min_w_0()
        .line_height(px(22.))
        .line_clamp(2)
        .text_ellipsis()
        .child(row.sentence.clone());
    let sentence = if yours {
        sentence.min_h(px(44.)).text_size(theme::text_lead())
    } else {
        sentence.text_color(c(if alert {
            theme::DANGER
        } else {
            theme::TEXT_STRONG_MUTED
        }))
    };
    let sentence = match silent {
        Some(_) => sentence.text_color(c(theme::TEXT_SUBTLE)),
        None => sentence,
    };
    let badge = machine_notice::badge(&shell.store, &task.id);
    // Three cards side by side: a machine leaves no room for a bar that can be read.
    let crowded = yours && badge.is_some();
    // After a pass through the requests, the keyboard comes back to its card.
    let back = yours && shell.queue.back_on.as_ref() == Some(&task.id);
    focusable(shape.when(back, |card| {
        card.relative()
            .track_focus(&shell.queue.back_focus)
            .child(reveal(shell))
    }))
    .child(
        div()
            .flex()
            .gap_3()
            .child(div().flex_none().pt(px(8.)).child(status_dot(color)))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .line_clamp(2)
                    .text_ellipsis()
                    .text_size(theme::text_heading())
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(task.title.clone()),
            )
            .child(muted(row.when.clone()).flex_none().pt(px(3.))),
    )
    .child(
        div()
            .flex()
            .gap_1p5()
            .children(alert.then(|| {
                div()
                    .pt(px(3.))
                    .child(icon_colored(AppIcon::Stuck, ICON_SMALL, theme::DANGER))
            }))
            .child(sentence),
    )
    .child(div().flex_1())
    .children(yours.then(|| {
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .children(card_actions(shell, row, cx))
            .children((row.more > 0).then(|| muted(trn("ui.board.more", row.more))))
    }))
    .children(
        silent
            .filter(|_| !yours)
            .and_then(machine_notice::last_news),
    )
    .children(yours.then(|| held::line(shell, &task.id, cx)).flatten())
    .child(
        div()
            .flex()
            .items_center()
            .gap(px(10.))
            .child(mono_label(honeypot_view::board::linked_text(task)).max_w(relative(0.4)))
            .children(badge)
            .child(
                // Unknown: the room stays, the empty bar does not.
                progress_bar(row.done, color.unwrap_or(theme::PLACEHOLDER))
                    .flex_1()
                    .when(!has_progress(row) || crowded, |bar| bar.invisible()),
            )
            .child(muted(row.progress.clone()).flex_none())
            .children(task.status.is_some().then(|| counts(task))),
    )
}

/// The two buttons of a card: the answer that moves the work on, then the other one. The card of
/// the task list shows them too.
pub fn card_actions(shell: &Shell, row: &Row, cx: &mut Context<Shell>) -> Vec<AnyElement> {
    let id = &row.task.id;
    // No answer would reach its machine.
    if let Some(away) = shell.store.silent_place(id) {
        let news = machine_notice::last_news(away);
        return news
            .map(IntoElement::into_any_element)
            .into_iter()
            .collect();
    }
    let sent = match &row.decision {
        Some(decision) => decision.id.as_str(),
        None => id.as_str(),
    };
    if let Some(line) = sending::busy_line(shell, sent) {
        return vec![line.into_any_element()];
    }
    let mut buttons = answers(row, cx);
    if let Some(line) = sending::failed_line(shell, sent) {
        buttons.insert(0, line.w_full().into_any_element());
    }
    buttons
}

fn answers(row: &Row, cx: &mut Context<Shell>) -> Vec<AnyElement> {
    let id = &row.task.id;
    let answer = |decision: &Decision,
                  slot: usize,
                  label: SharedString,
                  choice: Choice,
                  cx: &mut Context<Shell>| {
        let decision = decision.clone();
        let kind = if slot == 0 {
            BtnKind::Primary
        } else {
            BtnKind::Secondary
        };
        tall(button(format!("act-{slot}-{id}"), label, kind))
            .on_click(cx.listener(move |this, _, window, cx| {
                cx.stop_propagation();
                decisions::run_choice(this, &decision, choice, window, cx);
            }))
            .into_any_element()
    };
    // The card opens the task by itself: these say so with a button.
    let open_text = |cx: &mut Context<Shell>| {
        let task = id.clone();
        tall(button(
            format!("answer-{id}"),
            tr("ui.board.act.answer"),
            BtnKind::Primary,
        ))
        .on_click(cx.listener(move |this, _, window, cx| {
            cx.stop_propagation();
            this.open_task(&task, window, cx);
        }))
        .into_any_element()
    };
    let open_icon = |name: AppIcon, cx: &mut Context<Shell>| {
        let task = id.clone();
        square_button(
            format!("open-{id}"),
            name,
            vec![tr("ui.board.act.open")],
            SquareKind::Outline,
        )
        .on_click(cx.listener(move |this, _, window, cx| {
            cx.stop_propagation();
            this.open_task(&task, window, cx);
        }))
        .into_any_element()
    };
    let Some(decision) = &row.decision else {
        return without_request(row, open_icon(AppIcon::OpenTask, cx), cx);
    };
    match &decision.body {
        DecisionBody::Question { options, .. } => {
            let short = options
                .iter()
                .all(|o| o.chars().count() <= SHORT_OPTION && !o.contains('\n'));
            if options.is_empty() || !short {
                return vec![open_text(cx)];
            }
            let mut buttons: Vec<AnyElement> = options
                .iter()
                .take(2)
                .enumerate()
                .map(|(ix, option)| {
                    answer(decision, ix, option.clone().into(), Choice::Option(ix), cx)
                })
                .collect();
            if options.len() > 2 {
                buttons.push(open_icon(AppIcon::OpenTask, cx));
            }
            buttons
        }
        DecisionBody::Permission { .. } => vec![
            answer(decision, 0, tr("ui.board.act.allow"), Choice::AllowOnce, cx),
            answer(decision, 1, tr("ui.board.act.deny"), Choice::Deny, cx),
        ],
        DecisionBody::PlanReview { .. } => vec![
            answer(
                decision,
                0,
                tr("ui.board.act.run_plan"),
                Choice::ApprovePlan,
                cx,
            ),
            open_icon(AppIcon::Edit, cx),
        ],
        DecisionBody::DiffReview { .. } => {
            let mut buttons: Vec<AnyElement> = decision_choices(&decision.body)
                .into_iter()
                .enumerate()
                .map(|(ix, choice)| {
                    let label = decisions::review_label(decision, choice);
                    answer(decision, ix, label, choice, cx)
                })
                .collect();
            buttons.push(open_icon(AppIcon::OpenTask, cx));
            buttons
        }
        DecisionBody::StepFailure { .. } => vec![
            answer(decision, 0, tr("ui.board.act.retry"), Choice::Retry, cx),
            open_icon(AppIcon::OpenTask, cx),
        ],
        DecisionBody::TaskProposal { .. } | DecisionBody::StuckAlert { .. } => vec![open_text(cx)],
    }
}

/// A stopped or finished run that asks nothing by itself: review it, or take it up again.
fn without_request(row: &Row, open: AnyElement, cx: &mut Context<Shell>) -> Vec<AnyElement> {
    let task = row.task.id.clone();
    let act = |label: SharedString| tall(button(format!("act-0-{task}"), label, BtnKind::Primary));
    match (
        TaskState::of_status(row.task.status, false),
        row.task.latest_execution.clone(),
    ) {
        (TaskState::Review, _) => {
            let task = task.clone();
            vec![
                act(tr("ui.board.act.review"))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.go(Route::Review(task.clone()), window, cx);
                    }))
                    .into_any_element(),
                open,
            ]
        }
        (TaskState::Failed | TaskState::Interrupted, Some(execution)) => vec![
            act(tr("ui.board.act.resume"))
                .on_click(cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    decision_queue::resume(this, &task, &execution, window, cx);
                }))
                .into_any_element(),
            open,
        ],
        _ => vec![open],
    }
}
