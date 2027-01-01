//! The drawer at the bottom of the Board: the tasks kept for later, then the ones the agents
//! propose. Folded it is one line, always in view; open it takes half of the page at most.

use gpui_kit::*;
use honeypot_core::ProjectId;

use super::groups::group_heading;
use super::preview::previewed;
use super::{Drawn, divided, is_open, mono_label};
use crate::app::Shell;
use crate::screens::cut_notice::{named, writing, writing_icon};
use crate::screens::decisions;
use crate::screens::launch::LaunchDialog;
use crate::screens::machine_notice;
use honeypot_client::{Decision, DecisionBody};
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trf, trn};
use honeypot_ui::theme::{self, c};
use honeypot_view::board::{Board, Group, Row};
use honeypot_view::board_layout::{PAGE_SIDE, small_columns};
use honeypot_view::viewmodel::Choice;

pub(super) fn drawer(
    drawn: &Drawn,
    board: &Board,
    width: f32,
    cx: &mut Context<Shell>,
) -> Option<Div> {
    let shell = drawn.shell;
    let (rows, proposals) = (&board.later, &board.proposals);
    if rows.is_empty() && proposals.is_empty() {
        return None;
    }
    let open = is_open(shell, board, Group::Later);
    let body = open.then(|| {
        let mut grid = div().grid().grid_cols(small_columns(width)).gap_2();
        for row in rows {
            grid = grid.child(previewed(draft(drawn, row, cx), drawn, row, cx));
        }
        let mut proposed = div()
            .flex()
            .flex_col()
            .border_1()
            .border_color(c(theme::BORDER))
            .rounded(theme::radius_section());
        for (ix, proposal) in proposals.iter().enumerate() {
            proposed = proposed.child(divided(proposal_view(shell, proposal, cx), ix > 0));
        }
        div()
            .id("board-later")
            .flex()
            .flex_col()
            .min_h_0()
            .gap_3()
            .px(px(PAGE_SIDE - 12.))
            .pb_4()
            .overflow_y_scroll()
            .track_scroll(&shell.board.later_scroll)
            .children((!rows.is_empty()).then(|| grid.flex_none()))
            .children((!proposals.is_empty()).then(|| proposed.flex_none().mx_3()))
    });
    Some(
        div()
            .flex()
            .flex_col()
            .flex_none()
            .max_h(relative(0.5))
            .bg(c(theme::SURFACE))
            .border_t_1()
            .border_color(c(theme::BORDER_STRONG))
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap_3()
                    .h(px(48.))
                    .px(px(PAGE_SIDE))
                    .child(
                        group_heading(Group::Later, rows.len(), open, None, cx)
                            .text_size(theme::text_lead()),
                    )
                    .children((!proposals.is_empty()).then(|| {
                        muted(trn("ui.board.proposed", proposals.len()))
                            .text_size(theme::text_secondary())
                    })),
            )
            .child(shell.veils.unfolding("later-unfolds", theme::SURFACE, body)),
    )
}

/// A task kept for later: the last thing written in it, and a button to launch it.
fn draft(drawn: &Drawn, row: &Row, cx: &mut Context<Shell>) -> Stateful<Div> {
    let (shell, task) = (drawn.shell, &row.task);
    let cut = drawn.cut_for(&task.id).is_some();
    let start = square_button(
        format!("launch-{}", task.id),
        AppIcon::Play,
        named(tr("ui.board.act.launch"), cut),
        SquareKind::Outline,
    )
    .flex_none();
    let start = if shell.store.silent_place(&task.id).is_some() {
        disabled(start)
    } else {
        let launch = task.id.clone();
        writing_icon(start, cut, cx, move |this, _, cx| {
            this.launch = Some(LaunchDialog::for_task(&launch, &this.store));
            cx.notify();
        })
    };
    focusable(
        div()
            .id(format!("later-{}", task.id))
            .flex()
            .items_center()
            .gap_3()
            .min_w_0()
            .px_3()
            .py_2()
            .rounded(theme::radius())
            .cursor_pointer()
            .role(Role::Button)
            .aria_label(task.title.clone())
            .border_1()
            .border_color(transparent_black())
            .hover(|s| s.bg(c(theme::SURFACE_MUTED))),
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
                    .truncate()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(task.title.clone()),
            )
            .child(
                div()
                    .truncate()
                    .text_color(c(theme::TEXT_STRONG_MUTED))
                    .child(row.sentence.clone()),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .min_w_0()
                            .child(mono_label(honeypot_view::board::linked_text(task)))
                            .children(machine_notice::badge(&shell.store, &task.id)),
                    )
                    .child(muted(row.when.clone()).flex_none()),
            ),
    )
    .child(start)
}

