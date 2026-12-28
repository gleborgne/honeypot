//! The comments on the changes: the lines chosen, or the name of a file, open a small editor
//! under them. They leave with the answer to the review.

use gpui_kit::component::input::{InputEvent, Position, Textarea, TextareaState};
use gpui_kit::*;

use super::ReviewState;
use super::diff_view::Under;
use super::guided;
use super::previous::previous_card;
use crate::app::Shell;
use crate::dictation;
use honeypot_ui::components::*;
use honeypot_ui::i18n::tr;
use honeypot_ui::theme::{self, c};
use honeypot_view::review_comments::{ReviewComment, ReviewComments, place_text};
use honeypot_view::review_places::{Anchor, Changes, Version};

/// A comment stays readable on a wide window.
const WIDEST: f32 = 760.;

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

    /// Whether a comment, written or being written, is about this line on this side.
    pub(super) fn is_about(&self, changes: &Changes, flat: usize, version: Version) -> bool {
        let written = self.list.iter().map(|c| (&c.anchor, &c.code));
        written
            .chain(self.editing.iter().map(|(anchor, code)| (anchor, code)))
            .any(|(anchor, code)| {
                changes.covers(anchor, flat, version) && changes.line_of(anchor, code).is_some()
            })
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
        self.place_notes();
    }

    /// Puts every comment under its line, in the changes on screen.
    pub(super) fn place_notes(&mut self) {
        let changes = self.changes.shown();
        self.comments.list.sort(changes);
        let since = self.changes.shows_since();
        // Their lines are those of the whole run.
        let run = self.guided.shows_run();
        let previous = self.previous.iter().enumerate().filter_map(|(ix, old)| {
            let flat = if since { old.in_since } else { old.in_all };
            let flat = flat.filter(|_| run);
            Some((flat?, Under::Previous(ix)))
        });
        let editing = self.comments.editing.as_ref();
        let written = self.comments.list.iter().filter(|comment| {
            editing.is_none_or(|(anchor, code)| (anchor, code) != (&comment.anchor, &comment.code))
        });
        let written = written.filter_map(|comment| {
            let (anchor, code) = (&comment.anchor, &comment.code);
            let flat = changes.line_of(anchor, code)?;
            Some((flat, Under::Comment(anchor.clone(), code.clone())))
        });
        let editor = editing.and_then(|(anchor, code)| {
            let flat = changes.line_of(anchor, code)?;
            Some((flat, Under::Editor(anchor.clone())))
        });
        let notes: Vec<_> = previous.chain(written).chain(editor).collect();
        self.changes.put_under(notes);
    }

    /// The line being written about left the changes on screen: what is typed joins the others.
    pub(super) fn keep_lost_comment(&mut self, cx: &App) {
        let editing = self.comments.editing.as_ref();
        let shown = self.changes.shown();
        if editing.is_some_and(|(place, code)| shown.line_of(place, code).is_none()) {
            self.keep_comment(cx);
        }
    }

    /// Shows all the changes, or those since the last review.
    pub(super) fn show_since(&mut self, since: bool, cx: &App) {
        self.keep_comment(cx);
        self.changes.show(since);
        self.place_notes();
    }

    /// Goes to a comment, in the changes that have its line. `code`: the one it was written on;
    /// `None`: the line is enough.
    pub(super) fn go_to(&mut self, anchor: &Anchor, code: Option<&str>, split: bool, cx: &App) {
        if self.changes.shown().find(anchor, code).is_none() {
            self.show_since(!self.changes.shows_since(), cx);
        }
        let flat = self.changes.shown().find(anchor, code);
        if let Some(row) = flat.and_then(|flat| self.changes.row_of(flat, split)) {
            self.changes.show_row(row, split);
        }
    }
}

/// Puts a text in a field, the caret after it: what is typed next follows it.
pub(super) fn put_text(
    input: &mut TextareaState,
    text: String,
    window: &mut Window,
    cx: &mut Context<TextareaState>,
) {
    let last = text.rsplit('\n').next().unwrap_or_default();
    let line = text.matches('\n').count() as u32;
    let end = Position::new(line, last.encode_utf16().count() as u32);
    input.set_value(text, window, cx);
    input.set_cursor_position(end, window, cx);
}

/// Opens the editor under a place, with the comment it already has.
pub(super) fn open(
    shell: &mut Shell,
    anchor: Anchor,
    code: String,
    window: &mut Window,
    cx: &mut App,
) {
    let state = &mut shell.review;
    let same = |(place, on): &(Anchor, String)| place == &anchor && on == &code;
    if !state.comments.editing.as_ref().is_some_and(same) {
        state.keep_comment(cx);
        let text = state
            .comments
            .list
            .at(&anchor, &code)
            .map(|c| c.text.clone());
        state.comments.input.update(cx, |input, cx| {
            put_text(input, text.unwrap_or_default(), window, cx)
        });
        let flat = state.changes.shown().line_of(&anchor, &code);
        state.comments.editing = Some((anchor, code));
        state.place_notes();
        if let Some(flat) = flat {
            state.changes.reveal(flat, state.changes.is_split(window));
        }
    }
    let input = state.comments.input.clone();
    input.update(cx, |input, cx| input.focus(window, cx));
}

