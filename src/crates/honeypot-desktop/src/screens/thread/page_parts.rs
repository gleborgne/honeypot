//! Pieces shared by the pages of the tabs: margins, headings, progress line, agent chip, long
//! conversations.

use gpui_kit::*;
use honeypot_core::{AgentRef, PlanStatus, PlanStep};
use jiff::Timestamp;

use super::{drawers, open_tab};
use crate::app::Shell;
use honeypot_ui::components::*;
use honeypot_ui::i18n::trn;
use honeypot_ui::theme::{self, c};
use honeypot_view::board::Row;
use honeypot_view::tabs::Tab;
use honeypot_view::thread::{self as model, AgentRow, AgentState, Segment};

/// Space on both sides of the first page.
pub(super) const SIDE: f32 = 32.;

/// The same, in the page of an agent, of a document or of a file: it may share the window.
pub(super) const PAGE_SIDE: f32 = 24.;

/// Widest document: a line of text stays readable on a large screen.
pub(super) const COLUMN: f32 = 796.;

/// Widest conversation, as the human chose it.
pub(super) fn column() -> f32 {
    crate::prefs::reading_width().column()
}

/// The name of what a tab shows, over its content.
pub(super) fn page_heading(text: String) -> Div {
    div()
        .min_w_0()
        .text_size(theme::text_title())
        .font_weight(FontWeight::SEMIBOLD)
        .child(text)
}

/// "Items | Report" in the page of a document.
pub(super) fn page_choice(id: &'static str, label: SharedString, selected: bool) -> Stateful<Div> {
    tab(id, label, selected)
        .px(px(2.))
        .mr_3()
        .text_size(theme::text_lead())
}

/// Steps by name, with a mark for those done and the one at work.
pub(super) fn step_rows(steps: &[PlanStep]) -> Div {
    let rows = steps.iter().map(|step| {
        let (name, color) = match step.status {
            PlanStatus::Completed => (AppIcon::CircleCheck, theme::SUCCESS),
            PlanStatus::InProgress => (AppIcon::Doing, theme::RUNNING),
            PlanStatus::Pending => (AppIcon::CircleTodo, theme::TEXT_SUBTLE),
        };
        let title = div().flex_1().min_w_0().child(step.title.clone());
        div()
            .flex()
            .flex_none()
            .items_start()
            .gap_2()
            .child(
                div()
                    .flex_none()
                    .mt(px(2.))
                    .child(icon_colored(name, ICON, color)),
            )
            .child(if step.status == PlanStatus::InProgress {
                title.font_weight(FontWeight::SEMIBOLD)
            } else {
                title
            })
    });
    div().flex().flex_col().gap_2().children(rows)
}

/// An agent of the open task, in the words of the Board: it does not work while it waits.
pub(super) fn told_agent(shell: &Shell, row: &Row, agent: &AgentRef) -> Option<AgentRow> {
    drawers::agent_groups(shell, row)
        .into_iter()
        .flat_map(|group| group.rows)
        .find(|row| row.agent == *agent)
}

/// The state of the run of an agent of the open task: at work until its turn is over, also
/// while it waits. See [`told_agent`] for what the human reads.
pub(super) fn agent_state(shell: &Shell, agent: &AgentRef) -> Option<AgentState> {
    model::agent_groups(&shell.thread.runs, &shell.thread.thread, Timestamp::now())
        .into_iter()
        .flat_map(|group| group.rows)
        .find(|row| row.agent == *agent)
        .map(|row| row.state)
}

/// The narrowest piece of a progress, when the line has to give up some room.
const SEGMENT_MIN: f32 = 6.;

/// The pieces of a progress, side by side. `soft`: what is done but not verified is lighter.
/// They keep their width, unless the caller lets the line shrink.
pub(super) fn segment_line(segments: &[Segment], width: f32, soft: bool) -> Div {
    let mut line = div().flex().flex_none().gap_1();
    for segment in segments {
        let color = match segment {
            Segment::Verified => c(theme::SUCCESS),
            Segment::Done if soft => c(theme::SUCCESS).opacity(0.55),
            Segment::Done => c(theme::SUCCESS),
            Segment::Asking => c(theme::ACCENT),
            Segment::Doing => c(theme::RUNNING),
            Segment::Todo => c(theme::BORDER_STRONG),
            Segment::Dropped => c(theme::TEXT_SUBTLE).opacity(0.7),
        };
        line = line.child(
            div()
                .w(px(width))
                .min_w(px(SEGMENT_MIN))
                .h(px(8.))
                .rounded_full()
                .bg(color),
        );
    }
    line
}

/// The name of an agent; a click opens its work.
pub(super) fn agent_chip(
    id: impl Into<ElementId>,
    shell: &Shell,
    agent: &AgentRef,
    cx: &mut Context<Shell>,
) -> Stateful<Div> {
    let title = model::agent_title(&shell.thread.runs, agent);
    let agent = agent.clone();
    focusable(
        div()
            .id(id)
            .flex()
            .flex_none()
            .items_center()
            .gap_1p5()
            .max_w_full()
            .h(px(30.))
            .px(px(10.))
            .rounded(theme::radius_small())
            .border_1()
            .border_color(c(theme::BORDER))
            .bg(c(theme::SURFACE))
            .text_size(theme::text_secondary())
            .text_color(c(theme::TEXT_STRONG_MUTED))
            .cursor_pointer()
            .role(Role::Button)
            .aria_label(title.clone())
            .hover(|s| s.bg(c(theme::SURFACE_MUTED)))
            .on_click(cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                open_tab(this, Tab::Agent(agent.clone()), cx);
            })),
    )
    .child(icon(AppIcon::Agent, ICON_SMALL))
    .child(div().min_w_0().truncate().child(title))
}

/// Follows the end of a conversation, unless the human scrolled up to read.
pub(super) fn follow(scroll: &ScrollHandle) {
    let left = f32::from(scroll.max_offset().y) + f32::from(scroll.offset().y);
    if left < 60. {
        scroll.scroll_to_bottom();
    }
}

/// Blocks drawn at once; the older ones come with "Show what came before".
const SHOWN_BLOCKS: usize = 120;

/// How many blocks to skip, and the button that brings them back.
pub(super) fn older(
    shell: &Shell,
    tab: &Tab,
    total: usize,
    cx: &mut Context<Shell>,
) -> (usize, Option<Div>) {
    let hidden = total.saturating_sub(SHOWN_BLOCKS);
    if hidden == 0 || shell.thread.page(tab).show_all {
        return (0, None);
    }
    let tab = tab.clone();
    let more = div().flex().justify_center().child(
        button(
            "show-older",
            trn("ui.thread.older", hidden),
            BtnKind::Secondary,
        )
        .on_click(cx.listener(move |this, _, _, cx| {
            this.thread.page_mut(&tab).show_all = true;
            cx.notify();
        })),
    );
    (hidden, Some(more))
}
