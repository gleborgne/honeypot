//! The first page of a task whose review is on screen: what the agent did, and beside it what the
//! reviewer says of it. It takes the place of the conversation, which is one button away. What
//! waits for the human stays above.

use gpui_kit::*;

use super::home_state::Told;
use super::home_status;
use super::logbook::{facts, labelled, row_line};
use super::report_card;
use crate::app::Shell;
use crate::screens::agent_review;
use honeypot_client::board::BoardTask;
use honeypot_ui::components::*;
use honeypot_ui::i18n::tr;
use honeypot_ui::theme::{self, c};
use honeypot_view::agent_review::ReviewPane;
use honeypot_view::tabs::Tab;
use honeypot_view::thread::{BatchCard, Part};

/// Around the cards.
const SIDE: f32 = 24.;

/// `width`: the room of the page.
pub(super) fn page(
    shell: &Shell,
    task: &BoardTask,
    told: &Told,
    pane: &ReviewPane,
    width: f32,
    cx: &mut Context<Shell>,
) -> Stateful<Div> {
    let said = match pane {
        ReviewPane::Running(now) => Some(agent_review::running(now)),
        // The head says why.
        ReviewPane::Failed => None,
        ReviewPane::Opinion(opinion) => {
            let main = BtnKind::Primary;
            Some(agent_review::opinion_card(shell, task, opinion, main, cx))
        }
    };
    let report = div()
        .flex()
        .flex_col()
        .gap_3()
        .children(report_card::card(shell, cx))
        .child(report(shell, task, told, cx));
    div()
        .id("review-page")
        .flex_1()
        .w_full()
        .min_h_0()
        .overflow_y_scroll()
        .track_scroll(&shell.thread.page(&Tab::Home).review_scroll)
        .bg(c(theme::BG))
        .child(div().w_full().p(px(SIDE)).child(agent_review::side_by_side(
            report,
            said.map(IntoElement::into_any_element),
            width - 2. * SIDE,
        )))
}

/// What the work says of itself: its last card of the logbook, or where the task stands when no
/// card was written.
fn report(shell: &Shell, task: &BoardTask, told: &Told, cx: &mut Context<Shell>) -> Div {
    let card = agent_review::frame().gap_3();
    let card = match (told.logbook.cards.last(), &told.standing) {
        _ if !shell.thread.ready => card.children(super::waiting::loading(shell)),
        (Some(batch), _) => card
            .child(agent_review::head(batch.title.clone(), batch.when.clone()))
            .children(batch_text(batch))
            .children(facts_line(batch, cx)),
        (None, Some(standing)) => card
            .child(agent_review::head(
                standing.title.clone(),
                standing.when.clone().unwrap_or_default(),
            ))
            .child(home_status::words(standing, cx)),
        (None, None) => card.child(agent_review::head(tr("ui.thread.status"), "")),
    };
    let id = task.id.clone();
    let talk = low(button_with_icon(
        "review-talk",
        AppIcon::Chat,
        tr("ui.agent_review.talk"),
        BtnKind::Ghost,
    ))
    .on_click(cx.listener(move |shell, _, _, cx| {
        agent_review::show_talk(shell, &id, true, cx);
    }));
    // Its words start where the others do.
    card.child(div().flex().ml(px(-10.)).child(talk))
}

fn batch_text(batch: &BatchCard) -> Vec<Div> {
    let stopped = batch.stopped.clone().map(|why| {
        div()
            .text_color(c(theme::TEXT_STRONG_MUTED))
            .child(div().min_w_0().child(why))
    });
    // One part needs no name.
    let alone = batch.rows.len() == 1;
    let rows = batch.rows.iter().enumerate().map(|(n, row)| {
        let lines = row.lines.iter().enumerate();
        let lines = lines.map(|(at, line)| {
            let id = format!("report-{}-{n}-{at}", batch.batch);
            row_line(&id, line)
        });
        let lines = div().flex().flex_col().gap_1().children(lines);
        match alone {
            true => lines,
            false => labelled(row.label.clone(), row.part == Part::Decide, lines),
        }
    });
    stopped.into_iter().chain(rows).collect()
}

fn facts_line(batch: &BatchCard, cx: &mut Context<Shell>) -> Option<Div> {
    let facts = facts("report", &batch.facts, cx);
    (!facts.is_empty()).then(|| {
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_x_4()
            .gap_y_1()
            .children(facts)
    })
}