/// Room for the words of a proposal. With less, its buttons go under them.
const PROPOSAL_TEXT_MIN: f32 = 260.;

/// A task an agent proposes: why, and "make it a task". The board and the thread share it.
pub fn proposal_view(shell: &Shell, decision: &Decision, cx: &mut Context<Shell>) -> Div {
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
    let cut = shell.store.last_known().is_some() && shell.store.asker(&id).is_none();
    let create = {
        let id = id.clone();
        let button = tall(button(
            format!("create-{id}"),
            tr("ui.board.proposal.create"),
            BtnKind::Secondary,
        ));
        writing(button, cut, cx, move |this, window, cx| {
            let id = id.clone();
            this.call_to(
                this.machine_asking(&id),
                window,
                cx,
                move |client| client.accept_proposal(&id),
                |_, _, _, _| {},
            );
        })
    };
    let run = {
        let (id, title) = (id.clone(), title.clone());
        let project = decision.project.clone();
        let button = tall(button_with_icon(
            format!("create-run-{id}"),
            AppIcon::Play,
            tr("ui.board.proposal.create_run"),
            BtnKind::Secondary,
        ));
        writing(button, cut, cx, move |this, window, cx| {
            let (id, title) = (id.clone(), title.clone());
            let projects = linked(&project);
            let at = this.machine_asking(&id);
            this.call_to(
                at.clone(),
                window,
                cx,
                move |client| client.accept_proposal(&id),
                move |this, task, _, cx| {
                    this.store.settle(&task, at.as_ref());
                    this.launch = Some(LaunchDialog::new(
                        task,
                        title,
                        projects.into(),
                        None,
                        &this.store,
                    ));
                    cx.notify();
                },
            );
        })
    };
    let dismiss = {
        let decision = decision.clone();
        let button = square_button(
            format!("dismiss-{id}"),
            AppIcon::Close,
            named(tr("ui.board.proposal.dismiss"), cut),
            SquareKind::Ghost,
        );
        writing_icon(button, cut, cx, move |this, window, cx| {
            decisions::run_choice(this, &decision, Choice::DismissProposal, window, cx);
        })
    };
    let project = linked(&decision.project)
        .first()
        .map(|_| mono_label(decisions::project_label(decision)));
    let machine = (shell.store.asker(&decision.id))
        .map(|away| machine_notice::of(away, format!("machine-asks-{id}").into()));
    let words = div()
        .flex()
        .flex_1()
        .min_w(px(PROPOSAL_TEXT_MIN))
        .items_center()
        .gap(px(14.))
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
                        .items_center()
                        .gap(px(10.))
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(title.clone()),
                        )
                        .children(project)
                        .children(machine),
                )
                .children((!description.trim().is_empty()).then(|| {
                    div()
                        .line_clamp(2)
                        .text_ellipsis()
                        .text_color(c(theme::TEXT_STRONG_MUTED))
                        .child(description.trim().to_owned())
                }))
                .child(muted(by)),
        );
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap_x(px(14.))
        .gap_y_2()
        .px(px(18.))
        .py_3()
        .child(words)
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
