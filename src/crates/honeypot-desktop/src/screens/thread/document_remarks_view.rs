//! What shows of the remarks on a document: a card beside each passage, or under it when there is
//! no room, and the bar that sends them all.

use std::rc::Rc;

use gpui_kit::component::text::TextViewState;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use honeypot_core::Remark;

use super::document_answers::{failure, send_keys, text_link, words_box};
use super::document_remarks::{
    Edit, activate, delete, edit, leave_edit, save, see, send, show_outline, undo,
};
use super::document_state;
use super::page_parts::PAGE_SIDE;
use crate::app::Shell;
use crate::screens::cut_notice::{named, open_is_quiet, writing, writing_icon, writing_main};
use honeypot_ui::components::*;
use honeypot_ui::i18n::tr;
use honeypot_ui::theme::{self, c};
use honeypot_view::documents::{remarks_bar, remarks_count, stack};
use honeypot_view::tabs::Tab;

/// The column of the cards.
pub(super) const CARDS: f32 = 280.;
/// The choice between the cards and the outline, over the column.
pub(super) const CHOICE: f32 = 44.;
/// Between two cards.
const GAP: f32 = 8.;
/// A card not measured yet.
const CARD: f32 = 80.;

/// "3 remarks | Outline", at the top of the side of the text.
pub(super) fn choice(
    shell: &Shell,
    tab: &Tab,
    titles: bool,
    cx: &mut Context<Shell>,
) -> Stateful<Div> {
    let remarks = &shell.thread.page(tab).paper.remarks;
    let outline = remarks.outline && titles;
    let count = remarks_count(remarks.list.len());
    let (cards, plan) = (tab.clone(), tab.clone());
    div()
        .id("remarks-choice")
        .flex()
        .w(px(CARDS))
        .h(px(CHOICE))
        .bg(c(theme::SURFACE))
        .role(Role::TabList)
        .child(
            honeypot_ui::components::tab("remarks-cards", count, !outline).on_click(cx.listener(
                move |shell, _, _, cx| {
                    show_outline(shell, &cards, false, cx);
                },
            )),
        )
        .children(titles.then(|| {
            honeypot_ui::components::tab("remarks-outline", tr("ui.remarks.plan"), outline)
                .on_click(cx.listener(move |shell, _, _, cx| show_outline(shell, &plan, true, cx)))
        }))
}

/// The cards, each beside its passage; the ones that would cover another go lower.
pub(super) fn column(shell: &Shell, tab: &Tab, cx: &mut Context<Shell>) -> Div {
    let paper = &shell.thread.page(tab).paper;
    let remarks = &paper.remarks;
    let layout = Rc::clone(&remarks.layout);
    // The view of the block that has the passage, and how far in it the passage starts.
    type Anchor = Option<(Entity<TextViewState>, usize)>;
    let anchors: Vec<(String, Anchor)> = (remarks.list.iter())
        .map(|remark| {
            let spot = remarks.spots_of(&remark.id).and_then(|spots| spots.first());
            let view = spot
                .zip(paper.sheet.as_ref())
                .and_then(|(spot, sheet)| Some((sheet.views.get(spot.0)?.clone(), spot.1.start)));
            (remark.id.clone(), view)
        })
        .collect();
    let place = {
        let layout = Rc::clone(&layout);
        move |cx: &App| -> Vec<f32> {
            let layout = layout.borrow();
            let wanted = anchors.iter().map(|(_, anchor)| {
                let Some((view, start)) = anchor else {
                    return CHOICE;
                };
                let view = view.read(cx);
                let (bounds, length) = (view.bounds(), view.rendered_text().as_str().len().max(1));
                let down = bounds.size.height * (*start as f32 / length as f32);
                f32::from(bounds.top() + down - layout.column).max(CHOICE)
            });
            let height = |(id, _): &(String, Anchor)| {
                layout
                    .heights
                    .get(id)
                    .map_or(CARD, |height| f32::from(*height))
            };
            let heights: Vec<f32> = anchors.iter().map(height).collect();
            stack(&wanted.collect::<Vec<_>>(), &heights, GAP)
        }
    };
    let tops = place(cx);
    let mut column = div().relative().flex_none().w(px(CARDS));
    let mut bottom = 0f32;
    for (remark, top) in remarks.list.iter().zip(&tops) {
        let known = layout.borrow().heights.get(&remark.id).copied();
        bottom = top + known.map_or(CARD, f32::from);
        let (heights, id) = (Rc::clone(&layout), remark.id.clone());
        let measure = canvas(
            move |bounds, _, _| {
                heights.borrow_mut().heights.insert(id, bounds.size.height);
            },
            |_, (), _, _| {},
        );
        let card = card(shell, tab, remark, cx).child(measure.absolute().inset_0());
        column = column.child(
            div()
                .absolute()
                .top(px(*top))
                .left_0()
                .w_full()
                // Placed at the next draw, once its height is known.
                .when(known.is_none(), |card| card.invisible())
                .child(card),
        );
    }
    let weak = cx.entity().downgrade();
    let own = Rc::clone(&layout);
    // Painted last: the text and the cards are where they will be.
    let settle = canvas(
        move |bounds, _, _| own.borrow_mut().column = bounds.top(),
        move |_, (), window, cx| {
            let now = place(cx);
            let moved = now
                .iter()
                .zip(&tops)
                .any(|(now, then)| (now - then).abs() > 0.5);
            if moved {
                window.on_next_frame(move |_, cx| {
                    let _ = weak.update(cx, |_, cx| cx.notify());
                });
            }
        },
    );
    column.h(px(bottom)).child(settle.absolute().inset_0())
}

