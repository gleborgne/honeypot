//! The main column of the page, with the band of the run's decisions.

use gpui_kit::*;

use super::Tab;
use super::agent_lanes::lanes_and_steps;
use super::header::header;
use super::message_bar::message_bar;
use super::side_panel::side_panel;
use super::tabs::tabs_panel;
use crate::app::{Route, Shell};
use crate::screens::account_choice;
use crate::screens::decisions;
use crate::screens::lifecycle::{self};
use crate::screens::prepare;
use honeypot_client::*;
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trf};
use honeypot_ui::layout::{self, Breakpoint};
use honeypot_ui::theme::{self, c};
use honeypot_view::viewmodel;

// ---------------------------------------------------------------- main area

pub(super) fn main_area(
    shell: &mut Shell,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> impl IntoElement {
    let Some(task_id) = shell.cockpit.selected.clone() else {
        return div()
            .flex_1()
            .flex()
            .child(empty_state_icon(
                AppIcon::Workflow,
                tr("ui.cockpit.no_task"),
            ))
            .into_any_element();
    };
    let (Some(card), Some(task)) = (
        shell.store.task(&task_id).cloned(),
        shell.store.board_task(&task_id).cloned(),
    ) else {
        return div()
            .flex_1()
            .flex()
            .child(empty_state_icon(
                AppIcon::Workflow,
                tr("ui.cockpit.no_task"),
            ))
            .into_any_element();
    };
    let Some(exec) = shell.cockpit.exec.clone() else {
        // Never started: the page to prepare it, with "Launch".
        return div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .child(prepare::render(shell, &task, window, cx))
            .into_any_element();
    };

    let older = shell.cockpit.life.viewing.is_some();
    let breakpoint = Breakpoint::of(window);
    let compact = breakpoint == Breakpoint::Compact;
    let panel_width = layout::side_panel(window);
    // What waits for the human on this run, on top: the decision card with its buttons, the
    // same as in the inbox.
    let waiting: Vec<Decision> = if older {
        vec![]
    } else {
        shell
            .store
            .inbox
            .iter()
            .filter(|d| d.execution == exec.id)
            .cloned()
            .collect()
    };
    let decisions = decision_cards(shell, &waiting, breakpoint, window, cx);
    if std::mem::take(&mut shell.cockpit.reveal_tabs) {
        // The tabs come after the steps, and after the decisions when there are some.
        let tabs = 1 + usize::from(decisions.is_some());
        shell.cockpit.page_scroll.scroll_to_top_of_item(tabs);
    }
    // One page that scrolls as a whole: a long decision never squeezes what follows it. The
    // message field stays in view under it.
    let page = div()
        .id("cockpit-page")
        .flex_1()
        .min_h_0()
        .flex()
        .flex_col()
        .overflow_y_scroll()
        .track_scroll(&shell.cockpit.page_scroll)
        .children(decisions)
        .child(lanes_and_steps(shell, &exec, waiting.len(), breakpoint, cx))
        .child(tabs_panel(shell, &exec, window, cx));
    // Writing to the agents has no place beside the task's own text.
    let message =
        (shell.cockpit.tab != Tab::Description).then(|| message_bar(shell, &exec, window, cx));
    let mut work = div().relative().flex_1().min_h_0().flex().child(
        div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .child(page)
            .children(message),
    );
    if !compact {
        work = work.child(side_panel(shell, &exec, panel_width, cx));
    } else if shell.cockpit.side_open {
        work = work.child(
            div()
                .absolute()
                .top_0()
                .right_0()
                .bottom_0()
                .flex()
                .bg(c(theme::BG))
                .shadow(theme::shadow_floating())
                .child(side_panel(shell, &exec, panel_width, cx)),
        );
    }
    div()
        .relative()
        .flex_1()
        .min_h_0()
        .w_full()
        .flex()
        .flex_col()
        .child(header(shell, &card, &exec, compact, cx))
        .children(older.then(|| lifecycle::older_banner(cx)))
        .children(lifecycle::error_line(shell, cx))
        .children(match account_choice::of_run(shell, &exec.id, cx) {
            Some(out) => Some(div().mx_5().mt_3().child(out)),
            None => lifecycle::reason_panel(shell, &exec, cx),
        })
        .child(work)
        .into_any_element()
}

/// The decisions of the run, each as its card (the alerts share one), in a band at the top of the page.
fn decision_cards(
    shell: &mut Shell,
    waiting: &[Decision],
    breakpoint: Breakpoint,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> Option<Div> {
    if waiting.is_empty() {
        return None;
    }
    let band = div()
        .flex()
        .flex_col()
        .flex_none()
        .gap_2()
        .px_5()
        .py_3()
        .border_b_1()
        .border_color(c(theme::BORDER))
        .bg(theme::accent_soft())
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(div().flex_1().child(section_label_icon(
                    AppIcon::HumanGate,
                    tr("ui.cockpit.your_decision"),
                )))
                .children(other_decisions(shell, waiting, cx)),
        );
    // Wide windows: the cards sit side by side instead of a narrow column.
    let shared = viewmodel::decisions_by_card(waiting);
    let wide = breakpoint == Breakpoint::Wide && shared.len() > 1;
    let mut cards = div().flex().gap_3();
    cards = if wide {
        cards.flex_wrap()
    } else {
        cards.flex_col()
    };
    for group in &shared {
        let slot = if wide {
            div().flex_1().min_w(px(560.)).max_w(px(960.))
        } else {
            div().max_w(px(960.))
        };
        let card = match group.as_slice() {
            [decision] => decisions::decision_card(shell, decision, window, cx),
            alerts => decisions::alerts_card(alerts, cx),
        };
        cards = cards.child(slot.child(card));
    }
    Some(band.child(cards))
}

/// The way to the decisions of the other tasks, beside the band: "Autres décisions · 3".
fn other_decisions(
    shell: &Shell,
    waiting: &[Decision],
    cx: &mut Context<Shell>,
) -> Option<Stateful<Div>> {
    let others = shell.store.inbox.len().saturating_sub(waiting.len());
    if others == 0 {
        return None;
    }
    Some(
        button_with_icon(
            "other-decisions",
            AppIcon::Inbox,
            trf("ui.calm.other_decisions", &[("n", others.to_string())]),
            BtnKind::Ghost,
        )
        .on_click(cx.listener(|this, _, window, cx| this.go(Route::Board, window, cx))),
    )
}
