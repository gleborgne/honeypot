//! The head of the preview of a task, the same on the Board and in the Thread: every action, as
//! icons. It stays in place while the text under it scrolls. Which icons is worked out in
//! `honeypot_view::task_tools`.

use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::app::{Route, Shell};
use crate::screens::cut_notice::{named, writing, writing_icon};
use crate::screens::decisions::{self, sending};
use crate::screens::{decision_queue, machine_notice, points, row_actions, thread};
use honeypot_client::Decision;
use honeypot_ui::components::*;
use honeypot_ui::i18n::tr;
use honeypot_ui::theme::{self, c};
use honeypot_view::board::Row;
use honeypot_view::points as model;
use honeypot_view::tabs::Tab;
use honeypot_view::task_tools::{Answer, TaskTools, task_tools};
use honeypot_view::viewmodel::Choice;

pub struct Head {
    pub bar: Div,
    /// What no icon says: the options of a question, what became of the last answer.
    pub said: Option<Div>,
}

/// `first`: the keyboard enters the preview by its first button. `end`: the button of the preview
/// itself, on the right.
pub fn head(
    shell: &Shell,
    row: &Row,
    first: Option<&FocusHandle>,
    end: Option<AnyElement>,
    cx: &mut Context<Shell>,
) -> Head {
    let id = &row.task.id;
    let silent = shell.store.silent_place(id);
    let asked = row.decision.as_ref();
    let sent = asked.map_or(id.as_str(), |decision| decision.id.as_str());
    let busy = sending::busy_line(shell, sent);
    let mut tools = task_tools(row);
    if silent.is_some() {
        // No order would reach its machine.
        tools = TaskTools::default();
    } else if busy.is_some() {
        (tools.answers, tools.options) = (Vec::new(), Vec::new());
    }
    let cut = shell.store.cut_for(id).is_some();

    let mut bar = div()
        .flex()
        .flex_none()
        .items_center()
        .gap_0p5()
        .px_2()
        .py_1()
        .border_b_1()
        .border_color(c(theme::BORDER))
        .child(closing(open(row, first, cx), cx));
    for answer in &tools.answers {
        // Darker than the others: what moves the work on.
        let icon = answer_icon(row, answer, cut, cx).text_color(c(theme::TEXT));
        bar = bar.child(closing(icon, cx));
    }
    if !tools.answers.is_empty() {
        bar = bar.child(
            div()
                .flex_none()
                .w(px(1.))
                .h(px(16.))
                .mx_1()
                .bg(c(theme::BORDER)),
        );
    }
    let pending = model::pending(&row.task);
    if pending > 0 {
        let task = id.clone();
        let list = icon_button(
            format!("tool-points-{id}"),
            AppIcon::Points,
            points::label(pending),
            IconBtnKind::Ghost,
        )
        .on_click(cx.listener(move |this, _, window, cx| {
            cx.stop_propagation();
            points::show(this, &task, None, window, cx);
        }));
        bar = bar.child(closing(list, cx));
    }
    bar = bar.child(closing(row_actions::point(row, cx), cx));
    for action in tools.actions {
        bar = bar.child(row_actions::in_head(shell, row, action, cx));
    }
    let bar = bar.child(div().flex_1()).children(end);

    let news = silent.and_then(machine_notice::last_news);
    let failed = sending::failed_line(shell, sent);
    let options = asked.map(|decision| options(row, decision, &tools.options, cut, cx));
    let lines: Vec<Div> = [news, busy, failed]
        .into_iter()
        .chain([options.flatten()])
        .flatten()
        .collect();
    let said =
        (!lines.is_empty()).then(|| div().flex().flex_col().flex_none().gap_2().children(lines));
    Head { bar, said }
}

/// The preview goes away as the button is pressed, before the click, which goes no further. The
/// one kept on the right of the Board stays.
pub fn closing(button: impl IntoElement, cx: &mut Context<Shell>) -> Div {
    div()
        .flex_none()
        .child(button)
        .capture_any_mouse_up(cx.listener(|this, _, _, cx| hide(this, cx)))
}

/// What floats beside a task, on both screens.
pub fn hide(shell: &mut Shell, cx: &mut Context<Shell>) {
    let tip = shell.thread.tip.hide();
    if shell.board.hide_preview() || tip {
        cx.notify();
    }
}