/// The keyboard goes back to the lines, on the one that was commented.
fn back_to_lines(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let view = &mut shell.review.changes;
    if let Some(selection) = view.selection {
        view.selection = selection.on_columns(view.shown(), selection.has_side());
    }
    view.focus.focus(window, cx);
    cx.notify();
}

fn save(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    shell.review.keep_comment(cx);
    shell.review.message_error = None;
    back_to_lines(shell, window, cx);
}

/// Closes the editor without keeping its text, then forgets the lines chosen. `false` when
/// there was nothing to leave.
pub(super) fn cancel(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) -> bool {
    if shell.review.comments.editing.take().is_some() {
        shell.review.place_notes();
        back_to_lines(shell, window, cx);
        return true;
    }
    if shell.review.changes.selection.take().is_none() {
        return false;
    }
    shell.review.focus.focus(window, cx);
    cx.notify();
    true
}

fn remove(shell: &mut Shell, (anchor, code): &(Anchor, String), cx: &mut Context<Shell>) {
    shell.review.comments.list.remove(anchor, code);
    shell.review.place_notes();
    cx.notify();
}

/// What is written under a line.
pub(super) fn under_row(
    shell: &Shell,
    note: &Under,
    can_change: bool,
    view: &Entity<Shell>,
    cx: &App,
) -> Option<Div> {
    let state = &shell.review;
    Some(match note {
        Under::Previous(ix) => band(previous_card(state.previous.get(*ix)?)),
        Under::Editor(anchor) => editor(anchor, &state.comments.input, view, cx),
        Under::Comment(anchor, code) => {
            comment_card(state.comments.list.at(anchor, code)?, can_change, view)
        }
    })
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

pub(super) fn place_label(anchor: &Anchor) -> Div {
    div()
        .text_size(theme::text_meta())
        .text_color(c(theme::TEXT_SUBTLE))
        .child(place_text(anchor))
}

fn comment_card(comment: &ReviewComment, can_change: bool, view: &Entity<Shell>) -> Div {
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
        let place = place_text(&comment.anchor);
        let (edit, anchor) = (view.clone(), comment.anchor.clone());
        let code = comment.code.clone();
        let gone = (anchor.clone(), code.clone());
        let delete = view.clone();
        content = content
            .child(
                icon_button(
                    format!("review-comment-edit-{place}"),
                    AppIcon::Edit,
                    tr("ui.review.comments.edit"),
                    IconBtnKind::Ghost,
                )
                .on_click(move |_, window, cx| {
                    edit.update(cx, |shell, cx| {
                        shell.review.changes.selection = None;
                        open(shell, anchor.clone(), code.clone(), window, cx);
                        cx.notify();
                    })
                }),
            )
            .child(
                icon_button(
                    format!("review-comment-remove-{place}"),
                    AppIcon::Trash,
                    tr("ui.review.comments.remove"),
                    IconBtnKind::Danger,
                )
                .on_click(move |_, _, cx| delete.update(cx, |shell, cx| remove(shell, &gone, cx))),
            );
    }
    band(content)
}

fn editor(anchor: &Anchor, input: &Entity<TextareaState>, view: &Entity<Shell>, cx: &App) -> Div {
    let area = dictation::beside_in(input, Textarea::new(input), &view.downgrade(), cx);
    let (add, close) = (view.clone(), view.clone());
    band(
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(place_label(anchor))
            .child(area)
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
    let list = &state.comments.list;
    if list.is_empty() && (!can_change || state.changes.all().diff().files.is_empty()) {
        return None;
    }
    let mut section = div()
        .flex()
        .flex_col()
        .gap_2()
        .child(super::heading(tr("ui.review.comments.title")));
    if list.is_empty() {
        return Some(
            section
                .child(muted(tr("ui.review.comments.hint")))
                .child(muted(tr("ui.review.comments.keys"))),
        );
    }
    let views = [Some(state.changes.all()), state.changes.since()];
    for (ix, comment) in list.iter().enumerate() {
        let place = (comment.anchor.clone(), comment.code.clone());
        let is_there = |changes: &Changes| changes.line_of(&place.0, &place.1).is_some();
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
        if views.into_iter().flatten().any(is_there) {
            let (anchor, code) = place.clone();
            text = focusable(text)
                .cursor_pointer()
                .role(Role::Button)
                .aria_label(place_text(&comment.anchor))
                .on_click(cx.listener(move |this, _, window, cx| {
                    let split = match this.review.changes.shown().line_of(&anchor, &code) {
                        Some(_) => split,
                        None => guided::whole(this, split, window),
                    };
                    this.review.go_to(&anchor, Some(&code), split, cx);
                    cx.notify();
                }));
        }
        let mut line = card().p_3().flex_row().gap_2().child(text);
        if can_change {
            line = line.child(
                icon_button(
                    ("review-comment-drop", ix),
                    AppIcon::Trash,
                    tr("ui.review.comments.remove"),
                    IconBtnKind::Danger,
                )
                .on_click(cx.listener(move |this, _, _, cx| remove(this, &place, cx))),
            );
        }
        section = section.child(line);
    }
    Some(section)
}
