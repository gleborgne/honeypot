//! Pieces shared by the pages of the tabs: margins, headings, progress line, agent chip, long
//! conversations.

use gpui_kit::*;
use honeypot_core::{AgentRef, PlanStatus, PlanStep};
use jiff::Timestamp;

use super::drawers;
use crate::app::Shell;
use honeypot_ui::components::*;
use honeypot_ui::theme::{self, c};
use honeypot_view::board::Row;
use honeypot_view::tabs::Tab;
use honeypot_view::thread::{self as model, AgentRow, AgentState, Segment};

/// Space on both sides of the first page.
pub(super) const SIDE: f32 = 32.;

/// The same, in the page of an agent, of a document or of a file: it may share the window.
pub(super) const PAGE_SIDE: f32 = 24.;

/// Widest conversation, as the human chose it.
pub(super) fn column() -> f32 {
    crate::prefs::reading_width().column()
}

/// Steps by name, with a mark for those done and the one at work.
pub(super) fn step_rows(steps: &[PlanStep]) -> Div {
    let rows = steps.iter().map(|step| {
        let (name, color) = match step.status {
            PlanStatus::Completed => (AppIcon::CircleCheck, theme::SUCCESS),
            PlanStatus::InProgress => (AppIcon::Doing, theme::RUNNING),
            PlanStatus::Pending => (AppIcon::CircleTodo, theme::TEXT_SUBTLE),
        };
        let title = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .child(step.title.clone())
            .children(step.result.as_ref().map(|result| {
                div()
                    .text_color(c(theme::TEXT_SUBTLE))
                    .font_weight(FontWeight::NORMAL)
                    .child(result.clone())
            }));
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

/// The active agent keeps the same colours across its row, tab and heading.
#[derive(Clone, Copy)]
pub(super) struct AgentInk {
    pub bg: theme::Color,
    pub text: theme::Color,
    pub muted: theme::Color,
}

pub(super) fn agent_ink(state: AgentState) -> Option<AgentInk> {
    match state {
        AgentState::Asks => Some(AgentInk {
            bg: theme::HONEY,
            text: theme::ON_ACCENT,
            muted: theme::ON_ACCENT_MUTED,
        }),
        AgentState::Working => Some(AgentInk {
            bg: theme::GOING,
            text: theme::ON_GOING,
            muted: theme::ON_GOING_MUTED,
        }),
        _ => None,
    }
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

/// Follows the end of a conversation, unless the human scrolled up to read.
pub(super) fn follow(scroll: &ScrollHandle) {
    let left = f32::from(scroll.max_offset().y) + f32::from(scroll.offset().y);
    if left < 60. {
        scroll.scroll_to_bottom();
    }
}

/// Blocks drawn at once; the older ones come when the reader goes up.
const SHOWN_BLOCKS: usize = 120;

/// How many blocks to skip. They are drawn once the reader comes near the first one shown, who
/// stays on the words they were reading.
pub(super) fn skipped(
    shell: &mut Shell,
    tab: &Tab,
    total: usize,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> usize {
    let hidden = total.saturating_sub(SHOWN_BLOCKS);
    let page = shell.thread.page_mut(tab);
    if hidden == 0 || page.show_all {
        return 0;
    }
    let scroll = page.scroll.clone();
    let (reach, above) = (scroll.max_offset().y, -scroll.offset().y);
    // The first draw has not gone to the end yet.
    let drawn = page.seen > 0 && reach > px(0.);
    let left = reach - above;
    if !drawn || left < px(60.) || above > scroll.bounds().size.height {
        return hidden;
    }
    page.show_all = true;
    // Their height is known once they are drawn.
    let shell = cx.weak_entity();
    window.on_next_frame(move |_, cx| {
        let at = scroll.offset();
        scroll.set_offset(point(at.x, left - scroll.max_offset().y));
        let _ = shell.update(cx, |_, cx| cx.notify());
    });
    0
}
