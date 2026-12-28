//! What the human said at their last review, next to what answers it.

use gpui_kit::*;

use super::ReviewState;
use super::comments::place_label;
use super::guided;
use crate::app::Shell;
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trf};
use honeypot_ui::theme::{self, c};
use honeypot_view::previous_comments::{PreviousComment, Since, since_text};
use honeypot_view::review_comments::place_text;
use honeypot_view::viewmodel;

/// What became of the lines: an icon and a few words.
fn since_line(comment: &PreviousComment) -> Div {
    let (mark, color) = match comment.since {
        Since::Changed => (AppIcon::CircleCheck, theme::SUCCESS_TEXT),
        Since::Elsewhere | Since::Same => (AppIcon::CircleAlert, theme::ACCENT_TEXT_ON_SOFT),
        Since::Gone | Since::Unknown => (AppIcon::Info, theme::TEXT_SUBTLE),
    };
    div()
        .flex()
        .gap_1()
        .text_size(theme::text_meta())
        .text_color(c(color))
        .child(div().flex_none().pt(px(1.)).child(icon(mark, ICON_SMALL)))
        .child(div().flex_1().min_w_0().child(since_text(comment)))
}

fn words(comment: &PreviousComment) -> Div {
    div()
        .flex()
        .flex_col()
        .gap_1()
        .child(place_label(&comment.anchor))
}

/// The comment under its line: quieter than the ones of this review.
pub(super) fn previous_card(comment: &PreviousComment) -> Div {
    div()
        .flex()
        .gap_2()
        .child(div().flex_none().pt(px(1.)).child(icon_colored(
            AppIcon::Waiting,
            ICON_SMALL,
            theme::TEXT_SUBTLE,
        )))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    div()
                        .text_size(theme::text_meta())
                        .text_color(c(theme::TEXT_SUBTLE))
                        .child(trf(
                            "ui.review.previous.on",
                            &[("place", place_text(&comment.anchor))],
                        )),
                )
                .child(
                    div()
                        .text_color(c(theme::TEXT_STRONG_MUTED))
                        .child(comment.text.clone()),
                )
                .child(since_line(comment)),
        )
}

/// The message and the comments of the last review, in the left column. A click goes to the line.
pub(super) fn previous_list(
    state: &ReviewState,
    split: bool,
    cx: &mut Context<Shell>,
) -> Option<Div> {
    let last = state.review.as_ref()?.code.last_review.as_ref()?;
    if last.message.is_none() && last.comments.is_empty() {
        return None;
    }
    let now = jiff::Timestamp::now();
    let when = viewmodel::format_age_seconds(viewmodel::seconds_since(last.at, now));
    let mut section = div().flex().flex_col().gap_2().child(super::heading(trf(
        "ui.review.previous.title",
        &[("when", when)],
    )));
    if let Some(message) = &last.message {
        section = section.child(
            card()
                .p_3()
                .gap_1()
                .bg(c(theme::SURFACE_SOFT))
                .child(
                    div()
                        .text_size(theme::text_meta())
                        .text_color(c(theme::TEXT_SUBTLE))
                        .child(tr("ui.review.previous.yours")),
                )
                .child(
                    div()
                        .text_size(theme::text_secondary())
                        .child(message.clone()),
                ),
        );
    }
    for (ix, comment) in state.previous.iter().enumerate() {
        let mut row = card()
            .id(("review-previous", ix))
            .p_3()
            .gap_1()
            .bg(c(theme::SURFACE_SOFT))
            .child(words(comment))
            .child(
                div()
                    .text_size(theme::text_secondary())
                    .line_clamp(3)
                    .child(comment.text.clone()),
            )
            .child(since_line(comment));
        if comment.in_all.is_some() || comment.in_since.is_some() {
            row = focusable(row)
                .cursor_pointer()
                .role(Role::Button)
                .aria_label(place_text(&comment.anchor))
                .on_click(cx.listener(move |this, _, window, cx| {
                    let split = guided::whole(this, split, window);
                    this.review.go_to_previous(ix, split, cx);
                    cx.notify();
                }));
        }
        section = section.child(row);
    }
    Some(section)
}

impl ReviewState {
    /// Goes to the line of a comment of the last review, in the changes that have it.
    fn go_to_previous(&mut self, ix: usize, split: bool, cx: &App) {
        let Some((in_all, in_since)) = self.previous.get(ix).map(|c| (c.in_all, c.in_since)) else {
            return;
        };
        let here = |since: bool| if since { in_since } else { in_all };
        if here(self.changes.shows_since()).is_none() {
            self.show_since(!self.changes.shows_since(), cx);
        }
        let flat = here(self.changes.shows_since());
        if let Some(row) = flat.and_then(|flat| self.changes.row_of(flat, split)) {
            self.changes.show_row(row, split);
        }
    }
}
