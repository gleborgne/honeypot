//! The last report of the task, over everything else of the column: what was done, what is left for
//! the human, and one button to read it all. In one column, one line over the band.

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use jiff::Timestamp;

use super::home_status::column_title;
use super::open_tab;
use super::page_parts::PAGE_SIDE;
use super::report_delivery;
use crate::app::Shell;
use honeypot_ui::components::*;
use honeypot_ui::i18n::tr;
use honeypot_ui::theme::{self, c};
use honeypot_view::tabs::Tab;
use honeypot_view::thread::{ReportCard, report_card};

/// The report to show; its text comes with the first page.
pub(super) fn shown(shell: &Shell) -> Option<ReportCard> {
    let text = |name: &str| {
        let read = shell.thread.page(&Tab::Home).document.as_ref()?;
        (read.summary.name == name).then(|| read.text.clone())
    };
    report_card(&shell.thread.documents, text, Timestamp::now())
}

fn read_button(report: &ReportCard, cx: &mut Context<Shell>) -> Stateful<Div> {
    let name = report.document.clone();
    // Dark until it is read: after that, it no longer calls.
    let kind = match report.unread {
        true => BtnKind::Primary,
        false => BtnKind::Secondary,
    };
    low(button_with_icon(
        "report-read",
        AppIcon::FileRead,
        tr("ui.report.read"),
        kind,
    ))
    .flex_none()
    .on_click(cx.listener(move |this, _, _, cx| {
        open_tab(this, Tab::Document(name.clone()), cx);
    }))
}

fn unread(report: &ReportCard) -> Option<Div> {
    report.unread.then(|| {
        div()
            .flex_none()
            .text_size(theme::text_meta())
            .font_weight(FontWeight::SEMIBOLD)
            .child(tr("ui.report.unread"))
    })
}

fn when(report: &ReportCard) -> Div {
    div()
        .flex_none()
        .text_size(theme::text_meta())
        .text_color(c(theme::TEXT_SUBTLE))
        .child(report.when.clone())
}

/// The work went on after it.
fn changed(report: &ReportCard) -> Option<Div> {
    let words = report.changed.clone()?;
    Some(
        div()
            .flex_none()
            .text_size(theme::text_meta())
            .font_weight(FontWeight::SEMIBOLD)
            .child(words),
    )
}

pub(super) fn card(shell: &Shell, cx: &mut Context<Shell>) -> Option<Div> {
    let report = shown(shell)?;
    let head = div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap_x_2()
        .child(column_title(tr("ui.report.title")).flex_1())
        .children(unread(&report))
        .child(when(&report))
        .children(changed(&report));
    let attention = report.attention.clone().map(|words| {
        div()
            .flex()
            .flex_col()
            .gap_1()
            .pt_2()
            .border_t_1()
            .border_color(c(theme::BORDER))
            .child(muted(tr("ui.report.attention")))
            .child(selectable("report-attention", words))
    });
    let card = div()
        .flex()
        .flex_col()
        .gap_2()
        .min_w_0()
        .p_4()
        .bg(c(theme::SURFACE))
        .border_1()
        .border_color(c(match report.unread {
            true => theme::BORDER_STRONG,
            false => theme::BORDER,
        }))
        .rounded(theme::radius())
        .child(head)
        .child(
            div()
                .font_weight(FontWeight::SEMIBOLD)
                .child(report.title.clone()),
        )
        .children(
            report
                .text
                .clone()
                .map(|text| selectable("report-text", text)),
        )
        .children(attention)
        .child(report_delivery::view(
            shell,
            read_button(&report, cx),
            report.unread,
            cx,
        ));
    Some(card)
}

/// "Latest report", its title, and the button.
pub(super) fn line(shell: &Shell, cx: &mut Context<Shell>) -> Option<Div> {
    let report = shown(shell)?;
    Some(
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap_3()
            .w_full()
            .min_h(px(44.))
            .py_1()
            .px(px(PAGE_SIDE))
            .bg(c(theme::SURFACE_SOFT))
            .border_b_1()
            .border_color(c(theme::BORDER))
            .child(
                div()
                    .flex_none()
                    .font_family(theme::display())
                    .text_size(theme::text_lead())
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(tr("ui.report.title")),
            )
            .child(
                div()
                    .min_w_0()
                    .max_w(relative(0.4))
                    .truncate()
                    .when(report.unread, |s| s.font_weight(FontWeight::MEDIUM))
                    .child(report.title.clone()),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_color(c(theme::TEXT_SUBTLE))
                    .children(report.text.clone()),
            )
            .child(when(&report))
            .children(changed(&report))
            .child(read_button(&report, cx)),
    )
}
