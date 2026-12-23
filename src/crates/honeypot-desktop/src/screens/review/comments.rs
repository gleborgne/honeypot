//! The comments on the changes: a click on a line or on the name of a file opens a small editor
//! under it. They leave with the answer to the review.

use gpui_kit::component::input::{InputEvent, Textarea, TextareaState};
use gpui_kit::*;

use super::ReviewState;
use super::answers::pending_request;
use crate::app::Shell;
use crate::screens::cockpit::diff_row_element;
use crate::screens::diff_split::{SplitRow, split_row_element};
use honeypot_ui::components::*;
use honeypot_ui::i18n::tr;
use honeypot_ui::theme::{self, c};
use honeypot_view::review_comments::{
    Anchor, ReviewComment, ReviewComments, anchor_at, comment_action, flat_line, place_text,
};

/// A comment stays readable on a wide window.
const WIDEST: f32 = 760.;
/// The icon fits in the margin of a line: it hides neither the number nor the code.
const MARGIN_ICON: f32 = 11.;

pub(super) struct CommentState {
    pub(super) list: ReviewComments,
    /// The place being written about, with its code.
    editing: Option<(Anchor, String)>,
    input: Entity<TextareaState>,
}

impl CommentState {
    pub(super) fn new(window: &mut Window, cx: &mut Context<Shell>) -> Self {
        let input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(2, 8)
                .submit_on_enter(true)
                .placeholder(tr("ui.review.comments.placeholder"))
        });
        cx.subscribe_in(
            &input,
            window,
            |shell: &mut Shell, _, event: &InputEvent, window, cx| {
                if let InputEvent::PressEnter { shift: false, .. } = event {
                    save(shell, window, cx);
                }
            },
        )
        .detach();
        Self {
            list: ReviewComments::default(),
            editing: None,
            input,
        }
    }

    /// Forgets the comments, and the one being written.
    pub(super) fn clear(&mut self) {
        self.list = ReviewComments::default();
        self.editing = None;
    }
}

impl ReviewState {
    /// Keeps the comment being written: nothing typed is lost by going elsewhere.
    pub(super) fn keep_comment(&mut self, cx: &App) {
        let Some((anchor, code)) = self.comments.editing.take() else {
            return;
        };
        let text = self.comments.input.read(cx).value().to_string();
        self.comments.list.set(anchor, code, &text);
        if let Some(review) = &self.review {
            self.comments.list.sort(&review.diff);
        }
        self.measure_again();
    }

    /// The height of some rows changed, maybe out of sight.
    pub(super) fn measure_again(&self) {
        for rows in [&self.diff_scroll, &self.split_scroll] {
            rows.remeasure_items(0..rows.item_count());
        }
    }

    /// The row on screen of a line of the flat diff.
    fn row_of(&self, flat: usize, split: bool) -> Option<usize> {
        if !split {
            return Some(flat);
        }
        if let Ok(file) = self.unified_starts.binary_search(&flat) {
            return self.split_starts.get(file).copied();
        }
        self.split_rows.iter().position(|row| match row {
            SplitRow::Header(_) => false,
            SplitRow::Pair { old, new } => [old, new].into_iter().flatten().any(|c| c.flat == flat),
        })
    }
}

/// Opens the editor under a place, with the comment it already has.
fn open(shell: &mut Shell, anchor: Anchor, code: String, window: &mut Window, cx: &mut App) {
    let state = &mut shell.review;
    let same = |(place, _): &(Anchor, String)| place == &anchor;
    if !state.comments.editing.as_ref().is_some_and(same) {
        state.keep_comment(cx);
        let text = state.comments.list.at(&anchor).map(|c| c.text.clone());
        state.comments.input.update(cx, |input, cx| {
            input.set_value(text.unwrap_or_default(), window, cx)
        });
        state.comments.editing = Some((anchor, code));
        state.measure_again();
    }
    let input = state.comments.input.clone();
    input.update(cx, |input, cx| input.focus(window, cx));
}

fn save(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    shell.review.keep_comment(cx);
    shell.review.message_error = None;
    shell.review.focus.focus(window, cx);
    cx.notify();
}

