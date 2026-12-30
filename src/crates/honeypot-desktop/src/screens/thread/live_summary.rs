//! The task summary keeps the same sources and actions across tabs.
use gpui_kit::*;
use honeypot_ui::components::*;
use honeypot_ui::i18n::tr;
use honeypot_ui::markdown::markdown;
use honeypot_ui::theme::{self, c};
use honeypot_view::board::{Row, preview};
use honeypot_view::tabs::Tab;

use super::{home_request, home_status, open_source, open_tab, scene};
use crate::app::Shell;

pub(super) fn header(shell: &Shell, cx: &mut Context<Shell>) -> Div {
    let docked = shell.thread.summary_docked;
    let label = if docked {
        "ui.thread.hide_summary"
    } else {
        "ui.sheet.page.talk"
    };
    div()
        .flex()
        .flex_none()
        .items_center()
        .justify_between()
        .px_4()
        .py_2()
        .border_b_1()
        .border_color(c(theme::BORDER))
        .child(home_status::column_title(tr("ui.thread.live_summary")))
        .child(
            button("summary-return", tr(label), BtnKind::Ghost).on_click(cx.listener(
                move |this, _, _, cx| {
                    if docked {
                        this.thread.summary_choice = Some(false);
                    }
                    this.thread.prefer_talk = true;
                    cx.notify();
                },
            )),
        )
}

pub(super) fn body(
    shell: &mut Shell,
    row: &Row,
    has_cards: bool,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> Div {
    let summary = preview(row, &scene(shell));
    let say = summary.say.whole();
    let show_say = !has_cards || summary.say.kind != honeypot_view::board::SayKind::Decision;
    let current = summary.current.filter(|_| summary.parallel.is_none());
    let mut body = div()
        .flex()
        .flex_col()
        .flex_none()
        .gap_3()
        .w_full()
        .max_w(px(820.))
        .mx_auto()
        .p_4()
        .children(
            summary
                .warning
                .map(|text| div().text_color(c(theme::DANGER)).child(text)),
        )
        .children(summary.parallel.map(muted))
        .children(show_say.then(|| div().font_weight(FontWeight::SEMIBOLD).child(say.clone())))
        .children(current.map(|current| muted(current.text)))
        .children(summary.measure.map(|measure| muted(measure.line())))
        .children((!summary.place.is_empty()).then(|| muted(summary.place)));
    for fact in summary.facts.into_iter().take(3) {
        body = body.child(
            div()
                .text_size(theme::text_secondary())
                .child(format!("{} · {}", fact.when, fact.text)),
        );
    }
    if !summary.sources.is_empty() {
        body = body.child(home_status::column_title(tr("ui.thread.documents")));
    }
    let all = shell.thread.page(&Tab::Home).summary_all;
    let more = summary.sources.len() > 3;
    for source in summary
        .sources
        .into_iter()
        .take(if all { usize::MAX } else { 3 })
    {
        let name = source.document;
        let version = source.version;
        let mut title = source.title;
        if let Some(v) = version {
            title.push_str(&format!(" · v{v}"));
        }
        if let Some(item) = source.item {
            title.push_str(&format!(" · {item}"));
        }
        if source.previous {
            title = format!("{} · {title}", tr("ui.board.variant"));
        }
        let link = focusable(div().id(format!("summary-link-{}", source.id)))
            .role(Role::Button)
            .aria_label(title.clone())
            .cursor_pointer()
            .underline()
            .child(title)
            .on_click(cx.listener(move |this, _, _, cx| {
                if let Some(v) = version {
                    open_source(this, &name, v, cx);
                } else {
                    open_tab(this, Tab::Document(name.clone()), cx);
                }
            }));
        let mut entry = div()
            .flex()
            .flex_col()
            .gap_2()
            .flex_none()
            .p_3()
            .bg(c(theme::SURFACE))
            .border_1()
            .border_color(c(theme::BORDER))
            .rounded(theme::radius())
            .child(link);
        if !source.markdown.is_empty() && !say.contains(&source.markdown) {
            entry = entry.child(
                markdown(
                    format!("summary-body-{}-{}", row.task.id, source.id),
                    source.markdown,
                )
                .text_size(theme::text_secondary()),
            );
        }
        body = body.child(entry);
    }
    if more {
        let label = if all {
            "ui.thread.fewer_documents"
        } else {
            "ui.thread.all_documents"
        };
        body = body.child(
            button("summary-more", tr(label), BtnKind::Ghost)
                .aria_expanded(all)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.thread.page_mut(&Tab::Home).summary_all = !all;
                    cx.notify();
                })),
        );
    }
    let expanded = shell.thread.page(&Tab::Home).show_request;
    body = body.child(
        button(
            "summary-request",
            tr("ui.thread.request"),
            BtnKind::Secondary,
        )
        .aria_expanded(expanded)
        .on_click(cx.listener(move |this, _, _, cx| {
            this.thread.page_mut(&Tab::Home).show_request = !expanded;
            cx.notify();
        })),
    );
    if expanded {
        body = body.child(home_request::request(shell, row, window, cx));
    }
    body
}
