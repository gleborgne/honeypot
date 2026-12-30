//! The map of a conversation, on the right of the page: one tick per question. Resting on one
//! shows its question and the start of its answer, between its neighbours; a click goes there.

use gpui_kit::*;

use super::agent_talk::Reader;
use super::reading::Jump;
use crate::app::Shell;
use honeypot_ui::components::*;
use honeypot_ui::i18n::tr;
use honeypot_ui::theme::{self, c};
use honeypot_view::tabs::Tab;
use honeypot_view::thread::{self as model, Mark, Talk};

/// Narrower pages have no room for the ticks beside the text.
pub(super) const ROOM: f32 = 560.;
/// From this width the ticks stand apart from the text.
pub(super) const WIDE: f32 = 900.;
/// The card at its tallest, and how far under its top its main message is.
const CARD_HEIGHT: f32 = 310.;
const LEVEL: f32 = 80.;

/// The card and the ticks do not contain each other: the pointer is on one, the other, or none.
#[derive(Default)]
pub struct Peek {
    /// The turn of the last tick under the pointer.
    at: Option<u64>,
    on_ticks: bool,
    on_card: bool,
}

impl Peek {
    /// As if the pointer were on the ticks (demo).
    pub(super) fn show(&mut self) {
        self.on_ticks = true;
    }

    fn is_open(&self) -> bool {
        self.on_ticks || self.on_card
    }
}

/// `current`: the turn at the top of the page. `None`: nothing to find one's way in.
pub(super) fn map(
    reader: &Reader,
    talk: &Talk,
    current: Option<u64>,
    pane: Size<Pixels>,
    cx: &mut Context<Shell>,
) -> Option<Stateful<Div>> {
    let width = f32::from(pane.width);
    // Zero: the page was never drawn yet.
    if talk.turns.len() < 2 || (width > 0. && width < ROOM) {
        return None;
    }
    let marks = talk.marks();
    let wide = width >= WIDE;
    let room = (f32::from(pane.height) - 100.).max(120.);
    let pitch = (room / marks.len() as f32).clamp(5., 12.);
    let peek = &reader.page().reading.peek;
    let place = |seq: Option<u64>| marks.iter().position(|m| Some(m.seq) == seq);
    let at = peek.is_open().then(|| {
        let known = place(peek.at).or_else(|| place(current));
        known.unwrap_or(marks.len() - 1)
    });
    let column = if wide { 40. } else { 22. };
    let tab = reader.tab.clone();
    let ticks = div()
        .id("talk-ticks")
        .flex()
        .flex_col()
        .flex_none()
        .w(px(column))
        .on_hover(cx.listener(move |this, on: &bool, _, cx| {
            this.thread.page_mut(&tab).reading.peek.on_ticks = *on;
            cx.notify();
        }))
        .children(marks.iter().enumerate().map(|(ix, mark)| {
            let here = current == Some(mark.seq);
            tick(
                reader,
                mark,
                here,
                at.map(|at| at.abs_diff(ix)),
                pitch,
                wide,
                cx,
            )
        }));
    let card = at.map(|at| {
        // The message is level with its tick, unless the card would leave the page.
        let top = (at as f32 + 0.5) * pitch - LEVEL;
        card(reader, &marks, at, cx)
            .absolute()
            .right(px(column))
            .top(px(top.min(room - CARD_HEIGHT).max(-10.)))
    });
    Some(
        div()
            .id("talk-map")
            .absolute()
            .top(px(68.))
            .right(px(if wide { 14. } else { 0. }))
            .role(Role::Navigation)
            .aria_label(tr("ui.talk.map"))
            .child(ticks)
            .children(card),
    )
}

/// A click that shows a turn.
fn goes(
    tab: &Tab,
    seq: u64,
    cx: &mut Context<Shell>,
) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
    let tab = tab.clone();
    cx.listener(move |this: &mut Shell, _: &ClickEvent, _, cx| {
        this.thread.page_mut(&tab).go_to(Jump::Block(seq));
        cx.notify();
    })
}

