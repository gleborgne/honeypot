//! The bar under the tabs: where the task stands, in words and in pieces, then what the human can
//! do on the run.

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::open_tab;
use super::page_parts::PAGE_SIDE;
use super::team_page::{self, Fills};
use crate::app::{Route, Shell};
use crate::screens::board::measure;
use crate::screens::lifecycle::{self, BarLook};
use crate::screens::{agent_review, close_task, cut_notice, delete_task, task_filter};
use honeypot_ui::components::*;
use honeypot_ui::i18n::tr;
use honeypot_ui::theme::{self, c};
use honeypot_view::agent_review::ReviewPane;
use honeypot_view::board::{Row, is_held_by_you, linked_text, task_head};
use honeypot_view::tabs::Tab;
use honeypot_view::team;

/// Room for the words and the pieces. With less, the buttons go on a line of their own.
const STANDS_MIN: f32 = 300.;
/// The widest the pieces get.
const BAR: f32 = 260.;

pub(super) fn head_bar(shell: &Shell, row: &Row, cx: &mut Context<Shell>) -> Div {
    let mut head = task_head(row, &task_filter::scene(shell));
    let fills = team_page::fills(shell, row);
    if let Some(told) = team_page::head(shell, row) {
        head.title = told.title;
        head.beside = told.beside;
        (head.measure, head.added) = (None, None);
    }
    let project = Some(linked_text(&row.task)).filter(|project| !project.is_empty());
    let project = project.map(|project| {
        div()
            .truncate()
            .text_size(theme::text_meta())
            .text_color(c(theme::TEXT_SUBTLE))
            .child(project)
    });
    let title = div()
        .flex()
        .flex_col()
        .flex_shrink_0()
        .max_w_full()
        .children(project)
        .child(
            div()
                .text_size(theme::text_heading())
                .font_weight(FontWeight::SEMIBOLD)
                .child(head.title),
        );
    // The pieces get narrower before the words are cut.
    let cut = shell.store.cut_for(&row.task.id).is_some();
    let bar = head.measure.as_ref().map(|measure| {
        let mut bar = measure::bar(measure, cut).min_w(px(60.)).max_w(px(BAR));
        bar.style().flex_basis = Some(px(BAR).into());
        bar
    });
    let words = head.beside.map(|text| {
        div()
            .min_w_0()
            .line_clamp(2)
            .text_ellipsis()
            .text_size(theme::text_body())
            .when(head.alert, |s| s.text_color(c(theme::DANGER)))
            .child(text)
    });
    let added = head.added.map(|text| {
        div()
            .flex_none()
            .text_size(theme::text_secondary())
            .text_color(c(theme::TEXT_SUBTLE))
            .child(text)
    });
    let stands = div()
        .flex()
        .flex_1()
        .min_w(px(STANDS_MIN))
        .items_center()
        .gap(px(18.))
        .child(title)
        .children(bar)
        .child(
            div()
                .flex()
                .flex_1()
                .min_w(px(170.))
                .items_center()
                .gap_3()
                .children(words)
                .children(added),
        );
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap_x(px(18.))
        .gap_y_2()
        .flex_none()
        .min_h(px(64.))
        .px(px(PAGE_SIDE))
        .py(px(10.))
        .border_b_1()
        .border_color(c(theme::BORDER))
        .child(stands)
        .children(actions(shell, row, fills, cx))
}

/// The dark button is not here: something on the page asks first.
fn asks_elsewhere(shell: &Shell, row: &Row) -> bool {
    let pane = agent_review::pane(shell, &row.task)
        .filter(|_| !agent_review::shows_talk(shell, &row.task.id));
    match pane {
        // Nothing to press meanwhile.
        Some(ReviewPane::Running(_)) => true,
        Some(ReviewPane::Opinion(opinion)) => opinion.leads(),
        // The page has no card for the work to review: its button is here.
        Some(ReviewPane::Failed) => false,
        None => is_held_by_you(row),
    }
}

/// What the human can do on the run, then "the technical details".
fn actions(shell: &Shell, row: &Row, fills: Option<Fills>, cx: &mut Context<Shell>) -> Option<Div> {
    let mut bar = div().flex().flex_none().items_center().gap_2();
    // In a narrow page, the buttons with words are more than one line.
    bar = bar.flex_wrap().flex_shrink_1().min_w_0();
    if row.task.closed_at.is_some() {
        let (project, task) = (close_task::project_of(&row.task), row.task.id.clone());
        return Some(
            bar.child(
                lifecycle::square(
                    "reopen-task",
                    AppIcon::Reopen,
                    tr("ui.icons.reopen"),
                    BtnKind::Secondary,
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    close_task::reopen(this, project.clone(), task.clone(), window, cx);
                })),
            )
            .child(delete_task::delete_square(
                &row.task.id,
                &row.task.title,
                cx,
            )),
        );
    }
    let card = shell.store.task(&row.task.id)?;
    if let Some(exec) = &shell.cockpit.exec {
        bar = bar.children(agent_review::head_buttons(shell, &row.task, cx));
        let look = BarLook::Head {
            leads: team::what_leads(
                asks_elsewhere(shell, row),
                team::is_offered_beside(&row.task, shell.thread.team().proposal.as_ref()),
            ),
        };
        let cut = shell.store.cut_for(&row.task.id).is_some();
        let steer = match fills {
            Some(Fills::Offer) => open_plan(shell, cx),
            Some(Fills::Team) => (shell.thread.team().view.as_ref())
                .and_then(|team| lifecycle::team_bar(shell, card, team, exec, cx)),
            None => None,
        };
        let steer = steer.unwrap_or_else(|| lifecycle::action_bar(shell, card, exec, look, cx));
        bar = bar.child(cut_notice::still("steer-cut", steer, cut));
    }
    Some(
        bar.child(
            lifecycle::square(
                "open-details",
                AppIcon::PanelDetails,
                tr("ui.thread.details"),
                BtnKind::Secondary,
            )
            .on_click(cx.listener(|this, _, window, cx| this.go(Route::Cockpit, window, cx))),
        ),
    )
}

/// The plan a team is offered for, next to the offer.
fn open_plan(shell: &Shell, cx: &mut Context<Shell>) -> Option<Div> {
    let plan = Tab::Document(shell.thread.team().proposal.as_ref()?.document.clone());
    let open = lifecycle::square(
        "open-plan",
        AppIcon::FileRead,
        tr("ui.team.head.open_plan"),
        BtnKind::Secondary,
    )
    .on_click(cx.listener(move |this, _, _, cx| open_tab(this, plan.clone(), cx)));
    Some(div().flex().child(open))
}
