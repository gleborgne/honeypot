//! Screen 1: live agent log. Virtualized (`uniform_list`), auto-follow, selectable rows.

use crate::data::{LogKind, LogLine, Rng, make_log_line};
use crate::theme::*;
use gpui_kit::base::SelectableText;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::Button;
use gpui_kit::*;
use std::time::Duration;

/// Lines appended per tick; 4 ticks per second wouldn't look smooth, so tick every 50 ms.
const TICK: Duration = Duration::from_millis(50);
const LINES_PER_TICK: usize = 10; // 10 lines / 50 ms = 200 lines/s
const ROW_HEIGHT: f32 = 20.0;

/// Owns the log lines. It lives in an app-level global, independent of any window,
/// so the "agent" keeps producing lines while the window is closed (tray only).
pub struct LogStore {
    pub lines: Vec<LogLine>,
    rng: Rng,
}

impl LogStore {
    pub fn new() -> Self {
        Self { lines: Vec::new(), rng: Rng(7) }
    }

    pub fn push_batch(&mut self, n: usize, cx: &mut Context<Self>) {
        for _ in 0..n {
            let seq = self.lines.len();
            let line = make_log_line(seq, &mut self.rng);
            self.lines.push(line);
        }
        cx.notify();
    }
}

/// Starts the 200 lines/s producer. Returns the task: keep it alive.
pub fn start_producer(store: &Entity<LogStore>, cx: &mut App) -> Task<()> {
    let store = store.clone();
    cx.spawn(async move |cx| {
        loop {
            cx.background_executor().timer(TICK).await;
            store.update(cx, |s, cx| s.push_batch(LINES_PER_TICK, cx));
        }
    })
}

pub struct LogView {
    store: Entity<LogStore>,
    scroll: UniformListScrollHandle,
    follow: bool,
    _sub: Subscription,
}

impl LogView {
    pub fn new(store: Entity<LogStore>, cx: &mut Context<Self>) -> Self {
        let sub = cx.observe(&store, |_, _, cx| cx.notify());
        Self { store, scroll: UniformListScrollHandle::new(), follow: true, _sub: sub }
    }
}

fn kind_color(kind: LogKind) -> Hsla {
    c(match kind {
        LogKind::Lecture => MUTED_2,
        LogKind::Ecriture => WRITE_BLUE,
        LogKind::Commande => INK,
        LogKind::Mcp => MCP_BROWN,
        LogKind::Toi => SUCCESS,
    })
}

impl Render for LogView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let count = self.store.read(cx).lines.len();
        if self.follow {
            self.scroll.scroll_to_bottom();
        }
        let store = self.store.clone();
        let list = uniform_list("log-rows", count, move |range, _, cx| {
            let lines = &store.read(cx).lines;
            range
                .filter_map(|ix| lines.get(ix))
                .map(|line| {
                    let highlights = vec![
                        (line.time_range.clone(), HighlightStyle { color: Some(c(0x76726A)), ..Default::default() }),
                        (line.kind_range.clone(), HighlightStyle { color: Some(kind_color(line.kind)), ..Default::default() }),
                    ];
                    div()
                        .h(px(ROW_HEIGHT))
                        .w_full()
                        .px_4()
                        .flex()
                        .items_center()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .child(SelectableText::new(("log-line", line.seq), line.text.clone()).document_order(line.seq as u64).highlights(highlights))
                })
                .collect::<Vec<_>>()
        })
        .track_scroll(&self.scroll)
        .flex_1()
        .font_family(MONO)
        .text_size(px(12.5))
        .text_color(c(INK));

        // Wheel up = user takes control; wheel down to the very end = resume following.
        let scroll_for_wheel = self.scroll.clone();
        let list_box = div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .on_scroll(cx.listener(move |this, ev: &ScrollEvent, _, cx| {
                let dy = ev.delta.pixel_delta(px(ROW_HEIGHT)).y;
                if dy > px(0.) {
                    this.follow = false;
                } else if scroll_for_wheel.is_scrolled_to_end() == Some(true) {
                    this.follow = true;
                }
                cx.notify();
            }))
            .child(list);

        let follow = self.follow;
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(c(SURFACE))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .px_4()
                    .py_3()
                    .border_b_1()
                    .border_color(c(BORDER))
                    .child(div().text_size(px(16.)).font_weight(FontWeight::SEMIBOLD).child("Suivi de l'agent dev-1"))
                    .child(div().text_size(px(12.)).text_color(c(MUTED)).child(format!("{count} lignes · ~200 lignes/s")))
                    .child(div().flex_1())
                    .child(
                        Button::new("follow")
                            .small()
                            .label(if follow { "Suivi du direct : actif" } else { "Revenir au direct" })
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.follow = true;
                                cx.notify();
                            })),
                    ),
            )
            .child(list_box)
    }
}
