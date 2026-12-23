//! The map of a conversation, on the right of the page: one tick per question. Under the mouse, the
//! questions and the start of their answers; a click goes there.

use gpui_kit::prelude::FluentBuilder as _;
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
const ROOM: f32 = 560.;
/// From this width the ticks stand apart from the text.
const WIDE: f32 = 900.;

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
    let pitch = (room / marks.len() as f32).clamp(5., 22.);
    let ticks = div()
        .flex()
        .flex_col()
        .flex_none()
        .w(px(if wide { 40. } else { 22. }))
        .children(
            marks
                .iter()
                .map(|mark| tick(reader, mark, current == Some(mark.seq), pitch, wide, cx)),
        );
    let tab = reader.tab.clone();
    let open = reader.page().reading.map_open;
    Some(
        div()
            .id("talk-map")
            .absolute()
            .top(px(68.))
            .right(px(if wide { 14. } else { 0. }))
            .flex()
            .items_start()
            .role(Role::Navigation)
            .aria_label(tr("ui.talk.map"))
            .on_hover(cx.listener(move |this, inside: &bool, _, cx| {
                this.thread.page_mut(&tab).reading.map_open = *inside;
                cx.notify();
            }))
            .children(open.then(|| panel(reader, &marks, current, room, cx)))
            .child(ticks),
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
    pitch: f32,
    wide: bool,
    cx: &mut Context<Shell>,
) -> Stateful<Div> {
    let (length, color) = match (current, wide) {
        (true, true) => (24., theme::TEXT),
        (true, false) => (16., theme::TEXT),
        (false, true) => (16., theme::PANE_LINE),
        (false, false) => (10., theme::PANE_LINE),
    };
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
            .on_click(goes(reader.tab, mark.seq, cx)),
    )
    .child(div().w(px(length)).h(px(3.)).rounded_full().bg(c(color)))
}

/// The questions, with the start of their answers.
fn panel(
    reader: &Reader,
    marks: &[Mark],
    current: Option<u64>,
    room: f32,
    cx: &mut Context<Shell>,
) -> Stateful<Div> {
    div()
        .id("talk-map-panel")
        .occlude()
        .flex()
        .flex_col()
        .flex_none()
        .w(px(360.))
        .max_h(px(room))
        .overflow_y_scroll()
        .mt(px(-10.))
        .p_2()
        .rounded(theme::radius_menu())
        .border_1()
        .border_color(c(theme::BORDER))
        .bg(c(theme::SURFACE))
        .shadow(theme::shadow_floating())
        .children(marks.iter().map(|mark| {
            let here = current == Some(mark.seq);
            let text = match &mark.text {
                Some(text) => text.clone().into(),
                None => tr("ui.talk.map.no_answer"),
            };
            div()
                .id(("mark", mark.seq))
                .flex()
                .flex_none()
                .flex_col()
                .gap(px(2.))
                .px(px(10.))
                .py_2()
                .rounded(theme::radius_small())
                .cursor_pointer()
                .when(here, |row| row.bg(c(theme::SURFACE_MUTED)))
                .hover(|s| s.bg(c(theme::SURFACE_MUTED)))
                .on_click(goes(reader.tab, mark.seq, cx))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_3()
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .font_weight(FontWeight::MEDIUM)
                                .child(title_of(mark)),
                        )
                        .child(
                            div()
                                .flex_none()
                                .text_size(theme::text_meta())
                                .text_color(c(theme::TEXT_SUBTLE))
                                .child(model::stamp(mark.at, reader.now)),
                        ),
                )
                .child(muted(text).line_clamp(2).text_ellipsis())
        }))
}
