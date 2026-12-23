//! The diff tab and the drawing of a diff line.

use gpui_kit::*;

use crate::app::Shell;
use crate::code_colors::CodeColors;
use honeypot_client::*;
use honeypot_ui::components::*;
use honeypot_ui::i18n::trf;
use honeypot_ui::layout::{self};
use honeypot_ui::theme::{self, c};
use honeypot_view::viewmodel::{self};

pub(super) fn diff_tab(
    shell: &mut Shell,
    exec: &ExecutionView,
    cx: &mut Context<Shell>,
) -> impl IntoElement {
    let state = &shell.cockpit;
    state.diff_colors.start(cx);
    let count = state.diff_lines.len();
    let view = cx.entity();
    let list = uniform_list("diff-rows", count, move |range, _, cx| {
        let state = &view.read(cx).cockpit;
        let row = |ix| {
            Some(diff_row_element(
                ix,
                state.diff_lines.get(ix)?,
                &state.diff_colors,
            ))
        };
        range.filter_map(row).collect::<Vec<_>>()
    })
    .track_scroll(&state.diff_scroll)
    .flex_1()
    .font_family(theme::MONO)
    .text_size(px(theme::TEXT_LOG));
    let stats = &exec.diff_stats;
    let scroll = state.diff_scroll.clone();
    div()
        .on_scroll(move |_, _, cx| layout::hold_page_scroll(&scroll, cx))
        .flex_1()
        .min_h_0()
        .flex()
        .flex_col()
        .child(div().px_4().py_2().child(muted(trf(
            "ui.diff.stats",
            &[
                ("files", stats.files.to_string()),
                ("added", stats.added.to_string()),
                ("removed", stats.removed.to_string()),
            ],
        ))))
        .child(list)
}

pub fn diff_row_element(ix: usize, line: &DiffLine, colors: &CodeColors) -> Div {
    let (bg, fg) = viewmodel::diff_colors(line.kind);
    let number = |n: Option<u32>| {
        div()
            .w(px(40.))
            .flex_none()
            .text_color(c(theme::PLACEHOLDER))
            .child(n.map(|n| n.to_string()).unwrap_or_default())
    };
    let mut row = div()
        .h(px(theme::ROW_HEIGHT))
        .w_full()
        .px_4()
        .flex()
        .items_center()
        .gap_2()
        .whitespace_nowrap()
        .overflow_hidden()
        .bg(c(bg))
        .text_color(c(fg));
    if line.kind == DiffKind::Hunk {
        return row
            .font_weight(FontWeight::SEMIBOLD)
            .child(line.text.clone());
    }
    row = row
        .child(number(line.old_no))
        .child(number(line.new_no))
        .child(
            div()
                .w(px(12.))
                .flex_none()
                .child(viewmodel::diff_sign(line.kind)),
        )
        .child(
            div()
                .text_color(c(theme::TEXT))
                .child(colors.text(ix, &line.text)),
        );
    row
}
