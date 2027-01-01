//! The verdict banner, the list of changed files and the diff layout switch.

use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::app::Shell;
use crate::prefs;
use honeypot_client::*;
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trf};
use honeypot_ui::theme::{self, c};
use honeypot_view::review_comments::file_name;
use honeypot_view::review_places::file_path;

pub(super) fn verdict_banner(verdict: Option<&VerdictView>) -> Div {
    let Some(verdict) = verdict else {
        return card().p_4().child(muted(tr("ui.review.verdict.none")));
    };
    let (key, fg, mark) = match verdict.kind {
        VerdictKind::Approved => (
            "ui.review.verdict.approved",
            theme::SUCCESS,
            AppIcon::CircleCheck,
        ),
        VerdictKind::ChangesRequested => (
            "ui.review.verdict.changes_requested",
            theme::DANGER,
            AppIcon::CircleAlert,
        ),
    };
    let mut points = div().flex().flex_col().gap_1();
    if verdict.points.is_empty() {
        points = points.child(muted(tr("ui.review.verdict.no_points")));
    } else {
        for point in &verdict.points {
            points = points.child(
                div()
                    .flex()
                    .gap_2()
                    .text_size(theme::text_secondary())
                    .child(bullet())
                    .child(div().flex_1().min_w_0().child(point.clone())),
            );
        }
    }
    card()
        .p_4()
        .gap_2()
        .child(
            div()
                .flex()
                .items_start()
                .gap_2()
                .font_family(theme::display())
                .text_size(theme::text_heading())
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(c(fg))
                .child(icon(mark, ICON).flex_none().mt(px(3.)))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(trf(key, &[("agent", verdict.agent.clone())])),
                ),
        )
        .child(super::heading(tr("ui.review.verdict.points")))
        .child(points)
}

/// The changed files with their counts; a click jumps to the file in the diff.
pub(super) fn file_list(shell: &Shell, cx: &mut Context<Shell>) -> Stateful<Div> {
    let changes = &shell.review.changes;
    let current = changes.current_file();
    let mut list = div()
        .id("review-files")
        .flex()
        .flex_col()
        .flex_none()
        .h_full()
        .py_2()
        .border_r_1()
        .border_color(c(theme::BORDER))
        .overflow_y_scroll();
    for (ix, file) in changes.shown().diff().files.iter().enumerate() {
        let here = ix == current;
        let read = changes.read.is_read(ix);
        let name = file_name(&file.path).to_owned();
        let path = file_path(file);
        let count = shell.review.comments.list.in_file(&path);
        let commented = (count > 0).then(|| {
            div()
                .flex()
                .flex_none()
                .items_center()
                .gap_1()
                .text_color(c(theme::LINK))
                .child(icon(AppIcon::Chat, ICON_SMALL))
                .child(count.to_string())
        });
        list = list.child(with_tooltip(
            focusable_inset(div().id(("review-file", ix)))
                .role(Role::Button)
                .aria_label(path.clone())
                .flex()
                .items_center()
                .gap_2()
                .px_3()
                .py_2()
                .cursor_pointer()
                .hover(|s| s.bg(c(theme::SURFACE_MUTED)))
                .when(here, |row| {
                    row.bg(c(theme::SURFACE_MUTED))
                        .font_weight(FontWeight::SEMIBOLD)
                })
                .text_size(theme::text_meta())
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_size(theme::text_secondary())
                        .text_color(c(if read {
                            theme::TEXT_SUBTLE
                        } else {
                            theme::TEXT
                        }))
                        .child(name),
                )
                .children(read.then(|| {
                    div().flex_none().child(icon_colored(
                        AppIcon::Check,
                        ICON_SMALL,
                        theme::SUCCESS,
                    ))
                }))
                .children(commented)
                .child(
                    div()
                        .flex_none()
                        .text_color(c(theme::SUCCESS))
                        .child(format!("+{}", file.added)),
                )
                .child(
                    div()
                        .flex_none()
                        .text_color(c(theme::DANGER))
                        .child(format!("−{}", file.removed)),
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.review.changes.show_file(ix);
                    cx.notify();
                })),
            path.into(),
        ));
    }
    list
}

/// Shows or hides the list of the changed files.
pub(super) fn files_toggle(folded: bool, cx: &mut Context<Shell>) -> Stateful<Div> {
    let (name, label) = match folded {
        true => (AppIcon::PanelShow, "ui.review.files.show"),
        false => (AppIcon::PanelFold, "ui.review.files.hide"),
    };
    icon_button("review-files-fold", name, tr(label), IconBtnKind::Ghost).on_click(cx.listener(
        move |_, _, _, cx| {
            prefs::set_review_files_folded(!folded);
            cx.notify();
        },
    ))
}

/// "Unified" and "Side by side": two icon buttons, the chosen one on a neutral fill.
pub(super) fn layout_toggle(split: bool, cx: &mut Context<Shell>) -> Div {
    let option = |id: &'static str, name: AppIcon, label: SharedString, chosen: bool| {
        let button = icon_button(id, name, label, IconBtnKind::Ghost);
        if chosen {
            button
                .bg(c(theme::SURFACE_MUTED))
                .text_color(c(theme::TEXT))
        } else {
            button
        }
    };
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap_0p5()
        .p_0p5()
        .rounded(theme::radius_small())
        .border_1()
        .border_color(c(theme::BORDER))
        .child(
            option(
                "review-diff-unified",
                AppIcon::DiffUnified,
                tr("ui.review.diff_unified"),
                !split,
            )
            .on_click(cx.listener(|_, _, _, cx| {
                prefs::set_review_unified(true);
                cx.notify();
            })),
        )
        .child(
            option(
                "review-diff-split",
                AppIcon::DiffSplit,
                tr("ui.review.diff_split"),
                split,
            )
            .on_click(cx.listener(|_, _, _, cx| {
                prefs::set_review_unified(false);
                cx.notify();
            })),
        )
}
