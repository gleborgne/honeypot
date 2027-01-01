//! What was changed by hand while the review waits: always said above the answers, and shown again
//! when it changed under the eyes of the human.

use gpui_kit::*;
use honeypot_core::{FileChange, RepoEdits};

use super::answers::{asks_for_corrections, decide};
use crate::app::Shell;
use honeypot_client::*;
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trf};
use honeypot_ui::theme::{self, c};
use honeypot_view::hand_edits::{
    EditRow, change_name, concerned, edit_rows, edits_title, what_happens,
};
use honeypot_view::review_comments::file_name;

/// A long list scrolls, sooner in a low window: the buttons under it stay in sight, and so does
/// the review above.
fn list_height(window: &Window) -> Pixels {
    (window.viewport_size().height * 0.2).clamp(px(96.), px(196.))
}

fn meta() -> Div {
    div()
        .text_size(theme::text_meta())
        .text_color(c(theme::TEXT_SUBTLE))
}

fn count(sign: &str, n: u32, color: theme::Color) -> Option<Div> {
    let text = format!("{sign}{n}");
    (n > 0).then(|| div().flex_none().text_color(c(color)).child(text))
}

fn row(ix: usize, row: EditRow) -> AnyElement {
    match row {
        EditRow::Repo(name) => meta()
            .pt_1()
            .font_weight(FontWeight::SEMIBOLD)
            .child(name)
            .into_any_element(),
        EditRow::Note(text) => meta().child(text).into_any_element(),
        EditRow::Commit(commit) => div()
            .flex()
            .gap_2()
            .text_size(theme::text_secondary())
            .child(
                div()
                    .flex_none()
                    .font_family(theme::mono())
                    .text_size(theme::text_meta())
                    .text_color(c(theme::TEXT_SUBTLE))
                    .pt(px(2.))
                    .child(commit.id),
            )
            .child(div().flex_1().min_w_0().child(commit.title))
            .child(meta().flex_none().pt(px(2.)).child(commit.author))
            .into_any_element(),
        EditRow::File {
            path,
            from,
            change,
            added,
            removed,
        } => {
            let mark = match change {
                FileChange::Added => AppIcon::FileNew,
                FileChange::Modified => AppIcon::FileWrite,
                FileChange::Deleted => AppIcon::Trash,
                FileChange::Renamed => AppIcon::MoveTo,
            };
            let name = file_name(&path).to_owned();
            let folder = path.strip_suffix(name.as_str()).unwrap_or_default();
            let mut place = change_name(change);
            if let Some(from) = &from {
                let was = trf("ui.review.edits.renamed_from", &[("from", from.clone())]);
                place = format!("{place} · {was}");
            } else if !folder.is_empty() {
                place = format!("{place} · {}", folder.trim_end_matches('/'));
            }
            let head = div()
                .flex()
                .items_center()
                .gap_2()
                .text_size(theme::text_secondary())
                .child(div().flex_1().min_w_0().truncate().child(name))
                .children(count("+", added, theme::SUCCESS))
                .children(count("−", removed, theme::DANGER));
            let text = div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .child(head)
                .child(meta().truncate().child(place));
            let line = div()
                .id(("hand-edit", ix))
                .flex()
                .gap_2()
                .child(div().flex_none().pt(px(3.)).child(icon_colored(
                    mark,
                    ICON_SMALL,
                    theme::TEXT_SUBTLE,
                )))
                .child(text);
            let whole = match from {
                Some(from) => {
                    let was = trf("ui.review.edits.renamed_from", &[("from", from)]);
                    vec![path.into(), was]
                }
                None => vec![path.into()],
            };
            with_tooltip_lines(line, whole).into_any_element()
        }
    }
}

/// The files and the commits, one per line.
pub(crate) fn list(edits: &[RepoEdits], window: &Window) -> Stateful<Div> {
    let rows = edit_rows(edits).into_iter().enumerate();
    div()
        .id("hand-edits")
        .flex()
        .flex_col()
        .gap_1p5()
        .max_h(list_height(window))
        .overflow_y_scroll()
        .children(rows.map(|(ix, edit)| row(ix, edit)))
}

/// The number of files and commits, in bold.
pub(crate) fn title(edits: &[RepoEdits]) -> Div {
    div()
        .flex()
        .flex_1()
        .min_w_0()
        .gap_2()
        .child(div().flex_none().pt(px(2.)).child(icon_colored(
            AppIcon::Edit,
            ICON,
            theme::ACCENT_TEXT_ON_SOFT,
        )))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .font_weight(FontWeight::SEMIBOLD)
                .child(edits_title(edits)),
        )
}

