//! "Since your last visit": what is new, then what is still to look at. Each count filters the
//! Board. What happened, told by the concierge, unfolds under them.

use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use super::{Drawn, digest, meta, notice, story};
use crate::app::Shell;
use crate::screens::cut_notice;
use honeypot_ui::components::*;
use honeypot_ui::i18n::tr;
use honeypot_ui::theme::{self, c};
use honeypot_view::board::{Filter, Since, SinceItem};
use honeypot_view::board_layout::is_tight;

/// `None` when this service keeps no mark and nothing is left to look at.
pub(super) fn band(drawn: &Drawn, since: &Since, cx: &mut Context<Shell>) -> Option<Div> {
    let can_ask = story::can_ask(drawn);
    if since.when.is_none() && since.standing.is_empty() && !can_ask {
        return None;
    }
    let part = || {
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_x_1()
            .gap_y_1p5()
    };
    let news = part()
        .child(icon_colored(AppIcon::SinceVisit, ICON, theme::TEXT_SUBTLE))
        .child(
            div()
                .mx_1()
                .font_weight(FontWeight::SEMIBOLD)
                .child(tr("ui.since.title")),
        )
        .children(since.when.clone().map(|when| meta(when).mr_1()))
        .children(since.news.iter().map(|item| fact(drawn, item, cx)))
        .children(since.is_quiet().then(|| {
            div()
                .text_color(c(theme::TEXT_SUBTLE))
                .child(tr("ui.since.nothing"))
        }));
    let standing = (!since.standing.is_empty()).then(|| {
        part()
            .child(div().w(px(1.)).h(px(20.)).bg(c(theme::BORDER_STRONG)))
            .child(meta(tr("ui.since.standing")).ml_2().mr_1())
            .children(since.standing.iter().map(|item| fact(drawn, item, cx)))
    });
    let story = story::of(drawn);
    let told = story.is_some();
    let ask = can_ask.then(|| {
        let label = tr("ui.since.what_happened");
        let ask = if is_tight(drawn.page) {
            icon_button("board-story", AppIcon::Concierge, label, IconBtnKind::Ghost)
        } else {
            button_with_icon("board-story", AppIcon::Concierge, label, BtnKind::Secondary)
                .font_weight(FontWeight::SEMIBOLD)
        };
        ask.aria_expanded(told)
            .when(told, |ask| {
                ask.border_color(c(theme::TEXT)).bg(c(theme::SURFACE_MUTED))
            })
            .on_click(cx.listener(move |this, _, window, cx| {
                if told {
                    this.board.story = None;
                    cx.notify();
                } else {
                    story::ask(this, window, cx);
                }
            }))
    });
    let seen = (!since.news.is_empty()).then(|| {
        let cut = drawn.cut.is_some();
        let lines = cut_notice::named(tr("ui.since.mark_seen"), cut);
        let button = icon_button_lines("board-seen", AppIcon::AllSeen, lines, IconBtnKind::Ghost);
        cut_notice::writing_icon(button, cut, cx, notice::all_seen)
    });
    Some(
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_x_2()
            .gap_y_1p5()
            .py(px(5.))
            .pl_4()
            .pr_3()
            .rounded(theme::radius_section())
            .border_1()
            .border_color(c(theme::BORDER))
            .bg(c(theme::SURFACE))
            .child(news)
            .children(standing)
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap_2()
                    .ml_auto()
                    .min_h(px(ICON_BUTTON))
                    .children(digest::toggle(drawn, cx))
                    .children(ask)
                    .children(seen),
            )
            .children(digest::view(drawn, cx))
            .children(story.map(|story| story::view(story, cx))),
    )
}

/// One count: a click keeps only its tasks, another one shows them all again.
fn fact(drawn: &Drawn, item: &SinceItem, cx: &mut Context<Shell>) -> Stateful<Div> {
    let filter = item.filter;
    let on = drawn.shell.board.filter == Some(filter);
    let (name, color) = match filter {
        Filter::Decisions => (AppIcon::HumanGate, theme::TEXT_SUBTLE),
        Filter::Finished => (AppIcon::CircleCheck, theme::SUCCESS),
        Filter::Documents => (AppIcon::FileRead, theme::TEXT_SUBTLE),
        Filter::Circles => (AppIcon::InCircles, theme::DANGER),
        Filter::PointsToCheck => (AppIcon::Points, theme::TEXT_SUBTLE),
        _ => (AppIcon::Doing, theme::TEXT_SUBTLE),
    };
    let count = item.count.to_string();
    let bold = item.text.find(&count).map(|at| {
        let style = HighlightStyle {
            font_weight: Some(FontWeight::SEMIBOLD),
            ..HighlightStyle::default()
        };
        (at..at + count.len(), style)
    });
    let button = focusable(
        div()
            .id(SharedString::from(format!("since-{filter:?}")))
            .flex()
            .flex_none()
            .items_center()
            .gap_1p5()
            .h(px(ICON_BUTTON))
            .px(px(7.))
            .rounded(theme::radius_small())
            .border_1()
            .cursor_pointer()
            .role(Role::Button)
            .aria_label(item.text.clone()),
    );
    let button = if on {
        button
            .border_color(c(theme::TEXT))
            .bg(c(theme::SURFACE_MUTED))
    } else {
        button
            .border_color(transparent_black())
            .hover(|s| s.bg(c(theme::SURFACE_MUTED)))
    };
    button
        .child(icon_colored(name, ICON, color))
        .child(StyledText::new(item.text.clone()).with_highlights(bold))
        .on_click(cx.listener(move |this, _, _, cx| {
            this.board.set_filter((!on).then_some(filter));
            cx.notify();
        }))
}
