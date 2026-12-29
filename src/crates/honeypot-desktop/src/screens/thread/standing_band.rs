//! In one column, "Where it stands" is a band over the conversation: one line, and unfolded all
//! that the columns of a wide window show. It scrolls alone, and leaves room for the conversation.

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::home_state::Told;
use super::home_status::{self, Place, summary};
use super::page_parts::PAGE_SIDE;
use super::{home_request, side_rows};
use crate::app::Shell;
use crate::screens::machine_notice;
use honeypot_ui::components::*;
use honeypot_ui::i18n::tr;
use honeypot_ui::theme::{self, c};
use honeypot_view::board::Row;
use honeypot_view::tabs::Tab;
use honeypot_view::thread::{StandingText, excerpt};

pub(super) fn band(
    shell: &mut Shell,
    row: &Row,
    told: &Told,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> Div {
    let open = shell.thread.page(&Tab::Home).show_request;
    let band = div()
        .flex()
        .flex_col()
        .flex_none()
        .w_full()
        .bg(c(theme::SURFACE_SOFT))
        .border_b_1()
        .border_color(c(theme::BORDER))
        .child(line(shell, told, open, cx));
    if !open {
        return band;
    }
    let content = content(shell, row, told, window, cx);
    band.max_h(relative(0.6)).child(
        div()
            .id("home-band")
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&shell.thread.page(&Tab::Home).side_scroll)
            .children(content),
    )
}

/// The line that folds: the title, the words cut at the width, when they were said.
fn line(shell: &Shell, told: &Told, open: bool, cx: &mut Context<Shell>) -> Div {
    let standing = told.standing.as_ref();
    let title = if told.request.is_some() {
        tr("ui.thread.details")
    } else {
        standing.map_or(tr("ui.thread.status"), |s| s.title.clone().into())
    };
    let text = standing.map(|standing| match &standing.text {
        StandingText::Plain(text) | StandingText::Quote(text) => text.clone(),
        StandingText::Document { name, .. } => {
            summary(shell, name).map_or_else(String::new, |text| excerpt(&text))
        }
    });
    let failed = standing.is_some_and(|standing| standing.passed == Some(false));
    let label = if open {
        "ui.home.band.close"
    } else {
        "ui.home.band.open"
    };
    let fold = icon_button(
        "band-fold",
        if open {
            AppIcon::ChevronUp
        } else {
            AppIcon::ChevronDown
        },
        tr(label),
        IconBtnKind::Ghost,
    )
    .aria_expanded(open)
    .on_click(cx.listener(|this, _, _, cx| {
        let page = this.thread.page_mut(&Tab::Home);
        page.show_request = !page.show_request;
        cx.notify();
    }));
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap_3()
        .w_full()
        .min_h(px(44.))
        .py_1()
        .pl(px(PAGE_SIDE))
        .pr(px(14.))
        .child(
            div()
                .flex_none()
                .font_family(theme::display())
                .text_size(theme::text_lead())
                .font_weight(FontWeight::SEMIBOLD)
                .child(title),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .when(failed, |s| {
                    s.font_weight(FontWeight::SEMIBOLD)
                        .text_color(c(theme::DANGER))
                })
                .children(text.filter(|_| !open && told.request.is_none())),
        )
        .children(machine_notice::seen_at(shell).map(|seen| seen.flex_none()))
        .children(standing.and_then(|s| s.when.clone()).map(|when| {
            div()
                .flex_none()
                .max_w(relative(0.35))
                .truncate()
                .text_size(theme::text_meta())
                .text_color(c(theme::TEXT_SUBTLE))
                .child(when)
        }))
        .children(standing.and_then(|s| home_status::open_summary(s, cx)))
        .child(fold)
}

/// Two columns, then the request on the whole width.
fn content(
    shell: &mut Shell,
    row: &Row,
    told: &Told,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> [Div; 2] {
    let column = || div().flex().flex_col().flex_1().min_w_0().gap(px(22.));
    let words = if told.request.is_some() {
        home_status::supplement(shell, told, cx)
    } else {
        told.standing
            .as_ref()
            .map(|standing| home_status::words(shell, standing, cx))
    };
    let mut parts = |places: &[Place]| -> Vec<Div> {
        let parts = places.iter();
        parts
            .filter_map(|place| home_status::part(shell, row, told, *place, cx))
            .collect()
    };
    let left = column()
        .children(words)
        .children(parts(&[Place::Steps, Place::Points]));
    let right = column().children(parts(&[Place::Documents, Place::Notes, Place::AgentNotes]));
    let request = home_request::request(shell, row, window, cx);
    let padded = |content: Div| div().flex_none().w_full().px(px(PAGE_SIDE)).child(content);
    [
        padded(
            div()
                .flex()
                .items_start()
                .gap(px(32.))
                .child(left)
                .child(right),
        )
        .pt(px(8.))
        .pb(px(22.)),
        padded(side_rows::rule())
            .child(request.pt(px(18.)))
            .pb(px(18.)),
    ]
}
