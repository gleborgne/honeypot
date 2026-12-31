//! What opens at a passage of a document: the gestures, then the words that go with one. And
//! the message that says what a gesture did, with its "Undo".

use gpui_kit::*;

use super::document_answers::{failure, send_keys, words_box};
use super::document_passage::{
    Line, Step, change, click_out, close_words, lines, run_line, see, send, undo,
};
use super::document_state;
use super::document_text::open_step;
use crate::app::Shell;
use crate::screens::cut_notice::{open_is_quiet, writing, writing_main};
use honeypot_client::ReactionKind;
use honeypot_ui::components::*;
use honeypot_ui::i18n::tr;
use honeypot_ui::theme::{self, c};
use honeypot_view::documents::{gesture_form, remark_form};
use honeypot_view::tabs::Tab;

const MENU: f32 = 330.;
const WORDS: f32 = 460.;
/// Between the passage and what opens at it.
const GAP: f32 = 6.;

/// Where the popup of the passage goes: above it, so that it stays readable; under it when there
/// is no room above.
pub(super) struct Place {
    /// The block that carries it.
    pub(super) block: usize,
    step: Step,
    above: bool,
    top: Pixels,
    left: Pixels,
    width: Pixels,
}

pub(super) fn place(shell: &Shell, tab: &Tab, cx: &App) -> Option<Place> {
    let page = shell.thread.page(tab);
    let step = open_step(shell, tab)?;
    let picked = page.paper.passage.picked.as_ref()?;
    let sheet = page.paper.sheet.as_ref()?;
    let first = sheet.views.get(picked.first())?.read(cx).bounds();
    let (width, height) = match step {
        Step::Menu => (MENU, 44. * lines(shell, tab).len() as f32 + 14.),
        Step::Words(_) | Step::Remark => (WORDS, 190.),
    };
    let width = px(width).min(first.size.width);
    let left = picked.left.min(first.size.width - width).max(px(0.));
    let above = first.top() + picked.top - px(height + GAP + 8.) > page.scroll.bounds().top();
    Some(Place {
        block: if above { picked.first() } else { picked.last() },
        step,
        above,
        top: if above { picked.top } else { picked.bottom },
        left,
        width,
    })
}

impl Place {
    pub(super) fn view(&self, shell: &Shell, tab: &Tab, cx: &mut Context<Shell>) -> Div {
        let popup = match self.step {
            Step::Menu => menu(shell, tab, cx),
            Step::Words(kind) => words(shell, tab, Some(kind), cx),
            Step::Remark => words(shell, tab, None, cx),
        };
        let (anchor, top) = if self.above {
            (Anchor::BottomLeft, self.top - px(GAP))
        } else {
            (Anchor::TopLeft, self.top + px(GAP))
        };
        div().absolute().top(top).left(self.left).child(
            deferred(
                anchored()
                    .anchor(anchor)
                    .snap_to_window_with_margin(px(8.))
                    .child(popup.w(self.width)),
            )
            .with_priority(1),
        )
    }
}

fn popup(id: &'static str) -> Stateful<Div> {
    div()
        .id(id)
        .occlude()
        .flex()
        .flex_col()
        .bg(c(theme::SURFACE))
        .text_size(theme::text_body())
        .border_1()
        .border_color(c(theme::BORDER_STRONG))
        .rounded(theme::radius_menu())
        .shadow(theme::shadow_floating())
}

fn gesture_icon(kind: ReactionKind) -> AppIcon {
    match kind {
        ReactionKind::Note => AppIcon::KeepNote,
        ReactionKind::Ask => AppIcon::Question,
        ReactionKind::Review => AppIcon::ToTask,
        ReactionKind::Point => AppIcon::Points,
    }
}

fn menu(shell: &Shell, tab: &Tab, cx: &mut Context<Shell>) -> Stateful<Div> {
    let cursor = shell.thread.page(tab).paper.passage.cursor;
    let cut = open_is_quiet(shell);
    let out = tab.clone();
    let mut menu = popup("passage-menu")
        .p(px(6.))
        .role(Role::Menu)
        .aria_label(tr("ui.document.gestures"))
        .on_mouse_down_out(cx.listener(move |shell, _, _, cx| click_out(shell, &out, cx)));
    for (ix, line) in lines(shell, tab).into_iter().enumerate() {
        let (name, label, detail, writes) = match line {
            Line::Remark => (
                AppIcon::Edit,
                tr("ui.remarks.add").to_string(),
                tr("ui.remarks.add.detail").to_string(),
                true,
            ),
            Line::Gesture(gesture) => (
                gesture_icon(gesture.kind),
                gesture.label,
                gesture.detail,
                true,
            ),
            Line::Copy => (
                AppIcon::Copy,
                tr("ui.document.copy_text").to_string(),
                String::new(),
                false,
            ),
            Line::Open(target) => (AppIcon::External, target.hint(), String::new(), false),
        };
        let row = focusable(
            div()
                .id(("passage-line", ix))
                .flex()
                .items_start()
                .gap(px(10.))
                .px(px(10.))
                .py(px(8.))
                .rounded(theme::radius_small())
                .cursor_pointer()
                .role(Role::MenuItem)
                .aria_label(match detail.is_empty() {
                    true => label.clone(),
                    false => format!("{label}. {detail}"),
                })
                .hover(|s| s.bg(c(theme::SURFACE_MUTED))),
        )
        .child(div().flex_none().mt(px(2.)).child(icon(name, ICON)))
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .child(div().truncate().child(label))
                .children((!detail.is_empty()).then(|| {
                    div()
                        .text_size(theme::text_meta())
                        .text_color(c(theme::TEXT_SUBTLE))
                        .child(detail)
                })),
        );
        let row = match ix == cursor {
            true => row.bg(c(theme::SURFACE_MUTED)),
            false => row,
        };
        let tab = tab.clone();
        let act = move |shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>| {
            run_line(shell, &tab, ix, window, cx);
        };
        menu = menu.child(writing(row, cut && writes, cx, act));
    }
    menu
}

