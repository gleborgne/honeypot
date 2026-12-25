//! A line of the code of a request: one number, a sign, the code. The path of a file stands over
//! its lines, a thin band over the lines that were left out.

use gpui_kit::*;

use super::super::diff_view::DiffView;
use super::screen::small_words;
use honeypot_client::{DiffKind, DiffLine};
use honeypot_ui::theme::{self, c};
use honeypot_view::viewmodel::{diff_colors, diff_sign};

const ROW: f32 = 22.;
const FILE: f32 = 36.;

pub(in crate::screens::review) fn slim_line(ix: usize, line: &DiffLine, view: &DiffView) -> Div {
    if line.kind == DiffKind::Hunk {
        return match view.unified_starts.binary_search(&ix) {
            Ok(file) => file_head(file, line, view),
            // The band of the first lines of a file would double its head.
            Err(_) if ix > 0 && view.unified_starts.contains(&(ix - 1)) => div(),
            Err(_) => div().h(px(8.)).w_full().bg(c(theme::SURFACE_SOFT)),
        };
    }
    let (ground, color) = diff_colors(line.kind);
    let number = line.new_no.or(line.old_no);
    div()
        .min_h(px(ROW))
        .line_height(px(ROW))
        .w_full()
        .flex()
        .items_start()
        .whitespace_nowrap()
        .overflow_hidden()
        .bg(c(ground))
        .child(
            div()
                .min_w(px(44.))
                .flex_none()
                .pr(px(10.))
                .text_right()
                .text_color(c(theme::TEXT_SUBTLE))
                .child(number.map(|n| n.to_string()).unwrap_or_default()),
        )
        .child(
            div()
                .w(px(22.))
                .flex_none()
                .text_color(c(color))
                .child(diff_sign(line.kind)),
        )
        .child(
            div()
                .text_color(c(theme::TEXT))
                .child(view.colors.text(ix, &line.text)),
        )
}

fn file_head(file: usize, line: &DiffLine, view: &DiffView) -> Div {
    let files = &view.shown().diff().files;
    // The repository is worth its room only when there are two.
    let several = files.iter().any(|one| one.repo != files[0].repo);
    let name = match files.get(file) {
        Some(file) if !several => file.path.clone(),
        _ => line.text.clone(),
    };
    let head = div()
        .h(px(FILE))
        .w_full()
        .flex()
        .items_center()
        .gap_3()
        .px_5()
        .whitespace_nowrap()
        .overflow_hidden()
        .bg(c(theme::SURFACE_MUTED))
        .child(div().font_weight(FontWeight::SEMIBOLD).child(name));
    let Some(file) = files.get(file) else {
        return head;
    };
    let by_hand = view.by_hand.get(&(file.repo.clone(), file.path.clone()));
    head.child(
        div()
            .text_color(c(theme::SUCCESS))
            .child(format!("+{}", file.added)),
    )
    .child(
        div()
            .text_color(c(theme::DANGER))
            .child(format!("\u{2212}{}", file.removed)),
    )
    .children(by_hand.map(|words| small_words(words.clone()).font_family(theme::sans())))
}