/// The cards that go under this block, or over the text (`None`): those without a place.
pub(super) fn inline(
    shell: &Shell,
    tab: &Tab,
    block: Option<usize>,
    cx: &mut Context<Shell>,
) -> Option<Div> {
    let remarks = &shell.thread.page(tab).paper.remarks;
    let here = |remark: &&Remark| match remarks.spots_of(&remark.id) {
        Some(spots) => spots.last().map(|spot| spot.0) == block,
        None => block.is_none(),
    };
    let cards: Vec<_> = (remarks.list.iter().filter(here))
        .map(|remark| card(shell, tab, remark, cx))
        .collect();
    let any = !cards.is_empty();
    any.then(|| {
        div()
            .flex()
            .flex_col()
            .gap(px(GAP))
            .mt(px(GAP))
            .children(cards)
    })
}

fn card(shell: &Shell, tab: &Tab, remark: &Remark, cx: &mut Context<Shell>) -> Stateful<Div> {
    let remarks = &shell.thread.page(tab).paper.remarks;
    let on = remarks.active.as_ref() == Some(&remark.id);
    let named_id = |part: &str| SharedString::from(format!("remark-{part}-{}", remark.id));
    let view = div()
        .id(named_id("card"))
        .relative()
        .flex()
        .flex_col()
        .gap_2()
        .p(px(12.))
        .rounded(theme::radius())
        .border_1()
        .border_color(c(if on { theme::FOCUS_RING } else { theme::BORDER }))
        .bg(c(theme::SURFACE))
        .text_size(theme::text_secondary())
        .when(on, |card| card.shadow(theme::shadow_raised()));
    let lost = remarks.is_lost(&remark.id).then(|| {
        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(
                div()
                    .line_clamp(3)
                    .text_color(c(theme::TEXT_STRONG_MUTED))
                    .child(format!("« {} »", remark.quote)),
            )
            .child(
                div()
                    .text_size(theme::text_meta())
                    .text_color(c(theme::TEXT_SUBTLE))
                    .child(tr("ui.remarks.lost")),
            )
    });
    if let Some(edit) = remarks.edit.as_ref().filter(|edit| edit.id == remark.id) {
        return view.children(lost).child(form(shell, tab, edit, cx));
    }
    let cut = open_is_quiet(shell);
    let tool = |part: &str, name: AppIcon, label: SharedString| {
        icon_button_lines(named_id(part), name, named(label, cut), IconBtnKind::Ghost)
    };
    let (of, id) = (tab.clone(), remark.id.clone());
    let change = writing_icon(
        tool("edit", AppIcon::Edit, tr("ui.remarks.edit")),
        cut,
        cx,
        move |shell, window, cx| {
            cx.stop_propagation();
            edit(shell, &of, &id, window, cx);
        },
    );
    let (of, id) = (tab.clone(), remark.id.clone());
    let remove = writing_icon(
        tool("delete", AppIcon::Trash, tr("ui.remarks.delete")),
        cut,
        cx,
        move |shell, window, cx| {
            cx.stop_propagation();
            delete(shell, &of, vec![id.clone()], window, cx);
        },
    );
    let tools = div().flex().flex_none().child(change).child(remove);
    let (of, id) = (tab.clone(), remark.id.clone());
    let line = div()
        .flex()
        .items_start()
        .gap_1()
        .child(
            div()
                .flex_1()
                .min_w_0()
                .pt(px(4.))
                .child(remark.text.clone()),
        )
        .child(tools);
    focusable(view)
        .cursor_pointer()
        .role(Role::Button)
        .aria_label(remark.text.clone())
        .children(lost)
        .child(line)
        .on_click(cx.listener(move |shell, _, _, cx| activate(shell, &of, &id, cx)))
}

