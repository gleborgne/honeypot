//! Screen 2: read-only diff of ~1000 lines (virtualized, monospace, selectable).

use crate::data::{DiffKind, DiffLine};
use crate::theme::*;
use gpui_kit::base::SelectableText;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::rc::Rc;

const ROW_HEIGHT: f32 = 20.0;

pub struct DiffView {
    lines: Rc<Vec<DiffLine>>,
    scroll: UniformListScrollHandle,
}

impl DiffView {
    pub fn new(lines: Rc<Vec<DiffLine>>) -> Self {
        Self { lines, scroll: UniformListScrollHandle::new() }
    }
}

impl Render for DiffView {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let lines = self.lines.clone();
        let n = lines.len();
        let (added, removed) = lines.iter().fold((0, 0), |(a, r), l| match l.kind {
            DiffKind::Added => (a + 1, r),
            DiffKind::Removed => (a, r + 1),
            _ => (a, r),
        });
        let list = uniform_list("diff-rows", n, move |range, _, _| {
            range
                .filter_map(|ix| lines.get(ix).map(|l| (ix, l)))
                .map(|(ix, l)| {
                    let (bg, fg) = match l.kind {
                        DiffKind::Added => (c(DIFF_ADD_BG), c(DIFF_ADD_FG)),
                        DiffKind::Removed => (c(DIFF_DEL_BG), c(DIFF_DEL_FG)),
                        DiffKind::Hunk => (c(0xF1EFE9), c(MUTED_2)),
                        DiffKind::FileHeader => (c(SURFACE_ALT), c(INK)),
                        DiffKind::Context => (c(SURFACE), c(INK)),
                    };
                    let gutter = |no: Option<u32>| {
                        div()
                            .w(px(44.))
                            .flex_none()
                            .text_right()
                            .pr_2()
                            .text_color(c(0x76726A))
                            .child(no.map(|n| n.to_string()).unwrap_or_default())
                    };
                    div()
                        .h(px(ROW_HEIGHT))
                        .w_full()
                        .flex()
                        .items_center()
                        .bg(bg)
                        .text_color(fg)
                        .when(l.kind == DiffKind::FileHeader, |d| d.font_weight(FontWeight::SEMIBOLD))
                        .child(gutter(l.old_no))
                        .child(gutter(l.new_no))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .child(SelectableText::new(("diff-line", ix), l.text.clone()).document_order(ix as u64)),
                        )
                })
                .collect::<Vec<_>>()
        })
        .track_scroll(&self.scroll)
        .flex_1()
        .font_family(MONO)
        .text_size(px(12.5));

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
                    .child(div().text_size(px(16.)).font_weight(FontWeight::SEMIBOLD).child("Relecture · lecture seule"))
                    .child(div().text_size(px(12.)).text_color(c(SUCCESS)).child(format!("+{added}")))
                    .child(div().text_size(px(12.)).text_color(c(ERROR)).child(format!("−{removed}")))
                    .child(div().text_size(px(12.)).text_color(c(MUTED)).child(format!("{n} lignes"))),
            )
            .child(div().flex_1().min_h_0().flex().flex_col().child(list))
    }
}
