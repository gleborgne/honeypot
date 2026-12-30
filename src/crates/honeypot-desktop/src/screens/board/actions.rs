//! The buttons of a card that waits for the human: the answers it takes on the spot, and the one
//! that opens the task. The card of the task list shows them too.

use gpui_kit::*;

use crate::app::{Route, Shell};
use crate::screens::cut_notice::{writing, writing_main};
use crate::screens::decisions::sending;
use crate::screens::{cut_notice, decision_queue, decisions, lifecycle, machine_notice, thread};
use honeypot_client::{Decision, DecisionBody, TaskCard};
use honeypot_ui::components::*;
use honeypot_ui::i18n::tr;
use honeypot_view::board::{Row, changed_nothing};
use honeypot_view::request_summary::irreversible;
use honeypot_view::tabs::Tab;
use honeypot_view::team::team_sentence;
use honeypot_view::thread::{ReportOffer, report_offer};
use honeypot_view::viewmodel::{Choice, TaskState, decision_choices};

/// The longest option of a question that still fits a button of a card.
const SHORT_OPTION: usize = 28;

/// The words of the button when the answer has to be written.
const ANSWER: &str = "ui.board.act.answer";

/// How the answers of a card look. One dark button on the Board, on its first card: seven of them
/// would ask for the same attention.
#[derive(Clone, Copy)]
pub(super) struct Look {
    main: BtnKind,
    other: BtnKind,
}

impl Look {
    pub const DARK: Self = Self {
        main: BtnKind::Primary,
        other: BtnKind::Secondary,
    };
    pub const LIGHT: Self = Self {
        main: BtnKind::Secondary,
        other: BtnKind::Secondary,
    };
    pub const ON_HONEY: Self = Self {
        main: BtnKind::HoneyMain,
        other: BtnKind::Honey,
    };
}

pub(super) struct Actions {
    /// The answer that moves the work on, then the other one; or what became of the last one.
    pub answers: Vec<AnyElement>,
    /// Last on every card. `None` when an answer already opens the task.
    pub open: Option<AnyElement>,
}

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
    let button = lifecycle::resume_all_button(shell, "board-resume-all", &stopped, cx)?;
    if shell.store.last_known().is_none() {
        return Some(button.into_any_element());
    }
    let same = button_with_icon(
        "board-resume-all",
        AppIcon::Play,
        tr("ui.calm.resume_all"),
        BtnKind::Ghost,
    );
    let same = with_tooltip(disabled(same), cut_notice::refused());
    Some(same.into_any_element())
}

pub fn card_actions(shell: &Shell, row: &Row, cx: &mut Context<Shell>) -> Vec<AnyElement> {
    let actions = of(shell, row, Look::DARK, cx);
    actions.answers.into_iter().chain(actions.open).collect()
}

pub(super) fn of(shell: &Shell, row: &Row, look: Look, cx: &mut Context<Shell>) -> Actions {
    let id = &row.task.id;
    // No answer would reach its machine.
    if let Some(away) = shell.store.silent_place(id) {
        let news = machine_notice::last_news(away).map(IntoElement::into_any_element);
        return Actions {
            answers: news.into_iter().collect(),
            open: Some(open_task(row, cx)),
        };
    }
    let sent = match &row.decision {
        Some(decision) => decision.id.as_str(),
        None => id.as_str(),
    };
    if let Some(line) = sending::busy_line(shell, sent) {
        return Actions {
            answers: vec![line.into_any_element()],
            open: None,
        };
    }
    let cut = shell.store.cut_for(id).is_some();
    // Read before the review: nobody approves a work they know nothing of.
    let report = report_offer(&row.task, row.decision.as_ref());
    let first = report.is_some_and(|report| report.first);
    let answers_look = Look {
        main: if first { look.other } else { look.main },
        ..look
    };
    let (mut answers, opens) = match &row.decision {
        Some(decision) => to_request(row, decision, answers_look, cut, cx),
        None => (without_request(row, answers_look, cut, cx), false),
    };
    if let Some(report) = report {
        let place = if first { 0 } else { answers.len() };
        answers.insert(place, read_report(row, report, look, cx));
    }
    if let Some(line) = sending::failed_line(shell, sent) {
        answers.insert(0, line.w_full().into_any_element());
    }
    Actions {
        answers,
        open: (!opens).then(|| open_task(row, cx)),
    }
}

