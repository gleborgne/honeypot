//! The Board ("Tableau"): every task at a glance. What waits for the human comes first, as cards
//! that take the answer on the spot; the other tasks are rows, grouped by what happens to them.
//! The groups, sentences and numbers come from `honeypot_view::board`.

use gpui_kit::*;
use honeypot_core::ProjectId;
use jiff::Timestamp;

use crate::app::{Route, Shell};
use crate::screens::launch::LaunchDialog;
use crate::screens::{concierge, decisions, lifecycle};
use honeypot_client::board::BoardTask;
use honeypot_client::{ControlAction, Decision, DecisionBody, TaskCard};
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trf, trn};
use honeypot_ui::layout::viewport_width;
use honeypot_ui::theme::{self, c};
use honeypot_view::board::{Board, Group, Row, Tone};
use honeypot_view::viewmodel::{Choice, TaskState};

#[derive(Default)]
pub struct BoardState {
    scroll: ScrollHandle,
    /// "Finished earlier" is unfolded.
    show_earlier: bool,
}

/// The longest option of a question that still fits a button of a card.
const SHORT_OPTION: usize = 28;

pub fn render(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) -> AnyElement {
    let board = honeypot_view::board::board(
        &shell.store.board,
        &shell.store.tasks,
        &shell.store.inbox,
        shell.project.as_ref(),
        Timestamp::now(),
    );
    let width = viewport_width(window);
    let side = if width < 1100. { 24. } else { 64. };
    let content = width - 2. * side;

    let head = div()
        .flex()
        .items_center()
        .justify_between()
        .gap_4()
        .child(
            div()
                .min_w_0()
                .text_size(px(28.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(board.title()),
        )
        .child(shell.project_filter(true, cx));

    let mut page = div()
        .flex()
        .flex_col()
        .gap(px(28.))
        .px(px(side))
        .pt(px(28.))
        .pb(px(40.))
        .child(head)
        .children(concierge::home_panel(shell, cx));

    if !board.your_turn.is_empty() {
        page = page.child(your_turn(shell, &board, content, cx));
    }
    for group in [
        Group::Moving,
        Group::Waiting,
        Group::Later,
        Group::DoneToday,
    ] {
        let proposals = if group == Group::Later {
            board.proposals.as_slice()
        } else {
            &[]
        };
        if !board.rows(group).is_empty() || !proposals.is_empty() {
            page = page.child(section(&board, group, proposals, content, cx));
        }
    }
    if !board.done_earlier.is_empty() {
        page = page.child(earlier(shell, &board, content, cx));
    }
    if board == Board::default() {
        page = page.child(empty(shell, cx));
    }

    div()
        .id("board")
        .size_full()
        .overflow_y_scroll()
        .track_scroll(&shell.board.scroll)
        .child(page)
        .into_any_element()
}

fn empty(shell: &Shell, cx: &mut Context<Shell>) -> Div {
    let text = if shell.project.is_some() {
        tr("ui.board.empty.filtered")
    } else {
        tr("ui.board.empty.title")
    };
    div()
        .flex()
        .flex_col()
        .items_center()
        .gap_3()
        .py(px(80.))
        .child(empty_state_icon(AppIcon::NavBoard, text))
        .child(
            tall(button_with_icon(
                "board-first",
                AppIcon::Plus,
                tr("ui.header.new_task"),
                BtnKind::Primary,
            ))
            .on_click(cx.listener(|this, _, window, cx| this.go(Route::NewTask, window, cx))),
        )
}

// ---------------------------------------------------------------- shared pieces

/// "inwink-front", "inwink-front +1": the projects of a task.
pub fn projects_text(task: &BoardTask) -> String {
    let Some(first) = task.projects.first() else {
        return tr("ui.board.no_project").into();
    };
    let name = task
        .project_name
        .clone()
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| first.to_string());
    match task.projects.len() {
        1 => name,
        n => format!("{name} +{}", n - 1),
    }
}

pub fn mono_label(text: impl Into<SharedString>) -> Div {
    div()
        .min_w_0()
        .truncate()
        .font_family(theme::MONO)
        .text_size(px(theme::TEXT_META))
        .text_color(c(theme::TEXT_SUBTLE))
        .child(text.into())
}

/// The agents at work and the worktrees of a task, each with its icon.
pub fn counts(task: &BoardTask) -> Div {
    let part = |what: &str, name: AppIcon, n: usize, tip: SharedString| {
        with_tooltip(
            div()
                .id(format!("count-{what}-{}", task.id))
                .flex()
                .items_center()
                .gap_1p5()
                .child(icon(name, ICON_SMALL))
                .child(n.to_string()),
            tip,
        )
    };
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap_3()
        .text_size(px(theme::TEXT_SECONDARY))
        .text_color(c(theme::TEXT_SUBTLE))
        .child(part(
            "agents",
            AppIcon::Agent,
            task.agents,
            trn("ui.board.agents", task.agents),
        ))
        .child(part(
            "worktrees",
            AppIcon::Branch,
            task.worktrees,
            trn("ui.board.worktrees", task.worktrees),
        ))
}

/// The dot that says which group a task is in.
pub fn group_color(group: Group) -> u32 {
    match group {
        Group::YourTurn => theme::ACCENT,
        Group::Moving => theme::RUNNING,
        Group::Waiting => theme::TEXT_SUBTLE,
        Group::Later => theme::BORDER_STRONG,
        Group::DoneToday | Group::DoneEarlier => theme::SUCCESS,
    }
}

fn heading(group: Group, count: usize) -> Div {
    let title = div()
        .flex()
        .items_center()
        .gap_2()
        .text_size(px(16.))
        .children((group != Group::YourTurn).then(|| status_dot(Some(group_color(group)))))
        .child(
            div()
                .font_weight(FontWeight::SEMIBOLD)
                .child(tr(group.title_key())),
        );
    if group == Group::YourTurn {
        return title;
    }
    title.child(
        div()
            .text_color(c(theme::TEXT_SUBTLE))
            .child(count.to_string()),
    )
}

// ---------------------------------------------------------------- your turn

fn your_turn(shell: &mut Shell, board: &Board, content: f32, cx: &mut Context<Shell>) -> Div {
    // Tasks stopped together (the computer restarted): one button takes them all up again.
    let stopped: Vec<&TaskCard> = board
        .your_turn
        .iter()
        .filter(|row| row.decision.is_none())
        .filter_map(|row| shell.store.task(&row.task.id))
        .collect();
    let resume = lifecycle::resume_all_button("board-resume-all", &stopped, cx);
    let columns: u16 = if content >= 1080. {
        3
    } else if content >= 720. {
        2
    } else {
        1
    };
    let mut cards = div().grid().grid_cols(columns).gap(px(14.));
    for row in &board.your_turn {
        cards = cards.child(turn_card(row, cx));
    }
    div()
        .flex()
        .flex_col()
        .gap_3()
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(heading(Group::YourTurn, board.your_turn.len()))
                .children(resume),
        )
        .child(cards)
}

