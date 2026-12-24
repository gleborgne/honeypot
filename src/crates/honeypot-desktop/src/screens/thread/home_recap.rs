//! What was done, on the first page of a task nobody works on any more: the summary the agents
//! left, else their last words.

use gpui_kit::*;
use jiff::Timestamp;

use super::open_tab;
use super::spoken::spoken;
use crate::app::Shell;
use honeypot_ui::components::*;
use honeypot_ui::i18n::tr;
use honeypot_view::board::Row;
use honeypot_view::tabs::Tab;
use honeypot_view::thread::{self as model, Recap};

pub(super) fn of(shell: &Shell, row: &Row) -> Option<Recap> {
    let st = &shell.thread;
    model::recap(row, &st.runs, &st.thread, &st.documents, Timestamp::now())
}

pub(super) fn recap(shell: &Shell, recap: Recap, cx: &mut Context<Shell>) -> Div {
    let page = shell.thread.page(&Tab::Home);
    let read = page
        .document
        .as_ref()
        .filter(|d| Some(&d.summary.name) == recap.document.as_ref())
        .map(|d| model::without_title(&d.text).to_owned());
    let text = match (&recap.document, read) {
        // Still being read: not the last words, which would then be replaced.
        (Some(_), None) => None,
        (_, Some(text)) => Some(text),
        (None, None) => recap.words,
    };
    let loading = recap.document.is_some() && text.is_none();
    let open = recap.document.map(|name| {
        square_button(
            "recap-open",
            AppIcon::FileRead,
            vec![tr("ui.thread.recap.open")],
            SquareKind::Ghost,
        )
        .on_click(cx.listener(move |this, _, _, cx| {
            open_tab(this, Tab::Document(name.clone()), cx);
        }))
    });
    let body = match text.filter(|t| !t.is_empty()) {
        Some(text) => spoken(shell, "home-recap".into(), &text, cx).into_any_element(),
        None if loading => muted(tr("ui.project.loading")).into_any_element(),
        None => muted(tr("ui.thread.recap.none")).into_any_element(),
    };
    div()
        .flex()
        .flex_col()
        .gap(px(10.))
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap_2()
                .child(super::documents::heading(tr("ui.thread.recap")))
                .children(open),
        )
        .children((!recap.facts.is_empty()).then(|| muted(recap.facts)))
        .child(div().min_w_0().child(body))
}