/// The report of the work the human is asked to review: reading it may be all they need.
fn read_report(
    row: &Row,
    report: ReportOffer<'_>,
    look: Look,
    cx: &mut Context<Shell>,
) -> AnyElement {
    let (task, name) = (row.task.id.clone(), report.document.to_owned());
    let kind = if report.first { look.main } else { look.other };
    let button = button(format!("report-{task}"), tr("ui.report.read"), kind);
    card_button(button)
        .on_click(cx.listener(move |this, _, window, cx| {
            cx.stop_propagation();
            this.open_task(&task, window, cx);
            thread::open_tab(this, Tab::Document(name.clone()), cx);
        }))
        .into_any_element()
}

/// On the line of the list: "Allow" and "Deny" when `asked`, or what became of the answer given
/// there. `None`: the line keeps its progress.
pub(super) fn on_line(
    shell: &Shell,
    row: &Row,
    asked: bool,
    cx: &mut Context<Shell>,
) -> Option<Vec<AnyElement>> {
    let id = &row.task.id;
    let decision = row.decision.as_ref()?;
    if shell.store.silent_place(id).is_some() {
        return None;
    }
    if let Some(line) = sending::busy_line(shell, decision.id.as_str()) {
        return Some(vec![line.into_any_element()]);
    }
    let cut = shell.store.cut_for(id).is_some();
    let failed = sending::failed_line(shell, decision.id.as_str());
    if !asked {
        return failed.map(|line| vec![line.into_any_element()]);
    }
    if cannot_be_undone(&decision.body) {
        let failed = failed.map(IntoElement::into_any_element);
        let see = open_to(row, "ui.board.act.see_request", low, Look::DARK, false, cx);
        return Some(failed.into_iter().chain([see]).collect());
    }
    let choices = [
        (tr("ui.board.act.allow"), Choice::AllowOnce),
        (tr("ui.board.act.deny"), Choice::Deny),
    ];
    let failed = failed.map(IntoElement::into_any_element);
    let mut line: Vec<AnyElement> = failed.into_iter().collect();
    for (slot, choice) in choices.into_iter().enumerate() {
        line.push(answer(
            row,
            decision,
            slot,
            choice,
            low,
            Look::DARK,
            cut,
            cx,
        ));
    }
    Some(line)
}

fn open_task(row: &Row, cx: &mut Context<Shell>) -> AnyElement {
    let task = row.task.id.clone();
    card_square(square_button(
        format!("open-{task}"),
        AppIcon::OpenTask,
        vec![tr("ui.board.act.open")],
        SquareKind::Outline,
    ))
    .on_click(cx.listener(move |this, _, window, cx| {
        cx.stop_propagation();
        this.open_task(&task, window, cx);
    }))
    .into_any_element()
}

#[allow(clippy::too_many_arguments)]
fn answer(
    row: &Row,
    decision: &Decision,
    slot: usize,
    (label, choice): (SharedString, Choice),
    shape: fn(Stateful<Div>) -> Stateful<Div>,
    look: Look,
    cut: bool,
    cx: &mut Context<Shell>,
) -> AnyElement {
    // Nothing says which answer of a question is right: none of them stands out.
    let main = slot == 0 && !matches!(decision.body, DecisionBody::Question { .. });
    let kind = if main { look.main } else { look.other };
    let button = shape(button(format!("act-{slot}-{}", row.task.id), label, kind))
        .font_weight(FontWeight::SEMIBOLD);
    // To read stays possible while nobody answers.
    let cut = cut && !matches!(choice, Choice::OpenReview | Choice::ReadResult);
    let decision = decision.clone();
    let act = move |this: &mut Shell, window: &mut Window, cx: &mut Context<Shell>| {
        decisions::run_choice(this, &decision, choice, window, cx);
    };
    pressed(button, kind, cut, cx, act).into_any_element()
}

/// A dark button that nobody can press keeps its words readable.
fn pressed(
    button: Stateful<Div>,
    kind: BtnKind,
    cut: bool,
    cx: &mut Context<Shell>,
    act: impl Fn(&mut Shell, &mut Window, &mut Context<Shell>) + 'static,
) -> Stateful<Div> {
    match kind {
        BtnKind::Primary => writing_main(button, cut, cx, act),
        _ => writing(button, cut, cx, act),
    }
}