/// Closes the editor without keeping its text. `false` when it was not open.
pub(super) fn cancel(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) -> bool {
    if shell.review.comments.editing.take().is_none() {
        return false;
    }
    shell.review.measure_again();
    shell.review.focus.focus(window, cx);
    cx.notify();
    true
}

fn remove(shell: &mut Shell, anchor: &Anchor, cx: &mut Context<Shell>) {
    shell.review.comments.list.remove(anchor);
    shell.review.measure_again();
    cx.notify();
}

/// One row of the changes, with the comments and the editor of its lines under it.
pub(super) fn diff_row(view: &Entity<Shell>, ix: usize, split: bool, cx: &App) -> AnyElement {
    let shell = view.read(cx);
    let state = &shell.review;
    let Some(review) = &state.review else {
        return Empty.into_any_element();
    };
    let can_comment = pending_request(shell, &review.task).is_some();
    let place = |flat: usize, newer: bool, line: Div| match anchor_at(&review.diff, flat)
        .filter(|_| can_comment)
    {
        Some((anchor, code)) => {
            commentable(flat * 2 + usize::from(newer), anchor, code, line, view)
        }
        None => line.into_any_element(),
    };
    let mut flats = Vec::new();
    let line = if split {
        let Some(row) = state.split_rows.get(ix) else {
            return Empty.into_any_element();
        };
        let line = split_row_element(row, &state.diff_colors, &place);
        match row {
            SplitRow::Header(_) => match state.split_starts.binary_search(&ix) {
                Ok(file) => {
                    let flat = state.unified_starts[file];
                    flats.push(flat);
                    place(flat, false, line)
                }
                Err(_) => line.into_any_element(),
            },
            SplitRow::Pair { old, new } => {
                flats.extend([old, new].into_iter().flatten().map(|cell| cell.flat));
                flats.dedup();
                line.into_any_element()
            }
        }
    } else {
        let Some(line) = state.diff_lines.get(ix) else {
            return Empty.into_any_element();
        };
        flats.push(ix);
        place(ix, false, diff_row_element(ix, line, &state.diff_colors))
    };
    let mut row = div().w_full().flex().flex_col().child(line);
    let comments = &state.comments;
    if comments.list.is_empty() && comments.editing.is_none() {
        return row.into_any_element();
    }
    for flat in flats {
        let Some((anchor, code)) = anchor_at(&review.diff, flat) else {
            continue;
        };
        if comments.editing.as_ref().is_some_and(|e| e.0 == anchor) {
            row = row.child(editor(&anchor, &comments.input, view));
        } else if let Some(comment) = comments.list.at(&anchor) {
            row = row.child(comment_card(flat, comment, code, can_comment, view));
        }
    }
    row.into_any_element()
}

/// A line, or the path of a file, that opens the editor.
fn commentable(
    id: usize,
    anchor: Anchor,
    code: String,
    line: Div,
    view: &Entity<Shell>,
) -> AnyElement {
    let label = comment_action(&anchor);
    let group = SharedString::from(format!("review-line-{id}"));
    let line = line
        .id(("review-line", id))
        .group(group.clone())
        .relative()
        .cursor_pointer()
        .role(Role::Button)
        .aria_label(label.clone());
    let mark = |size| icon_colored(AppIcon::Chat, size, theme::LINK);
    let line = if anchor.line.is_none() {
        // The icon always shows here: it says that the changes can be commented.
        let line = line.child(div().flex_none().ml_2().child(mark(ICON_SMALL)));
        focusable(with_tooltip(line, label.into()))
    } else {
        line.child(
            div()
                .absolute()
                .left(px(1.))
                .top_0()
                .h_full()
                .flex()
                .items_center()
                .invisible()
                .group_hover(group, |s| s.visible())
                .child(mark(MARGIN_ICON)),
        )
    };
    let view = view.clone();
    line.on_click(move |_, window, cx| {
        view.update(cx, |shell, cx| {
            open(shell, anchor.clone(), code.clone(), window, cx);
            cx.notify();
        })
    })
    .into_any_element()
}

/// The band under a line: the interface font, not the one of the code.
fn band(content: Div) -> Div {
    div()
        .w_full()
        .px_4()
        .py_2()
        .bg(c(theme::SURFACE_SOFT))
        .border_y_1()
        .border_color(c(theme::BORDER))
        .font_family(theme::sans())
        .text_size(theme::text_secondary())
        .text_color(c(theme::TEXT))
        .child(content.w_full().max_w(px(WIDEST)))
}

