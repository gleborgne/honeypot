//! Pieces shared by the panels: margins, breadcrumb, progress line, agent chip,
//! long conversations.

use gpui_kit::*;
use honeypot_core::AgentRef;

use super::{Panel, open_panel};
use crate::app::Shell;
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trn};
use honeypot_ui::theme::{self, c};
use honeypot_view::board::Row;
use honeypot_view::thread::{self as model, Segment};

/// Space on both sides of the main area.
pub(super) const SIDE: f32 = 32.;

/// Where the text of an agent or of a document starts: right of the back button.
pub(super) const INDENT: f32 = 80.;

/// The back button and "Task > page", over what is under the task.
pub(super) fn breadcrumb(row: &Row, back: Panel, page: String, cx: &mut Context<Shell>) -> Div {
    let to_task = back.clone();
    div()
        .flex()
        .items_center()
        .gap_4()
        .child(
            square_button(
                "panel-back",
                AppIcon::Back,
                vec![tr("ui.thread.back")],
                SquareKind::Outline,
            )
            .on_click(cx.listener(move |this, _, _, cx| open_panel(this, back.clone(), cx))),
        )
        .child(
            div()
                .flex()
                .flex_1()
                .min_w_0()
                .items_center()
                .gap_2()
                .child(
                    focusable(
                        div()
                            .id("crumb-task")
                            .min_w_0()
                            .max_w(relative(0.45))
                            .truncate()
                            .text_size(px(15.))
                            .text_color(c(theme::ACCENT_TEXT_ON_SOFT))
                            .cursor_pointer()
                            .role(Role::Link)
                            .hover(|s| s.underline()),
                    )
                    .on_click(
                        cx.listener(move |this, _, _, cx| open_panel(this, to_task.clone(), cx)),
                    )
                    .child(row.task.title.clone()),
                )
                .child(icon_colored(
                    AppIcon::ChevronRight,
                    ICON_SMALL,
                    theme::TEXT_SUBTLE,
                ))
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_size(px(18.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(page),
                ),
        )
}

/// The pieces of a progress, side by side. `soft`: what is done but not verified is lighter.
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
        line = line.child(div().w(px(width)).h(px(8.)).rounded_full().bg(color));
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
            .text_size(px(theme::TEXT_SECONDARY))
            .text_color(c(theme::TEXT_STRONG_MUTED))
            .cursor_pointer()
            .role(Role::Button)
            .aria_label(title.clone())
            .hover(|s| s.bg(c(theme::SURFACE_MUTED)))
            .on_click(cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                open_panel(this, Panel::Agent(agent.clone()), cx);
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
pub(super) fn older(shell: &Shell, total: usize, cx: &mut Context<Shell>) -> (usize, Option<Div>) {
    let hidden = total.saturating_sub(SHOWN_BLOCKS);
    if hidden == 0 || shell.thread.show_all {
        return (0, None);
    }
    let more = div().flex().justify_center().child(
        button(
            "show-older",
            trn("ui.thread.older", hidden),
            BtnKind::Secondary,
        )
        .on_click(cx.listener(|this, _, _, cx| {
            this.thread.show_all = true;
            cx.notify();
        })),
    );
    (hidden, Some(more))
}
