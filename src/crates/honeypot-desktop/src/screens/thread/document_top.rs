//! The box above the text of a document: what it says in short, what changed since the last
//! reading, what waits for an answer. In a comparison, what changed.

use gpui_kit::*;
use jiff::Timestamp;

use super::document_answers::{main_question, question, small, text_link};
use crate::app::Shell;
use crate::screens::cut_notice::open_is_quiet;
use honeypot_client::board::DocumentDetail;
use honeypot_ui::theme::{self, c};
use honeypot_view::documents::{Comparing, SinceRead, ToDecide, top_box};
use honeypot_view::tabs::Tab;

/// `None` on an old version: its box would speak of today.
pub(super) fn top(
    shell: &Shell,
    tab: &Tab,
    detail: &DocumentDetail,
    cx: &mut Context<Shell>,
) -> Option<Div> {
    if detail.shown_version < detail.summary.version {
        return None;
    }
    let paper = &shell.thread.page(tab).paper;
    let mut summary = detail.summary.clone();
    // What the human had read before they opened this version, not since.
    summary.read_version = paper.since;
    let asked = DocumentDetail {
        summary,
        shown_version: detail.shown_version,
        text: String::new(),
        items: Vec::new(),
        questions: detail.questions.clone(),
        tracking: None,
    };
    let cut = open_is_quiet(shell);
    let top = top_box(&asked, paper.since_read(), None, cut, Timestamp::now())?;
    let decide = top
        .decide
        .map(|decide| decide_view(shell, tab, &decide, cx));
    let essential = top.essential.map(|(title, text)| {
        div()
            .child(label(title))
            .child(div().text_size(theme::text_lead()).child(text))
    });
    let since = top.since.map(|since| {
        div()
            .text_color(c(theme::TEXT_STRONG_MUTED))
            .text_size(theme::text_secondary())
            .child(since.title.clone())
            .child(since_view(tab, since, cx))
    });
    Some(
        div()
            .flex()
            .flex_col()
            .flex_none()
            .gap_3()
            .line_height(relative(1.5))
            .children(decide)
            .children(essential)
            .children(since),
    )
}

/// What the comparison on screen says in a few words.
pub(super) fn compared(comparing: &Comparing) -> Div {
    let text = match &comparing.explained {
        Some(text) => div()
            .child(text.clone())
            .child(small(comparing.detail.clone())),
        None => div().child(comparing.detail.clone()),
    };
    div()
        .flex_none()
        .line_height(relative(1.5))
        .child(label(comparing.title.clone()))
        .child(text)
}

fn label(title: String) -> Div {
    div()
        .font_family(theme::display())
        .text_size(theme::text_title())
        .font_weight(FontWeight::SEMIBOLD)
        .child(title)
}

fn since_view(tab: &Tab, since: SinceRead, cx: &mut Context<Shell>) -> Div {
    let (tab, version) = (tab.clone(), since.version);
    let see =
        text_link("document-since", since.see).on_click(cx.listener(move |shell, _, _, cx| {
            super::document_page::compare(shell, &tab, Some(version), cx);
        }));
    div()
        .flex()
        .flex_wrap()
        .items_baseline()
        .gap_x(px(6.))
        .child(div().min_w_0().child(since.text))
        .child(see)
        .child(small(since.from))
}

fn decide_view(shell: &Shell, tab: &Tab, decide: &ToDecide, cx: &mut Context<Shell>) -> Div {
    let main = main_question(shell, tab, &decide.cards);
    let mut view = div().flex().flex_col().gap(px(14.));
    if main.is_none() {
        view = view.child(small(decide.title.clone()));
    }
    for (ix, card) in decide.cards.iter().enumerate() {
        let body = question(shell, tab, card, main == Some(ix), cx);
        if main == Some(ix) {
            let heading = match (&card.answered, &decide.left) {
                (_, Some(left)) => format!("{}, {left}", decide.title),
                (Some(answer), None) => answer.text.clone(),
                (None, None) => decide.title.clone(),
            };
            view = view.child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .px(px(22.))
                    .py(px(18.))
                    .rounded(theme::radius_section())
                    .bg(c(theme::HONEY))
                    .text_color(c(theme::ON_ACCENT))
                    .child(small(heading).text_color(c(theme::ON_ACCENT_MUTED)))
                    .child(body),
            );
        } else {
            view = view.child(body);
        }
    }
    view
}
