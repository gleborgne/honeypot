//! The text of a document, passage by passage, and its outline at the side.

use gpui_kit::component::text::TextViewState;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use super::document_links::dressed;
use super::document_passage::{Step, key, press, release};
use super::document_state::marked;
use super::{document_popup, document_remarks_view};
use crate::app::Shell;
use honeypot_ui::components::*;
use honeypot_ui::i18n::tr;
use honeypot_ui::markdown::markdown_state;
use honeypot_ui::theme::{self, c};
use honeypot_view::documents::BlockKind;
use honeypot_view::tabs::Tab;

/// The text, from its first passage to its last.
///
/// `cards`: the remarks go under their passages, there is no room beside.
pub(super) fn text(
    shell: &Shell,
    tab: &Tab,
    cards: bool,
    window: &Window,
    cx: &mut Context<Shell>,
) -> Div {
    let page = shell.thread.page(tab);
    let paper = &page.paper;
    let Some(sheet) = &paper.sheet else {
        return div();
    };
    if sheet.blocks.is_empty() {
        return muted(tr("ui.document.no_text"));
    }
    let popup = document_popup::place(shell, tab, cx);
    let mut column = div()
        .id("document-text")
        .flex()
        .flex_col()
        .min_w_0()
        .rounded(theme::radius_small())
        .role(Role::Document)
        .aria_label(tr("ui.document.text"))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener({
                let tab = tab.clone();
                move |shell, event: &MouseDownEvent, _, _| press(shell, &tab, event.position)
            }),
        )
        .on_mouse_up(MouseButton::Left, lets_go(tab, cx))
        .on_mouse_up_out(MouseButton::Left, lets_go(tab, cx));
    if let Some(focus) = &paper.focus {
        column = column.track_focus(focus).tab_index(0);
        let here = focus.is_focused(window);
        let picking = paper.passage.picked.is_some();
        column = column.when(!picking, |column| column.focus_visible(theme::focus_ring));
        // The keys of the form of a passage are its own.
        column = column.when(here, |column| {
            let tab = tab.clone();
            column.on_key_down(cx.listener(move |shell, event, window, cx| {
                key(shell, &tab, event, window, cx);
            }))
        });
    }
    let mut last = None;
    for (ix, (block, view)) in sheet.blocks.iter().zip(&sheet.views).enumerate() {
        let gap = match (last, block.kind) {
            (None, _) => 0.,
            (Some(BlockKind::Point), BlockKind::Point) => 4.,
            (Some(_), BlockKind::Title(_)) => 26.,
            (Some(BlockKind::Title(_)), _) => 12.,
            _ => 18.,
        };
        last = Some(block.kind);
        let title = sheet.outline.iter().position(|title| title.block == ix);
        let mark = title.map(|title| marked(shell, tab, title_place(title)));
        let mut line = div()
            .relative()
            .min_w_0()
            .mt(px(gap))
            .children(mark)
            .child(passage_view(shell, block.kind, view, cx));
        if let Some(popup) = popup.as_ref().filter(|popup| popup.block == ix) {
            line = line.child(popup.view(shell, tab, cx));
        }
        column = column.child(line);
        if cards {
            column = column.children(document_remarks_view::inline(shell, tab, Some(ix), cx));
        }
    }
    let lost = cards.then(|| document_remarks_view::inline(shell, tab, None, cx));
    let lost = lost.flatten().map(|cards| cards.mt_0().mb(px(18.)));
    div().min_w_0().children(lost).child(column)
}

fn passage_view(
    shell: &Shell,
    kind: BlockKind,
    view: &Entity<TextViewState>,
    cx: &mut Context<Shell>,
) -> AnyElement {
    let text = dressed(markdown_state(view), shell, cx);
    match kind {
        BlockKind::Title(_) => text.font_weight(FontWeight::SEMIBOLD).into_any_element(),
        _ => text.into_any_element(),
    }
}

fn lets_go(
    tab: &Tab,
    cx: &mut Context<Shell>,
) -> impl Fn(&MouseUpEvent, &mut Window, &mut App) + 'static {
    let tab = tab.clone();
    cx.listener(move |shell: &mut Shell, event: &MouseUpEvent, window, cx| {
        release(shell, &tab, event.position, window, cx);
    })
}

pub(super) fn title_place(title: usize) -> String {
    format!("title-{title}")
}

/// The titles of the text, at its side; the one being read stands out. A click goes there.
pub(super) fn outline(
    shell: &Shell,
    tab: &Tab,
    titles: &[String],
    cx: &mut Context<Shell>,
) -> Option<Stateful<Div>> {
    if titles.is_empty() {
        return None;
    }
    let page = shell.thread.page(tab);
    let places: Vec<String> = (0..titles.len()).map(title_place).collect();
    let end = page.scroll.max_offset().y;
    // At the very end, the last title is the one read, even when it cannot reach the top.
    let at_end = end > px(0.) && page.scroll.offset().y <= -end + px(2.);
    let current = match at_end {
        true => Some(titles.len() - 1),
        false => page.paper.passed(&places, page.scroll.bounds().top()),
    };
    let top = tr("ui.document.essential");
    let entries = std::iter::once((None, top)).chain(
        (titles.iter().enumerate()).map(|(ix, text)| (Some(ix), SharedString::from(text.clone()))),
    );
    let mut list = div()
        .id("document-outline")
        .flex()
        .flex_col()
        .flex_none()
        .gap_2()
        .w(px(150.))
        .max_h_full()
        .overflow_y_scroll()
        .text_size(theme::text_secondary());
    for (ix, text) in entries {
        let on = ix == current;
        let tab = tab.clone();
        let entry = focusable(
            div()
                .id(("outline", ix.map_or(0, |ix| ix + 1)))
                .flex_none()
                .rounded(theme::radius_tiny())
                .cursor_pointer()
                .role(Role::Button)
                .aria_label(text.clone())
                .text_color(c(if on { theme::TEXT } else { theme::TEXT_SUBTLE }))
                .hover(|s| s.text_color(c(theme::TEXT)))
                .on_click(cx.listener(move |shell, _, _, cx| {
                    let page = shell.thread.page_mut(&tab);
                    match ix {
                        Some(ix) => page.paper.go_to(title_place(ix)),
                        None => page.scroll.set_offset(point(px(0.), px(0.))),
                    }
                    cx.notify();
                })),
        );
        list = list.child(if on {
            entry.font_weight(FontWeight::SEMIBOLD).child(text)
        } else {
            entry.child(text)
        });
    }
    Some(list)
}

/// The step of the passage of a page, when it has a place on screen.
pub(super) fn open_step(shell: &Shell, tab: &Tab) -> Option<Step> {
    let passage = &shell.thread.page(tab).paper.passage;
    passage.picked.as_ref()?;
    passage.step
}