/// `kind`: `None` for a remark, that waits for the others.
fn words(
    shell: &Shell,
    tab: &Tab,
    kind: Option<ReactionKind>,
    cx: &mut Context<Shell>,
) -> Stateful<Div> {
    let passage = &shell.thread.page(tab).paper.passage;
    let view = popup("passage-words").px(px(16.)).py(px(14.)).gap(px(10.));
    let (Some(detail), Some(field)) = (document_state::shown(shell, tab), &passage.words) else {
        return view;
    };
    let form = match kind {
        Some(kind) => gesture_form(kind, &detail.summary.updated_by),
        None => remark_form(),
    };
    let (crossed, sent, changed) = (tab.clone(), tab.clone(), tab.clone());
    let close = icon_button(
        "passage-close",
        AppIcon::Close,
        tr("ui.common.close"),
        IconBtnKind::Ghost,
    )
    .on_click(cx.listener(move |shell, _, _, cx| close_words(shell, &crossed, cx)));
    let head = div()
        .flex()
        .items_center()
        .gap_2()
        .child(
            div()
                .flex_1()
                .min_w_0()
                .font_weight(FontWeight::SEMIBOLD)
                .child(form.title.clone()),
        )
        .child(close);
    let mut buttons = div().flex().flex_wrap().items_center().gap_2();
    if passage.sending {
        buttons = buttons
            .min_h(px(28.))
            .child(spinner("passage-sending"))
            .child(muted(tr("ui.document.sending")));
    } else {
        let go = low(button("passage-send", form.send, BtnKind::Primary));
        let cut = open_is_quiet(shell);
        let go = writing_main(go, cut, cx, move |shell, window, cx| {
            send(shell, &sent, window, cx);
        });
        let other = low(button("passage-change", form.change, BtnKind::Ghost))
            .on_click(cx.listener(move |shell, _, _, cx| change(shell, &changed, cx)));
        buttons = buttons.child(go).child(other).child(send_keys());
    }
    view.child(head)
        .child(words_box(field, form.title.into(), cx))
        .children(passage.failed.as_deref().map(failure))
        .child(buttons)
}

/// What a gesture just did, at the bottom of the page.
pub(super) fn said(shell: &Shell, tab: &Tab, cx: &mut Context<Shell>) -> Option<Div> {
    let said = shell.thread.page(tab).paper.said.as_ref()?;
    let link = |id: &'static str, label: String| {
        said_action(id, label.clone()).child(
            div()
                .border_b_1()
                .border_color(c(theme::ON_INVERSE).opacity(0.5))
                .child(label),
        )
    };
    let mut actions = Vec::new();
    let text = if said.undone {
        said.confirmed.undone.clone()
    } else {
        let (seen, undone) = (tab.clone(), tab.clone());
        actions.push(
            link("passage-see", said.confirmed.see.clone())
                .on_click(cx.listener(move |shell, _, _, cx| see(shell, &seen, cx))),
        );
        if let Some(label) = said.confirmed.undo.clone().filter(|_| !said.undoing) {
            let cut = open_is_quiet(shell);
            let button = link("passage-undo", label);
            actions.push(writing(button, cut, cx, move |shell, window, cx| {
                undo(shell, &undone, window, cx);
            }));
        }
        let failed = said.failed.clone();
        failed.unwrap_or_else(|| said.confirmed.text.clone())
    };
    let sign = match (said.undoing, &said.failed) {
        (true, _) => spinner("passage-undoing").into_any_element(),
        (_, Some(_)) => {
            icon_colored(AppIcon::CircleAlert, ICON, theme::ON_INVERSE).into_any_element()
        }
        _ => icon_colored(AppIcon::Check, ICON, theme::ON_INVERSE).into_any_element(),
    };
    let card = said_card_signed("passage-said", Some(sign), text, actions);
    Some(over_page(card))
}

/// At the bottom of the page, over its text.
pub(super) fn over_page(card: Stateful<Div>) -> Div {
    div()
        .absolute()
        .left_0()
        .right_0()
        .bottom(px(18.))
        .flex()
        .justify_center()
        .child(deferred(card).with_priority(1))
}