fn place_label(anchor: &Anchor) -> Div {
    div()
        .text_size(theme::text_meta())
        .text_color(c(theme::TEXT_SUBTLE))
        .child(place_text(anchor))
}

fn comment_card(
    flat: usize,
    comment: &ReviewComment,
    code: String,
    can_change: bool,
    view: &Entity<Shell>,
) -> Div {
    let mut content = card().p_3().flex_row().gap_2().child(
        div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap_1()
            .child(place_label(&comment.anchor))
            .child(comment.text.clone()),
    );
    if can_change {
        let (edit, anchor) = (view.clone(), comment.anchor.clone());
        let (delete, gone) = (view.clone(), comment.anchor.clone());
        content = content
            .child(
                icon_button(
                    ("review-comment-edit", flat),
                    AppIcon::Edit,
                    tr("ui.review.comments.edit"),
                    IconBtnKind::Ghost,
                )
                .on_click(move |_, window, cx| {
                    edit.update(cx, |shell, cx| {
                        open(shell, anchor.clone(), code.clone(), window, cx);
                        cx.notify();
                    })
                }),
            )
            .child(
                icon_button(
                    ("review-comment-remove", flat),
                    AppIcon::Trash,
                    tr("ui.review.comments.remove"),
                    IconBtnKind::Danger,
                )
                .on_click(move |_, _, cx| delete.update(cx, |shell, cx| remove(shell, &gone, cx))),
            );
    }
    band(content)
}

fn editor(anchor: &Anchor, input: &Entity<TextareaState>, view: &Entity<Shell>) -> Div {
    let (add, close) = (view.clone(), view.clone());
    band(
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(place_label(anchor))
            .child(Textarea::new(input))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_2()
                    .child(
                        button(
                            "review-comment-save",
                            tr("ui.review.comments.save"),
                            BtnKind::Primary,
                        )
                        .on_click(move |_, window, cx| {
                            add.update(cx, |shell, cx| save(shell, window, cx))
                        }),
                    )
                    .child(
                        button(
                            "review-comment-cancel",
                            tr("ui.review.comments.cancel"),
                            BtnKind::Ghost,
                        )
                        .on_click(move |_, window, cx| {
                            close.update(cx, |shell, cx| {
                                cancel(shell, window, cx);
                            })
                        }),
                    ),
            ),
    )
}

/// The comments in the left column: a click goes to the line. Without any, how to write one.
pub(super) fn comment_list(
    state: &ReviewState,
    can_change: bool,
    split: bool,
    cx: &mut Context<Shell>,
) -> Option<Div> {
    let review = state.review.as_ref()?;
    let list = &state.comments.list;
    if list.is_empty() && (!can_change || review.diff.files.is_empty()) {
        return None;
    }
    let mut section = div()
        .flex()
        .flex_col()
        .gap_2()
        .child(section_label(tr("ui.review.comments.title")));
    if list.is_empty() {
        return Some(section.child(muted(tr("ui.review.comments.hint"))));
    }
    for (ix, comment) in list.iter().enumerate() {
        let row = flat_line(&review.diff, &comment.anchor).and_then(|f| state.row_of(f, split));
        let mut text = div()
            .id(("review-comment", ix))
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap_1()
            .child(place_label(&comment.anchor))
            .child(
                div()
                    .text_size(theme::text_secondary())
                    .line_clamp(3)
                    .child(comment.text.clone()),
            );
        if let Some(row) = row {
            text = focusable(text)
                .cursor_pointer()
                .role(Role::Button)
                .aria_label(place_text(&comment.anchor))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.review.show_row(row, split);
                    cx.notify();
                }));
        }
        let mut line = card().p_3().flex_row().gap_2().child(text);
        if can_change {
            let anchor = comment.anchor.clone();
            line = line.child(
                icon_button(
                    ("review-comment-drop", ix),
                    AppIcon::Trash,
                    tr("ui.review.comments.remove"),
                    IconBtnKind::Danger,
                )
                .on_click(cx.listener(move |this, _, _, cx| remove(this, &anchor, cx))),
            );
        }
        section = section.child(line);
    }
    Some(section)
}