/// A task that waits for the human: what it asks, and the answers.
fn turn_card(row: &Row, cx: &mut Context<Shell>) -> Stateful<Div> {
    let task = &row.task;
    let id = task.id.clone();
    let more = (row.more > 0).then(|| muted(trn("ui.board.more", row.more)));
    focusable(
        div()
            .id(format!("turn-{}", task.id))
            .flex()
            .flex_col()
            .min_w_0()
            .gap_3()
            .p(px(18.))
            .rounded(theme::radius_section())
            .border_1()
            .border_color(c(theme::ACCENT))
            .bg(c(theme::YOUR_TURN_BG))
            .cursor_pointer()
            .role(Role::Button)
            .aria_label(task.title.clone())
            .on_click(cx.listener(move |this, _, window, cx| this.open_task(&id, window, cx))),
    )
    .child(
        div()
            .flex()
            .items_center()
            .gap_3()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(px(16.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(task.title.clone()),
            )
            .child(muted(row.when.clone()).flex_none()),
    )
    .child(
        // Two lines at most; the task shows the whole text.
        div()
            .min_h(px(44.))
            .line_height(px(22.))
            .text_size(px(15.))
            .line_clamp(2)
            .text_ellipsis()
            .child(row.sentence.clone()),
    )
    .child(div().flex_1())
    .child(
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .children(card_actions(row, cx))
            .children(more),
    )
    .child(
        div()
            .flex()
            .items_center()
            .gap(px(10.))
            .child(mono_label(projects_text(task)).max_w(relative(0.4)))
            .child(progress_bar(row.done, theme::TEXT_STRONG_MUTED).flex_1())
            .child(muted(row.progress.clone()).flex_none())
            .child(counts(task)),
    )
}

/// The two buttons of a card: the answer that moves the work on, then the other one.
fn card_actions(row: &Row, cx: &mut Context<Shell>) -> Vec<AnyElement> {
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
        DecisionBody::DiffReview { .. } => vec![
            answer(
                decision,
                0,
                tr("ui.board.act.review"),
                Choice::OpenReview,
                cx,
            ),
            open_icon(AppIcon::OpenTask, cx),
        ],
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
                    let execution = execution.clone();
                    this.call(
                        window,
                        cx,
                        move |client| client.control(&execution, ControlAction::Resume),
                        |_, _, _, _| {},
                    );
                }))
                .into_any_element(),
            open,
        ],
        _ => vec![open],
    }
}