fn form(shell: &Shell, tab: &Tab, edit: &Edit, cx: &mut Context<Shell>) -> Div {
    let mut buttons = div().flex().flex_wrap().items_center().gap_2();
    if edit.sending {
        buttons = buttons
            .min_h(px(28.))
            .child(spinner("remark-saving"))
            .child(muted(tr("ui.document.sending")));
    } else {
        let (kept, left) = (tab.clone(), tab.clone());
        let go = low(button(
            "remark-save",
            tr("ui.remarks.save"),
            BtnKind::Secondary,
        ));
        let go = writing(go, open_is_quiet(shell), cx, move |shell, window, cx| {
            save(shell, &kept, window, cx);
        });
        let out = low(button(
            "remark-cancel",
            tr("ui.remarks.cancel"),
            BtnKind::Ghost,
        ))
        .on_click(cx.listener(move |shell, _, _, cx| leave_edit(shell, &left, cx)));
        buttons = buttons.child(go).child(out);
    }
    div()
        .flex()
        .flex_col()
        .gap_2()
        .child(words_box(&edit.field, tr("ui.remarks.edit"), cx))
        .children(edit.failed.as_deref().map(failure))
        .child(buttons)
}

/// Before the first remark: how to write one. Only on a document an agent can answer for.
pub(super) fn start(shell: &Shell, tab: &Tab) -> Option<Div> {
    let paper = &shell.thread.page(tab).paper;
    let none = paper.remarks.list.is_empty() && shell.thread.agent_count() > 0;
    let text = paper
        .sheet
        .as_ref()
        .is_some_and(|sheet| !sheet.blocks.is_empty());
    (none && text).then(|| {
        div()
            .flex()
            .items_center()
            .gap_2()
            .child(icon_colored(AppIcon::Edit, ICON_SMALL, theme::TEXT_SUBTLE))
            .child(muted(tr("ui.remarks.start")))
    })
}

/// Under the document, while remarks wait: how many, a word for the whole, and "Send to Dev".
pub(super) fn bar(shell: &Shell, tab: &Tab, cx: &mut Context<Shell>) -> Option<Div> {
    let remarks = &shell.thread.page(tab).paper.remarks;
    let detail = document_state::shown(shell, tab)?;
    if remarks.list.is_empty() {
        return None;
    }
    let words = remarks_bar(remarks.list.len(), &detail.summary.updated_by);
    let cut = open_is_quiet(shell);
    let (sent, cleared) = (tab.clone(), tab.clone());
    let go = if remarks.sending {
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap_2()
            .child(spinner("remarks-sending"))
            .child(muted(tr("ui.document.sending")))
            .into_any_element()
    } else {
        let go = button_with_icon("remarks-send", AppIcon::Send, words.send, BtnKind::Primary);
        writing_main(go, cut, cx, move |shell, window, cx| {
            send(shell, &sent, window, cx);
        })
        .flex_none()
        .into_any_element()
    };
    let ids: Vec<String> = remarks.list.iter().map(|r| r.id.clone()).collect();
    let clear = (!remarks.sending).then(|| {
        let clear = text_link("remarks-clear", tr("ui.remarks.delete_all"))
            .text_size(theme::text_meta())
            .text_color(c(theme::TEXT_SUBTLE));
        writing(clear, cut, cx, move |shell, window, cx| {
            delete(shell, &cleared, ids.clone(), window, cx);
        })
    });
    let field = (remarks.all.as_ref()).map(|field| {
        words_box(field, tr("ui.remarks.all"), cx)
            .min_h(px(36.))
            .border_1()
            .border_color(c(theme::BORDER_STRONG))
    });
    let first = div()
        .flex()
        .items_center()
        .gap_3()
        .child(
            div()
                .flex_none()
                .font_weight(FontWeight::SEMIBOLD)
                .child(words.count),
        )
        .child(div().flex_1().min_w_0().children(field))
        .child(go);
    let second = div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap_3()
        .child(
            div()
                .text_size(theme::text_meta())
                .text_color(c(theme::TEXT_SUBTLE))
                .child(words.hint),
        )
        .children(clear)
        .child(send_keys());
    Some(
        div()
            .flex()
            .flex_col()
            .flex_none()
            .gap_2()
            .px(px(PAGE_SIDE))
            .py(px(12.))
            .border_t_1()
            .border_color(c(theme::BORDER))
            .bg(c(theme::SURFACE))
            .child(first)
            .children(remarks.failed.as_deref().map(failure))
            .child(second),
    )
}

/// "3 remarks sent to Dev", over the page.
pub(super) fn said(shell: &Shell, tab: &Tab, cx: &mut Context<Shell>) -> Option<Div> {
    let said = shell.thread.page(tab).paper.remarks.said.as_ref()?;
    let link = |id: &'static str, label: SharedString| {
        said_action(id, label.clone()).child(
            div()
                .border_b_1()
                .border_color(c(theme::ON_INVERSE).opacity(0.5))
                .child(label),
        )
    };
    let of = tab.clone();
    let action = if said.undo.is_empty() {
        link("remarks-see", tr("ui.remarks.see"))
            .on_click(cx.listener(move |shell, _, _, cx| see(shell, &of, cx)))
    } else {
        let back = link("remarks-undo", tr("ui.stall.circles.undo"));
        writing(back, open_is_quiet(shell), cx, move |shell, window, cx| {
            undo(shell, &of, window, cx);
        })
    };
    Some(super::document_popup::over_page(said_card(
        "remarks-said",
        said.text.clone(),
        [action],
    )))
}
