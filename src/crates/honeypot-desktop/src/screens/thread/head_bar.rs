//! The bar under the tabs: where the task stands, in words and in pieces, then what the human can
//! do on the run.

use gpui_kit::*;

use super::open_tab;
use super::page_parts::PAGE_SIDE;
use super::team_page::{self, Fills};
use crate::app::{Route, Shell};
use crate::screens::board::measure;
use crate::screens::lifecycle::{self, BarLook};
use crate::screens::{close_task, cut_notice, delete_task, task_filter};
use honeypot_ui::components::*;
use honeypot_ui::i18n::tr;
use honeypot_ui::theme::{self, c};
use honeypot_view::board::{Row, is_held_by_you, task_head};
use honeypot_view::tabs::Tab;

/// Room for the words and the pieces. With less, the buttons go on a line of their own.
const STANDS_MIN: f32 = 300.;
/// The widest the pieces get.
const BAR: f32 = 260.;

pub(super) fn head_bar(shell: &Shell, row: &Row, cx: &mut Context<Shell>) -> Div {
    let mut head = task_head(row, &task_filter::scene(shell));
    let team = team_page::fills(shell, row);
    if let Some(told) = team_page::head(shell, row) {
        head.title = told.title;
        head.beside = told.beside;
        (head.measure, head.added) = (None, None);
    }
    let title = div()
        .flex_shrink_0()
        .max_w_full()
        .text_size(theme::text_heading())
        .font_weight(FontWeight::SEMIBOLD)
        .child(head.title);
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
                .min_w(px(130.))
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
        .children(actions(shell, row, team, cx))
}

/// What the human can do on the run, then "the technical details".
fn actions(shell: &Shell, row: &Row, team: Option<Fills>, cx: &mut Context<Shell>) -> Option<Div> {
    let mut bar = div().flex().flex_none().items_center().gap_2();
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
        let look = BarLook::Head {
            asks: is_held_by_you(row),
        };
        let cut = shell.store.cut_for(&row.task.id).is_some();
        let steer = match team {
            Some(Fills::Offer) => open_plan(shell, cx),
            Some(Fills::Team) => lifecycle::team_bar(shell, card, exec, cx),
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