// ---------------------------------------------------------------- the other groups

fn section(
    board: &Board,
    group: Group,
    proposals: &[Decision],
    content: f32,
    cx: &mut Context<Shell>,
) -> Div {
    let rows = board.rows(group);
    div()
        .flex()
        .flex_col()
        .gap_3()
        .child(heading(group, rows.len() + proposals.len()))
        .child(table(rows, proposals, content, cx))
}

fn table(rows: &[Row], proposals: &[Decision], content: f32, cx: &mut Context<Shell>) -> Div {
    let mut list = div()
        .flex()
        .flex_col()
        .overflow_hidden()
        .bg(c(theme::SURFACE))
        .border_1()
        .border_color(c(theme::BORDER))
        .rounded(theme::radius_section());
    for (ix, row) in rows.iter().enumerate() {
        list = list.child(divided(row_view(row, content, cx), ix > 0));
    }
    for (ix, proposal) in proposals.iter().enumerate() {
        list = list.child(divided(
            proposal_view(proposal, cx),
            ix > 0 || !rows.is_empty(),
        ));
    }
    list
}

fn divided<E: Styled>(row: E, line: bool) -> E {
    if line {
        row.border_t_1().border_color(c(theme::BORDER))
    } else {
        row
    }
}

/// "Finished earlier": folded, it can be long.
fn earlier(shell: &Shell, board: &Board, content: f32, cx: &mut Context<Shell>) -> Div {
    let open = shell.board.show_earlier;
    let rows = &board.done_earlier;
    let title = focusable(
        heading(Group::DoneEarlier, rows.len())
            .id("board-earlier")
            .cursor_pointer()
            .role(Role::Button)
            .aria_label(tr(Group::DoneEarlier.title_key()))
            .on_click(cx.listener(|this, _, _, cx| {
                this.board.show_earlier = !this.board.show_earlier;
                cx.notify();
            })),
    )
    .child(icon(
        if open {
            AppIcon::ChevronDown
        } else {
            AppIcon::ChevronRight
        },
        ICON,
    ));
    div()
        .flex()
        .flex_col()
        .gap_3()
        .child(div().flex().child(title))
        .children(open.then(|| table(rows, &[], content, cx)))
}

fn row_view(row: &Row, content: f32, cx: &mut Context<Shell>) -> Stateful<Div> {
    let task = &row.task;
    let id = task.id.clone();
    let done = matches!(row.group, Group::DoneToday | Group::DoneEarlier);
    let bar = if done {
        theme::SUCCESS
    } else {
        theme::TEXT_STRONG_MUTED
    };
    let sentence = div()
        .id(format!("say-{}", task.id))
        .flex()
        .flex_1()
        .min_w_0()
        .items_center()
        .gap_1p5()
        .children(
            (row.tone == Tone::Alert)
                .then(|| icon_colored(AppIcon::Stuck, ICON_SMALL, theme::DANGER)),
        )
        .child(
            div()
                .min_w_0()
                .truncate()
                .text_color(c(match row.tone {
                    Tone::Plain => theme::TEXT_STRONG_MUTED,
                    Tone::Alert => theme::DANGER,
                }))
                .child(row.sentence.clone()),
        );
    let mut view = focusable(
        div()
            .id(format!("row-{}", task.id))
            .flex()
            .items_center()
            .gap_4()
            .min_h(px(48.))
            .px(px(18.))
            .cursor_pointer()
            .role(Role::Button)
            .aria_label(task.title.clone())
            .hover(|s| s.bg(c(theme::SURFACE_SOFT)))
            .on_click(cx.listener(move |this, _, window, cx| this.open_task(&id, window, cx))),
    )
    .child(
        div()
            .flex()
            .flex_none()
            .items_baseline()
            .gap(px(10.))
            .w(px((content * 0.29).max(220.)))
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(task.title.clone()),
            )
            .child(mono_label(projects_text(task)).flex_shrink_0()),
    )
    .child(with_tooltip(sentence, row.sentence.clone().into()))
    .child(
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(10.))
            .w(px(200.))
            .child(progress_bar(row.done, bar).w(px(84.)).flex_none())
            .child(muted(row.progress.clone()).whitespace_nowrap()),
    );
    // The counts say something only while the task runs.
    let started = task.status.is_some() && !done;
    if content >= 900. {
        view = view.child(
            div()
                .flex_none()
                .w(px(100.))
                .children(started.then(|| counts(task))),
        );
    }
    view = view.child(
        muted(row.when.clone())
            .flex()
            .flex_none()
            .justify_end()
            .w(px(72.))
            .whitespace_nowrap(),
    );
    if row.group == Group::Later {
        let id = task.id.clone();
        view = view.child(
            div().flex_none().py(px(4.)).child(
                square_button(
                    format!("launch-{id}"),
                    AppIcon::Play,
                    vec![tr("ui.board.act.launch")],
                    SquareKind::Outline,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.launch = Some(LaunchDialog::for_task(&id, &this.store));
                    cx.notify();
                })),
            ),
        );
    }
    view
}

