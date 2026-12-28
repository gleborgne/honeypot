//! The logbook beside the conversation: one small line per batch of work, the first on top, like the
//! map of the talk of an agent. Resting on one says what the batch was; a click shows its card.

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::agent_map::{ROOM, WIDE, dash};
use super::logbook::{only, reveal};
use crate::app::Shell;
use honeypot_ui::components::*;
use honeypot_ui::i18n::tr;
use honeypot_ui::theme::{self, c};
use honeypot_view::thread::{IndexLine, LogbookView};

/// Over and under the lines, the button included.
const AROUND: f32 = 90.;

/// `pane`: the part of the page that scrolls. `None`: no batch yet, or no room beside the text.
pub(super) fn map(
    shell: &Shell,
    book: &LogbookView,
    pane: Size<Pixels>,
    cx: &mut Context<Shell>,
) -> Option<Stateful<Div>> {
    let width = f32::from(pane.width);
    // Zero: the page was never drawn yet.
    if book.index.is_empty() || (width > 0. && width < ROOM) {
        return None;
    }
    let wide = width >= WIDE;
    let room = (f32::from(pane.height) - AROUND).max(60.);
    let pitch = (room / book.index.len() as f32).clamp(5., 12.);
    let turns = book.current.as_ref().is_some_and(|now| now.turns);
    let folds = &shell.thread.home().folds;
    let lines: Vec<_> = (book.index.iter().enumerate())
        .map(|(n, line)| {
            let card = (book.cards.iter()).find(|card| Some(&card.batch) == line.batch.as_ref());
            let open = card.is_some_and(|card| {
                let chosen = folds.get(&card.batch).copied();
                chosen.unwrap_or(card.open)
            });
            let look = match line.batch {
                None if turns => Look::Working,
                _ if open => Look::Open,
                _ => Look::Past,
            };
            tick(n, line, look, pitch, wide, cx)
        })
        .collect();
    Some(
        div()
            .id("logbook-map")
            .absolute()
            .top(px(12.))
            .right(px(if wide { 14. } else { 0. }))
            .flex()
            .flex_col()
            .items_center()
            .w(px(if wide { 40. } else { 28. }))
            .role(Role::Navigation)
            .aria_label(tr("ui.logbook.name"))
            .children(filter(shell, book, cx))
            .when_some(book.more.clone(), |map, more| {
                // The oldest ones are not kept on screen: said where they would be.
                map.child(with_tooltip(
                    div()
                        .id("logbook-more")
                        .text_color(c(theme::TEXT_SUBTLE))
                        .child(icon(AppIcon::More, ICON_SMALL)),
                    more.into(),
                ))
            })
            .children(lines),
    )
}

#[derive(Clone, Copy)]
enum Look {
    Past,
    /// Its card is open in the conversation.
    Open,
    /// An agent works on it now.
    Working,
}

fn tick(
    n: usize,
    line: &IndexLine,
    look: Look,
    pitch: f32,
    wide: bool,
    cx: &mut Context<Shell>,
) -> Stateful<Div> {
    let (length, color) = match look {
        Look::Past => (16., theme::PANE_LINE),
        Look::Open => (24., theme::TEXT),
        Look::Working => (24., theme::RUNNING),
    };
    let length = if wide { length } else { length * 0.65 };
    let name = SharedString::from(line.text.clone());
    let mut tip = vec![name.clone()];
    tip.extend(line.took.clone().map(SharedString::from));
    let group = SharedString::from(format!("logbook-tick-{n}"));
    let batch = line.batch.clone();
    let place = focusable(
        div()
            .id(group.clone())
            .group(group.clone())
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .w_full()
            .h(px(pitch))
            .cursor_pointer()
            .role(Role::Button)
            .aria_label(name)
            .on_click(cx.listener(move |shell, _, _, cx| reveal(shell, batch.as_ref(), cx))),
    );
    let longer = px(if wide { 28. } else { 20. });
    with_tooltip_lines(place, tip).child(
        dash(length, color).group_hover(group, move |line| line.w(longer).bg(c(theme::TEXT))),
    )
}

/// The logbook alone, without the messages.
fn filter(shell: &Shell, book: &LogbookView, cx: &mut Context<Shell>) -> Option<Stateful<Div>> {
    if book.cards.is_empty() {
        return None;
    }
    let alone = shell.thread.home().only;
    let label = match alone {
        true => "ui.logbook.all",
        false => "ui.logbook.only",
    };
    let button = icon_button(
        "logbook-only",
        AppIcon::OnlyLogbook,
        tr(label),
        IconBtnKind::Ghost,
    )
    .when(alone, |s| {
        s.bg(c(theme::SURFACE_MUTED)).text_color(c(theme::TEXT))
    })
    .aria_selected(alone)
    .on_click(cx.listener(|shell, _, _, cx| only(shell, cx)));
    Some(button)
}