/// The task, on its request when it has one.
fn open(row: &Row, first: Option<&FocusHandle>, cx: &mut Context<Shell>) -> Stateful<Div> {
    let (task, request) = (
        row.task.id.clone(),
        row.decision.as_ref().map(|d| d.id.clone()),
    );
    let label = match request {
        Some(_) => "ui.board.see_request",
        None => "ui.board.act.open",
    };
    icon_button(
        format!("tool-open-{task}"),
        AppIcon::OpenTask,
        tr(label),
        IconBtnKind::Ghost,
    )
    .when_some(first, |button, first| button.track_focus(first))
    .on_click(cx.listener(move |this, _, window, cx| {
        cx.stop_propagation();
        this.open_task(&task, window, cx);
        // It may be answered since the preview opened.
        let waits = |id| this.store.inbox.iter().any(|d| d.id == id);
        this.board.selected_request = request.clone().filter(|id| waits(id.clone()));
    }))
}

fn answer_icon(row: &Row, answer: &Answer, cut: bool, cx: &mut Context<Shell>) -> Stateful<Div> {
    let task = row.task.id.clone();
    let make = |what: &str, icon, lines| {
        icon_button_lines(
            format!("tool-{what}-{task}"),
            icon,
            lines,
            IconBtnKind::Ghost,
        )
    };
    match answer {
        Answer::ReadReport(name) => {
            let name = name.clone();
            let button = make("report", AppIcon::FileRead, vec![tr("ui.report.read")]);
            writing_icon(button, false, cx, move |this, window, cx| {
                this.open_task(&task, window, cx);
                thread::open_tab(this, Tab::Document(name.clone()), cx);
            })
        }
        Answer::Review => {
            let button = make("review", AppIcon::Diff, vec![tr("ui.board.act.review")]);
            writing_icon(button, false, cx, move |this, window, cx| {
                this.go(Route::Review(task.clone()), window, cx);
            })
        }
        Answer::Resume | Answer::Retry => {
            let (icon, label) = match answer {
                Answer::Resume => (AppIcon::Play, "ui.board.act.resume"),
                _ => (AppIcon::Refresh, "ui.board.act.retry"),
            };
            let button = make("again", icon, named(tr(label), cut));
            let run = row.task.latest_execution.clone();
            writing_icon(button, cut, cx, move |this, window, cx| {
                if let Some(run) = &run {
                    decision_queue::resume(this, &task, run, window, cx);
                }
            })
        }
        Answer::Choose(choice) => {
            let choice = *choice;
            let Some(decision) = row.decision.clone() else {
                return make("none", AppIcon::Asking, Vec::new());
            };
            let (what, icon, mut lines) = choice_words(&decision, choice);
            // To read stays possible while nobody answers.
            let cut = cut && !matches!(choice, Choice::OpenReview | Choice::ReadResult);
            if cut {
                lines = named(lines.remove(0), true);
            }
            writing_icon(make(what, icon, lines), cut, cx, move |this, window, cx| {
                decisions::run_choice(this, &decision, choice, window, cx);
            })
        }
    }
}

/// The name of the button, its icon, and the lines of its tooltip.
fn choice_words(decision: &Decision, choice: Choice) -> (&'static str, AppIcon, Vec<SharedString>) {
    let review = || {
        vec![
            decisions::review_label(decision, choice),
            decisions::review_tip(decision, choice),
        ]
    };
    match choice {
        Choice::AllowOnce => (
            "allow",
            AppIcon::CircleCheck,
            vec![tr("ui.board.act.allow")],
        ),
        Choice::Deny => ("deny", AppIcon::CircleX, vec![tr("ui.board.act.deny")]),
        Choice::Retry => ("retry", AppIcon::Refresh, vec![tr("ui.board.act.retry")]),
        Choice::OpenReview => ("review", AppIcon::Diff, review()),
        Choice::ReadResult => ("result", AppIcon::FileRead, review()),
        // Without a change to approve, it only closes the task.
        _ if decisions::is_unchanged(decision) => ("approve", AppIcon::Archive, review()),
        _ => ("approve", AppIcon::CircleCheck, review()),
    }
}

fn options(
    row: &Row,
    decision: &Decision,
    options: &[String],
    cut: bool,
    cx: &mut Context<Shell>,
) -> Option<Div> {
    let mut line = div().flex().flex_wrap().gap_2();
    for (ix, option) in options.iter().enumerate() {
        let id = format!("tool-option-{ix}-{}", row.task.id);
        let button = low(button(id, option.clone(), BtnKind::Secondary));
        let decision = decision.clone();
        let button = writing(button, cut, cx, move |this, window, cx| {
            decisions::run_choice(this, &decision, Choice::Option(ix), window, cx);
        });
        line = line.child(closing(button, cx));
    }
    (!options.is_empty()).then_some(line)
}