/// A task an agent proposes: why, and "make it a task". The board and the thread share it.
pub fn proposal_view(decision: &Decision, cx: &mut Context<Shell>) -> Div {
    let DecisionBody::TaskProposal {
        title, description, ..
    } = &decision.body
    else {
        return div();
    };
    let by = if decision.task_title.is_empty() {
        tr("ui.board.proposal.by_unknown")
    } else {
        trf(
            "ui.board.proposal.by",
            &[("task", decision.task_title.clone())],
        )
    };
    let id = decision.id.clone();
    let create = {
        let id = id.clone();
        tall(button(
            format!("create-{id}"),
            tr("ui.board.proposal.create"),
            BtnKind::Secondary,
        ))
        .on_click(cx.listener(move |this, _, window, cx| {
            let id = id.clone();
            this.call(
                window,
                cx,
                move |client| client.accept_proposal(&id),
                |_, _, _, _| {},
            );
        }))
    };
    let run = {
        let (id, title) = (id.clone(), title.clone());
        let project = decision.project.clone();
        tall(button_with_icon(
            format!("create-run-{id}"),
            AppIcon::Play,
            tr("ui.board.proposal.create_run"),
            BtnKind::Secondary,
        ))
        .on_click(cx.listener(move |this, _, window, cx| {
            let (id, title) = (id.clone(), title.clone());
            let projects = linked(&project);
            this.call(
                window,
                cx,
                move |client| client.accept_proposal(&id),
                move |this, task, _, cx| {
                    this.launch = Some(LaunchDialog::new(task, title, projects, None, &this.store));
                    cx.notify();
                },
            );
        }))
    };
    let dismiss = {
        let decision = decision.clone();
        square_button(
            format!("dismiss-{id}"),
            AppIcon::Close,
            vec![tr("ui.board.proposal.dismiss")],
            SquareKind::Ghost,
        )
        .on_click(cx.listener(move |this, _, window, cx| {
            decisions::run_choice(this, &decision, Choice::DismissProposal, window, cx);
        }))
    };
    let project = linked(&decision.project)
        .first()
        .map(|_| mono_label(decisions::project_label(decision)));
    div()
        .flex()
        .items_center()
        .gap(px(14.))
        .px(px(18.))
        .py_3()
        .child(
            div()
                .flex_none()
                .text_color(c(theme::TEXT_SUBTLE))
                .child(icon(AppIcon::Proposal, ICON)),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .gap_0p5()
                .child(
                    div()
                        .flex()
                        .items_baseline()
                        .gap(px(10.))
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(title.clone()),
                        )
                        .children(project),
                )
                .children((!description.trim().is_empty()).then(|| {
                    div()
                        .line_clamp(2)
                        .text_ellipsis()
                        .text_color(c(theme::TEXT_STRONG_MUTED))
                        .child(description.trim().to_owned())
                }))
                .child(muted(by)),
        )
        .child(
            div()
                .flex()
                .flex_none()
                .items_center()
                .gap_1p5()
                .child(create)
                .child(run)
                .child(dismiss),
        )
}

/// The project of a proposal as the list the launch dialog takes: empty without a project.
fn linked(project: &ProjectId) -> Vec<ProjectId> {
    (project.as_str() != honeypot_client::api::NO_PROJECT)
        .then(|| project.clone())
        .into_iter()
        .collect()
}
