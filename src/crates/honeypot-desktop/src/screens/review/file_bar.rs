//! The bar over the code of a review: the file under the eyes, the way to the next one, and "read".
//! It lies on the path of that file, so the path stays in sight while its lines go by.

use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use super::diff_view::DiffView;
use super::guided::FILE_HEAD;
use super::selection::file_row;
use super::verdict_and_files::{files_toggle, layout_toggle};
use crate::app::Shell;
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trf};
use honeypot_ui::theme::{self, c};

actions!(review_files, [NextFile, PreviousFile, FileRead]);

/// N and P go from file to file, L says that one is read. Not while typing.
pub(super) fn key_bindings() -> Vec<KeyBinding> {
    let ctx = Some("Review && !Input");
    vec![
        KeyBinding::new("n", NextFile, ctx),
        KeyBinding::new("p", PreviousFile, ctx),
        KeyBinding::new("l", FileRead, ctx),
    ]
}

pub(super) fn on_keys(root: Stateful<Div>, cx: &mut Context<Shell>) -> Stateful<Div> {
    root.on_action(cx.listener(|this, _: &NextFile, _, cx| step(this, true, cx)))
        .on_action(cx.listener(|this, _: &PreviousFile, _, cx| step(this, false, cx)))
        .on_action(cx.listener(|this, _: &FileRead, _, cx| read(this, cx)))
}

fn step(shell: &mut Shell, next: bool, cx: &mut Context<Shell>) {
    let view = &shell.review.changes;
    view.show_file(beside(view, next));
    cx.notify();
}

/// Going back inside a file goes to its top first.
fn beside(view: &DiffView, next: bool) -> usize {
    let file = view.current_file();
    match next {
        true => file + 1,
        false if view.is_at_top_of_file() => file.saturating_sub(1),
        false => file,
    }
}

/// Marks the file as read and goes to the next one left, or takes the mark back.
fn read(shell: &mut Shell, cx: &mut Context<Shell>) {
    let view = &mut shell.review.changes;
    let file = view.current_file();
    if view.read.toggle(file)
        && let Some(next) = view.read.next_unread(file)
    {
        view.show_file(next);
    }
    cx.notify();
}

/// `files_folded`: the list of the files can be shown, and is not.
pub(super) fn render(
    shell: &Shell,
    files_folded: Option<bool>,
    cx: &mut Context<Shell>,
) -> Option<Stateful<Div>> {
    let view = &shell.review.changes;
    let all = view.shown().diff().files.len();
    if all == 0 {
        return None;
    }
    let file = view.current_file();
    let split = view.is_split();
    let head = file_row(shell, &cx.entity(), file, split);
    let way = |id, name, label, next: bool, ends: bool| {
        icon_button(id, name, tr(label), IconBtnKind::Ghost)
            .when(ends, |button| button.opacity(0.35).cursor_default())
            .on_click(cx.listener(move |shell, _, _, cx| step(shell, next, cx)))
    };
    let first = file == 0 && view.is_at_top_of_file();
    let place = trf(
        "ui.review.file.place",
        &[("n", (file + 1).to_string()), ("total", all.to_string())],
    );
    let ways = (all > 1).then(|| {
        div()
            .flex()
            .flex_none()
            .items_center()
            .child(
                div()
                    .px_2()
                    .whitespace_nowrap()
                    .text_size(theme::text_meta())
                    .text_color(c(theme::TEXT_SUBTLE))
                    .child(place),
            )
            .child(way(
                "review-file-previous",
                AppIcon::ChevronUp,
                "ui.review.file.previous",
                false,
                first,
            ))
            .child(way(
                "review-file-next",
                AppIcon::ChevronDown,
                "ui.review.file.next",
                true,
                file + 1 == all,
            ))
    });
    let is_read = view.read.is_read(file);
    let (mark, tip, color) = match is_read {
        true => (
            AppIcon::CircleCheck,
            "ui.review.file.unread_tip",
            theme::SUCCESS,
        ),
        false => (
            AppIcon::CircleTodo,
            "ui.review.file.read_tip",
            theme::TEXT_SUBTLE,
        ),
    };
    let read_button = with_tooltip(
        focusable(div().id("review-file-read"))
            .role(Role::CheckBox)
            .aria_label(tr("ui.review.file.read"))
            .flex()
            .flex_none()
            .items_center()
            .gap_1()
            .px_2()
            .py_1()
            .rounded(theme::radius_small())
            .cursor_pointer()
            .hover(|s| s.bg(c(theme::SURFACE)))
            .text_size(theme::text_secondary())
            .child(icon_colored(mark, ICON_SMALL, color))
            .child(tr("ui.review.file.read"))
            .on_click(cx.listener(|shell, _, _, cx| read(shell, cx))),
        tr(tip),
    );
    let fold = files_folded.map(|folded| files_toggle(folded, cx));
    let layout = view.may_split().then(|| layout_toggle(split, cx));
    Some(
        div()
            .id("review-file-bar")
            .absolute()
            .top_0()
            .left_0()
            .right_0()
            .h(px(FILE_HEAD))
            .occlude()
            .flex()
            .items_center()
            .gap_1()
            .pr_2()
            .bg(c(theme::SURFACE_MUTED))
            .children(fold.map(|fold| div().flex_none().pl_2().child(fold)))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .font_family(theme::mono())
                    .text_size(theme::text_log())
                    .child(head),
            )
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap_1()
                    .font_family(theme::sans())
                    .children(ways)
                    .child(read_button)
                    .children(layout),
            ),
    )
}
