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

/// The width of the titles, at the left of the box.
const TITLES: f32 = 130.;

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
    let essential = top
        .essential
        .map(|(title, text)| (label(title, None), div().child(text)));
    let since = top.since.map(|since| {
        let title = label(since.title.clone(), None);
        (title, since_view(tab, since, cx))
    });
    let decide = top.decide.map(|decide| {
        let title = label(decide.title.clone(), decide.left.clone());
        (title, decide_view(shell, tab, &decide, cx))
    });
    Some(framed([essential, since, decide].into_iter().flatten()))
}

/// What the comparison on screen says in a few words.
pub(super) fn compared(comparing: &Comparing) -> Div {
    let text = match &comparing.explained {
        Some(text) => div()
            .child(text.clone())
            .child(small(comparing.detail.clone())),
        None => div().child(comparing.detail.clone()),
    };
    framed([(label(comparing.title.clone(), None), text)])
}

fn framed(rows: impl IntoIterator<Item = (Div, Div)>) -> Div {
    let mut view = div()
        .flex()
        .flex_col()
        .flex_none()
        .rounded(theme::radius_section())
        .border_1()
        .border_color(c(theme::BORDER))
        .line_height(relative(1.5));
    for (ix, (title, content)) in rows.into_iter().enumerate() {
        let row = div()
            .flex()
            .items_start()
            .gap_4()
            .px(px(18.))
            .py(px(14.))
            .child(title)
            .child(content.flex_1().min_w_0());
        view = view.child(if ix > 0 {
            row.border_t_1().border_color(c(theme::BORDER))
        } else {
            row
        });
    }
    view
}

/// "To decide" in bold, then "1 left out of 2".
fn label(title: String, left: Option<String>) -> Div {
    let start = title.len();
    let text = match left {
        Some(left) => format!("{title} {left}"),
        None => title,
    };
    let quiet = HighlightStyle {
        color: Some(c(theme::TEXT_SUBTLE)),
        font_weight: Some(FontWeight::NORMAL),
        ..HighlightStyle::default()
    };
    let end = text.len();
    let marks = (end > start).then_some((start..end, quiet));
    div()
        .flex_none()
        .w(px(TITLES))
        .font_weight(FontWeight::SEMIBOLD)
        .child(StyledText::new(text).with_highlights(marks))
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
    let cards = decide.cards.iter().enumerate();
    let cards: Vec<Div> = cards
        .map(|(ix, card)| question(shell, tab, card, main == Some(ix), cx))
        .collect();
    div().flex().flex_col().gap(px(14.)).children(cards)
}