fn title_of(mark: &Mark) -> SharedString {
    match &mark.title {
        Some(title) => title.clone().into(),
        None => tr("ui.talk.map.order"),
    }
}

fn tick(
    reader: &Reader,
    mark: &Mark,
    current: bool,
    // How many ticks away from the one under the pointer.
    away: Option<usize>,
    pitch: f32,
    wide: bool,
    cx: &mut Context<Shell>,
) -> Stateful<Div> {
    // Under the pointer, the tick grows and its neighbours with it.
    let (length, color) = match away {
        Some(0) => (28., theme::TEXT),
        _ if current => (24., theme::TEXT),
        Some(1) => (20., theme::TEXT_SUBTLE),
        _ => (16., theme::PANE_LINE),
    };
    let length = if wide { length } else { length * 0.65 };
    let (tab, seq) = (reader.tab.clone(), mark.seq);
    focusable(
        div()
            .id(("tick", mark.seq))
            .flex()
            .items_center()
            .justify_center()
            .w_full()
            .h(px(pitch))
            .cursor_pointer()
            .role(Role::Button)
            .aria_label(title_of(mark))
            .on_hover(cx.listener(move |this, on: &bool, _, cx| {
                if *on {
                    this.thread.page_mut(&tab).reading.peek.at = Some(seq);
                    cx.notify();
                }
            }))
            .on_click(goes(reader.tab, mark.seq, cx)),
    )
    .child(dash(length, color))
}

/// One small line of a map.
pub(super) fn dash(length: f32, color: theme::Color) -> Div {
    div().w(px(length)).h(px(3.)).rounded_full().bg(c(color))
}

/// The message of turn `at` with the start of its answer, between its neighbours.
fn card(reader: &Reader, marks: &[Mark], at: usize, cx: &mut Context<Shell>) -> Stateful<Div> {
    let tab = reader.tab.clone();
    let range = model::neighbours(marks.len(), at);
    let rows = range.map(|ix| {
        let mark = &marks[ix];
        let row = focusable(div().id(("mark", mark.seq)))
            .role(Role::Button)
            .aria_label(title_of(mark))
            .flex()
            .flex_none()
            .flex_col()
            .gap_1()
            .px_3()
            .py(px(6.))
            .rounded(theme::radius_small())
            .cursor_pointer()
            .on_click(goes(reader.tab, mark.seq, cx));
        if ix != at {
            let pale = [0.85, 0.65, 0.5][at.abs_diff(ix).clamp(1, 3) - 1];
            return row
                .opacity(pale)
                .hover(|s| s.opacity(1.).bg(c(theme::SURFACE_SOFT)))
                .child(div().min_w_0().truncate().child(title_of(mark)));
        }
        let text = match &mark.text {
            Some(text) => text.clone().into(),
            None => tr("ui.talk.map.no_answer"),
        };
        let title = div()
            .flex_1()
            .min_w_0()
            .line_clamp(2)
            .text_ellipsis()
            .font_weight(FontWeight::SEMIBOLD)
            .child(title_of(mark));
        let time = div()
            .flex_none()
            .text_size(theme::text_meta())
            .text_color(c(theme::TEXT_SUBTLE))
            .child(model::stamp(mark.at, reader.now));
        row.py_2()
            .bg(c(theme::SURFACE_MUTED))
            .child(div().flex().items_start().gap_3().child(title).child(time))
            .child(muted(text).line_clamp(2).text_ellipsis())
    });
    div()
        .id("talk-map-card")
        .occlude()
        .flex()
        .flex_col()
        .w(px(440.))
        .p_2()
        .rounded(theme::radius_menu())
        .border_1()
        .border_color(c(theme::BORDER))
        .bg(c(theme::SURFACE))
        .shadow(theme::shadow_floating())
        .children(rows.collect::<Vec<_>>())
        .on_hover(cx.listener(move |this, on: &bool, _, cx| {
            this.thread.page_mut(&tab).reading.peek.on_card = *on;
            cx.notify();
        }))
}