/// The answers of a request, and whether they already open the task.
fn to_request(
    row: &Row,
    decision: &Decision,
    look: Look,
    cut: bool,
    cx: &mut Context<Shell>,
) -> (Vec<AnyElement>, bool) {
    // Its choices need more than a card says.
    if team_sentence(&row.task, decision).is_some() {
        return (vec![open_to(row, ANSWER, card_button, look, cut, cx)], !cut);
    }
    let mut answers = |choices: Vec<(SharedString, Choice)>| {
        let choices = choices.into_iter().enumerate();
        let buttons = choices
            .map(|(slot, choice)| answer(row, decision, slot, choice, card_button, look, cut, cx));
        (buttons.collect(), false)
    };
    match &decision.body {
        DecisionBody::Question { options, .. } if are_short(options) => {
            let options = options.iter().take(2).enumerate();
            answers(
                options
                    .map(|(ix, option)| (option.clone().into(), Choice::Option(ix)))
                    .collect(),
            )
        }
        // Read whole before anybody allows it, with all its buttons in the task.
        body if cannot_be_undone(body) => {
            let see = open_to(
                row,
                "ui.board.act.see_request",
                card_button,
                look,
                false,
                cx,
            );
            (vec![see], true)
        }
        DecisionBody::Permission { .. } => answers(vec![
            (tr("ui.board.act.allow"), Choice::AllowOnce),
            (tr("ui.board.act.deny"), Choice::Deny),
        ]),
        DecisionBody::PlanReview { .. } => {
            // Nobody runs a plan they did not read.
            let read = open_to(row, "ui.board.act.read_plan", card_button, look, false, cx);
            (vec![read], true)
        }
        DecisionBody::DiffReview { .. } => {
            let choices = decision_choices(&decision.body).into_iter();
            answers(
                choices
                    .map(|choice| (decisions::review_label(decision, choice), choice))
                    .collect(),
            )
        }
        DecisionBody::StepFailure { .. } => {
            answers(vec![(tr("ui.board.act.retry"), Choice::Retry)])
        }
        DecisionBody::Question { .. }
        | DecisionBody::TaskProposal { .. }
        | DecisionBody::StuckAlert { .. } => {
            (vec![open_to(row, ANSWER, card_button, look, cut, cx)], !cut)
        }
    }
}

fn are_short(options: &[String]) -> bool {
    let short = |o: &String| o.chars().count() <= SHORT_OPTION && !o.contains('\n');
    !options.is_empty() && options.iter().all(short)
}

/// No checkpoint brings back what this request would do.
fn cannot_be_undone(body: &DecisionBody) -> bool {
    matches!(body, DecisionBody::Permission { tool, input, .. } if irreversible(tool, input))
}

/// The answer is given in the task. `cut`: nobody can answer now; to read is always possible.
fn open_to(
    row: &Row,
    label: &str,
    shape: fn(Stateful<Div>) -> Stateful<Div>,
    look: Look,
    cut: bool,
    cx: &mut Context<Shell>,
) -> AnyElement {
    let task = row.task.id.clone();
    let button = shape(button(format!("answer-{task}"), tr(label), look.main));
    pressed(button, look.main, cut, cx, move |this, window, cx| {
        this.open_task(&task, window, cx);
    })
    .into_any_element()
}

/// A stopped or finished run that asks nothing by itself: review it, or take it up again.
fn without_request(row: &Row, look: Look, cut: bool, cx: &mut Context<Shell>) -> Vec<AnyElement> {
    let task = row.task.id.clone();
    let act = |key: &str| card_button(button(format!("act-0-{}", row.task.id), tr(key), look.main));
    let state = TaskState::of_status(row.task.status, false);
    let again = match state {
        TaskState::Failed => "ui.board.act.retry",
        _ => "ui.board.act.resume",
    };
    match (state, row.task.latest_execution.clone()) {
        // Nothing to compare: the task is read, on its own page.
        (TaskState::Review, _) if changed_nothing(&row.task) => {
            vec![open_to(
                row,
                "ui.lifecycle.action.see_result",
                card_button,
                look,
                false,
                cx,
            )]
        }
        (TaskState::Review, _) => vec![
            act("ui.board.act.review")
                .on_click(cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    this.go(Route::Review(task.clone()), window, cx);
                }))
                .into_any_element(),
        ],
        (TaskState::Failed | TaskState::Interrupted, Some(execution)) => vec![
            pressed(act(again), look.main, cut, cx, move |this, window, cx| {
                decision_queue::resume(this, &task, &execution, window, cx);
            })
            .into_any_element(),
        ],
        _ => Vec::new(),
    }
}