/// What becomes of them, one sentence per line.
pub(crate) fn sentences(code: &ReviewCode, corrections: bool) -> Div {
    let lines = what_happens(code, corrections);
    div()
        .flex()
        .flex_col()
        .gap_1()
        .text_size(theme::text_secondary())
        .text_color(c(theme::TEXT_STRONG_MUTED))
        .children(lines.into_iter().map(|line| div().child(line)))
}

/// The soft background of what the human did.
pub(crate) fn frame() -> Div {
    div()
        .flex()
        .flex_col()
        .gap_2()
        .p_3()
        .rounded(theme::radius_small())
        .bg(c(theme::YOUR_TURN_BG))
}

/// Going back to a save takes the edits out of the code.
pub(super) fn set_aside(code: &ReviewCode) -> Option<Div> {
    let sentence = muted(tr("ui.review.edits.rollback"));
    (!code.hand_edits.is_empty()).then(|| frame().child(title(&code.hand_edits)).child(sentence))
}

/// Above the answers, as long as something is changed by hand.
pub(super) fn block(
    shell: &Shell,
    code: &ReviewCode,
    window: &Window,
    cx: &mut Context<Shell>,
) -> Option<Div> {
    let corrections = asks_for_corrections(shell);
    let edits = concerned(code, corrections);
    if edits.is_empty() {
        return None;
    }
    let open = shell.review.edits_shown;
    let (mark, label) = if open {
        (AppIcon::ChevronUp, "ui.review.edits.hide")
    } else {
        (AppIcon::ChevronDown, "ui.review.edits.show")
    };
    let fold = icon_button("hand-edits-fold", mark, tr(label), IconBtnKind::Ghost).on_click(
        cx.listener(|this, _, _, cx| {
            this.review.edits_shown = !this.review.edits_shown;
            cx.notify();
        }),
    );
    Some(
        frame()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(title(edits))
                    .child(fold),
            )
            .children(
                shell
                    .review
                    .look
                    .is_old(code)
                    .then(|| muted(tr("ui.review.fresh.title"))),
            )
            .child(shell.veils.unfolding(
                "hand-edits-unfold",
                theme::YOUR_TURN_BG,
                open.then(|| list(edits, window)),
            ))
            .child(sentences(code, corrections)),
    )
}

/// Whether there is nothing to show of this answer: what was changed has been undone.
fn undone(code: &ReviewCode, corrections: bool) -> bool {
    concerned(code, corrections).is_empty()
}

/// The code changed since the human opened the review: what changed, before the answer leaves.
pub(super) fn fresh_look(
    code: &ReviewCode,
    answer: &Answer,
    bar: Div,
    window: &Window,
    cx: &mut Context<Shell>,
) -> Div {
    let corrections = honeypot_view::hand_edits::asks_corrections(answer);
    let bar = bar
        .child(
            div()
                .font_weight(FontWeight::SEMIBOLD)
                .child(tr("ui.review.fresh.title")),
        )
        .child(muted(tr("ui.review.fresh.body")));
    let bar = if undone(code, corrections) {
        bar.child(muted(tr("ui.review.fresh.undone")))
    } else {
        let edits = concerned(code, corrections);
        let block = frame().child(title(edits)).child(list(edits, window));
        bar.child(block.child(sentences(code, corrections)))
    };
    let (mark, label) = if corrections {
        (AppIcon::Send, "ui.review.fresh.send")
    } else {
        (AppIcon::Check, "ui.review.fresh.approve")
    };
    let answer = answer.clone();
    bar.child(
        div()
            .flex()
            .flex_wrap()
            .gap_2()
            .child(
                button(
                    "review-fresh-look",
                    tr("ui.review.fresh.look"),
                    BtnKind::Primary,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.review.look_again();
                    cx.notify();
                })),
            )
            .child(
                button_with_icon("review-fresh-go", mark, tr(label), BtnKind::Secondary).on_click(
                    cx.listener(move |this, _, window, cx| {
                        this.review.look_again();
                        decide(this, answer.clone(), window, cx);
                    }),
                ),
            ),
    )
}

#[cfg(test)]
mod tests {
    // Not `super::*`: `gpui_kit::*` brings a `test` attribute of its own.
    use super::undone;
    use honeypot_client::ReviewCode;
    use honeypot_core::RepoEdits;

    #[test]
    fn corrections_do_not_call_undone_what_they_put_aside() {
        // Edited before the review opened again, nothing since.
        let code = ReviewCode {
            leaves_code: vec![RepoEdits::default()],
            ..ReviewCode::default()
        };
        assert!(!undone(&code, true));
        assert!(undone(&code, false));
    }
}
