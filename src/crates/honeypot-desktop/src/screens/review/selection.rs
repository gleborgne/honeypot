//! Choosing lines of the changes, with the mouse (click, drag, Shift+click) or the keyboard, and
//! the rows that show it.

use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use honeypot_core::PointPlace;

use super::answers::pending_request;
use super::comments::{open, under_row};
use super::diff_view::DiffView;
use super::guided::slim_line;
use crate::app::Shell;
use crate::screens::diff_split::{SplitCell, SplitRow, pair_element};
use honeypot_ui::components::*;
use honeypot_ui::i18n::tr;
use honeypot_ui::theme::{self, c};
use honeypot_view::review_comments::comment_action;
use honeypot_view::review_places::{Anchor, Changes, Version};
use honeypot_view::review_selection::{Move, Selection};

/// The icon fits in the margin of a line: it hides neither the number nor the code.
const MARGIN_ICON: f32 = 11.;
/// The bar in front of the lines a comment is about.
const COMMENT_BAR: f32 = 3.;
const KEY_CONTEXT: &str = "ReviewDiff";

actions!(
    review_diff,
    [
        ToChanges,
        LineUp,
        LineDown,
        MoreUp,
        MoreDown,
        OldSide,
        NewSide,
        CommentLines
    ]
);

/// C goes to the changes. There, the arrows choose a line, Shift takes several, Enter comments.
pub(super) fn key_bindings() -> Vec<KeyBinding> {
    let diff = Some("ReviewDiff && !Input");
    vec![
        KeyBinding::new("c", ToChanges, Some("Review && !Input")),
        KeyBinding::new("up", LineUp, diff),
        KeyBinding::new("down", LineDown, diff),
        KeyBinding::new("shift-up", MoreUp, diff),
        KeyBinding::new("shift-down", MoreDown, diff),
        KeyBinding::new("left", OldSide, diff),
        KeyBinding::new("right", NewSide, diff),
        KeyBinding::new("enter", CommentLines, diff),
    ]
}

/// Keeps the selection when the window or the human changes the number of columns.
pub(super) fn fit_columns(view: &mut DiffView, split: bool) {
    if let Some(selection) = view.selection
        && selection.has_side() != split
    {
        view.selection = selection.on_columns(view.shown(), split);
    }
}

fn can_comment(shell: &Shell) -> bool {
    let review = shell.review.review.as_ref();
    review.is_some_and(|review| pending_request(shell, &review.task).is_some())
}

/// The first line in view, for the keyboard.
fn begin(shell: &Shell, split: bool) -> Option<Selection> {
    let view = &shell.review.changes;
    let side = split.then_some(Version::New);
    Selection::first(view.shown(), view.first_in_view(split), side)
}

/// The lines picked in the changes, as the place of a point.
pub fn selected_place(shell: &Shell) -> Option<PointPlace> {
    let view = &shell.review.changes;
    let (anchor, code) = view.selection.as_ref()?.anchor(view.shown())?;
    let revision = shell.review.review.as_ref()?.code.revision.clone();
    view.shown().point_place(&anchor, code, revision)
}

/// C: the keyboard goes to the changes.
pub(super) fn to_changes(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    if !can_comment(shell) {
        return;
    }
    if shell.review.changes.selection.is_none() {
        shell.review.changes.selection = begin(shell, shell.review.changes.is_split());
    }
    shell.review.changes.focus.focus(window, cx);
    cx.notify();
}

fn on_key(
    shell: &mut Shell,
    cx: &mut Context<Shell>,
    change: impl FnOnce(&mut Selection, &Changes),
) {
    if !can_comment(shell) {
        return;
    }
    let split = shell.review.changes.is_split();
    let selection = match shell.review.changes.selection {
        Some(mut selection) => {
            change(&mut selection, shell.review.changes.shown());
            Some(selection)
        }
        // The first press shows where the keyboard is.
        None => begin(shell, split),
    };
    let view = &mut shell.review.changes;
    view.selection = selection;
    if let Some(selection) = selection {
        view.reveal(selection.cursor(), split);
    }
    cx.notify();
}

/// Opens the comment of the lines selected.
fn comment(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let view = &shell.review.changes;
    let place = view.selection.and_then(|s| s.anchor(view.shown()));
    if let Some((anchor, code)) = place {
        open(shell, anchor, code, window, cx);
        cx.notify();
    }
}

/// The lines, with what the mouse and the keyboard do on them.
pub(super) fn surface(view: &DiffView, rows: List, cx: &mut Context<Shell>) -> Stateful<Div> {
    /// The mouse button is up: several lines taken open their comment. One line is a click.
    fn dropped(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
        let view = &mut shell.review.changes;
        if std::mem::take(&mut view.dragging) && view.selection.is_some_and(|s| s.is_several()) {
            comment(shell, window, cx);
        }
    }
    div()
        .id("review-diff")
        .flex_1()
        .min_w_0()
        .h_full()
        .key_context(KEY_CONTEXT)
        .track_focus(&view.focus)
        .tab_index(0)
        .role(Role::List)
        .aria_label(tr("ui.review.changes_list"))
        .on_action(cx.listener(|this, _: &LineUp, _, cx| {
            on_key(this, cx, |s, all| s.step(all, Move::Up, false))
        }))
        .on_action(cx.listener(|this, _: &LineDown, _, cx| {
            on_key(this, cx, |s, all| s.step(all, Move::Down, false))
        }))
        .on_action(cx.listener(|this, _: &MoreUp, _, cx| {
            on_key(this, cx, |s, all| s.step(all, Move::Up, true))
        }))
        .on_action(cx.listener(|this, _: &MoreDown, _, cx| {
            on_key(this, cx, |s, all| s.step(all, Move::Down, true))
        }))
        .on_action(cx.listener(|this, _: &OldSide, _, cx| {
            on_key(this, cx, |s, all| s.cross(all, Version::Old))
        }))
        .on_action(cx.listener(|this, _: &NewSide, _, cx| {
            on_key(this, cx, |s, all| s.cross(all, Version::New))
        }))
        .on_action(cx.listener(|this, _: &CommentLines, window, cx| {
            // Enter on a button or on the name of a file presses it.
            if this.review.changes.focus.is_focused(window) && can_comment(this) {
                comment(this, window, cx);
            } else {
                cx.propagate();
            }
        }))
        .on_mouse_up(
            MouseButton::Left,
            cx.listener(|this, _, window, cx| dropped(this, window, cx)),
        )
        .on_mouse_up_out(
            MouseButton::Left,
            cx.listener(|this, _, window, cx| dropped(this, window, cx)),
        )
        .child(rows)
}

/// How a line is drawn beside its code.
#[derive(Clone, Copy)]
struct Marks {
    selected: bool,
    commented: bool,
}

/// A line that the mouse chooses, when the review can be answered. `newer`: in two columns, on the
/// side of the new file.
fn placed(
    shell: &Shell,
    view: &Entity<Shell>,
    split: bool,
    flat: usize,
    newer: bool,
    line: Div,
) -> AnyElement {
    let state = &shell.review.changes;
    let version = if newer { Version::New } else { Version::Old };
    let side = split.then_some(version);
    let shown = state.shown();
    let anchor = Selection::at(shown, flat, side).and_then(|s| s.anchor(shown));
    let Some((anchor, _)) = anchor.filter(|_| can_comment(shell)) else {
        return line.into_any_element();
    };
    let versions: &[Version] = match side {
        Some(Version::Old) => &[Version::Old],
        Some(Version::New) => &[Version::New],
        None => &[Version::Old, Version::New],
    };
    let marks = Marks {
        selected: versions.iter().any(|version| {
            let covers = |s: &Selection| s.covers(shown, flat, *version);
            state.selection.as_ref().is_some_and(covers)
        }),
        commented: versions
            .iter()
            .any(|version| shell.review.comments.is_about(shown, flat, *version)),
    };
    line_element(flat, side, anchor, line, marks, state.one_column, view)
}

/// A line over the width of the code: in one column, the path of a file, a band between two parts.
fn whole_row(shell: &Shell, view: &Entity<Shell>, flat: usize, split: bool) -> AnyElement {
    let state = &shell.review.changes;
    let Some(line) = state.lines.get(flat) else {
        return Empty.into_any_element();
    };
    let line = slim_line(flat, line, state);
    placed(shell, view, split, flat, split, line)
}

/// The path of a file, as in its row.
pub(super) fn file_row(
    shell: &Shell,
    view: &Entity<Shell>,
    file: usize,
    split: bool,
) -> AnyElement {
    match shell.review.changes.unified_starts.get(file) {
        Some(flat) => whole_row(shell, view, *flat, split),
        None => Empty.into_any_element(),
    }
}

/// One row of the changes, with the comments and the editor of its lines under it.
pub(super) fn diff_row(view: &Entity<Shell>, ix: usize, split: bool, cx: &App) -> AnyElement {
    let shell = view.read(cx);
    let state = &shell.review.changes;
    let mut flats = Vec::new();
    let line = if split {
        match state.split_rows.get(ix) {
            None => return Empty.into_any_element(),
            Some(SplitRow::Header(flat)) => {
                flats.push(*flat);
                whole_row(shell, view, *flat, true)
            }
            Some(SplitRow::Pair { old, new }) => {
                flats.extend([old, new].into_iter().flatten().map(|cell| cell.flat));
                flats.dedup();
                let text = |cell: &SplitCell| state.code_text(cell.flat, cell.kind, &cell.text);
                let place = |flat, newer, line| placed(shell, view, true, flat, newer, line);
                pair_element(old.as_ref(), new.as_ref(), &text, &place).into_any_element()
            }
        }
    } else {
        flats.push(ix);
        whole_row(shell, view, ix, false)
    };
    let can_comment = can_comment(shell);
    let mut row = div().w_full().flex().flex_col().child(line);
    for flat in flats {
        for note in state.under(flat) {
            row = row.children(under_row(shell, note, can_comment, view, cx));
        }
    }
    row.into_any_element()
}

/// A line, or the path of a file, that can be chosen.
fn line_element(
    flat: usize,
    side: Option<Version>,
    anchor: Anchor,
    line: Div,
    marks: Marks,
    slim: bool,
    view: &Entity<Shell>,
) -> AnyElement {
    let id = flat * 2 + usize::from(side == Some(Version::New));
    let label = comment_action(&anchor);
    let group = SharedString::from(format!("review-line-{id}"));
    let line = line
        .id(("review-line", id))
        .group(group.clone())
        .relative()
        .cursor_pointer()
        .role(Role::Button)
        .aria_label(label.clone())
        .when(marks.selected, |line| line.bg(c(theme::BUBBLE_YOU)));
    let mark = |size| icon_colored(AppIcon::Chat, size, theme::LINK);
    let line = if anchor.lines.is_none() {
        // The icon always shows beside the whole diff: it says that it can be commented.
        let sign = div().flex_none().ml_2().child(mark(ICON_SMALL));
        let line = line.child(match slim {
            true => sign.invisible().group_hover(group, |s| s.visible()),
            false => sign,
        });
        focusable(with_tooltip(line, label.into()))
    } else {
        let margin = div().absolute().left_0().top_0().h_full();
        line.when(marks.commented, |line| {
            let bar = margin.w(px(COMMENT_BAR)).bg(c(theme::ACCENT));
            line.child(bar)
        })
        .child(
            div()
                .absolute()
                .left(px(COMMENT_BAR))
                .top_0()
                .h_full()
                .flex()
                .items_center()
                .invisible()
                .group_hover(group, |s| s.visible())
                .child(mark(MARGIN_ICON)),
        )
    };
    let (press, drag, click) = (view.clone(), view.clone(), view.clone());
    line.on_mouse_down(MouseButton::Left, move |event, _, cx| {
        let shift = event.modifiers.shift;
        press.update(cx, |shell, cx| {
            let view = &mut shell.review.changes;
            let taken = view.selection.filter(|_| shift);
            view.selection = match taken {
                Some(mut selection) => {
                    selection.extend_to(view.shown(), flat);
                    Some(selection)
                }
                None => Selection::at(view.shown(), flat, side),
            };
            view.dragging = true;
            cx.notify();
        })
    })
    .on_mouse_move(move |event, _, cx| {
        if !event.dragging() {
            return;
        }
        drag.update(cx, |shell, cx| {
            let view = &mut shell.review.changes;
            let Some(mut selection) = view.selection.filter(|_| view.dragging) else {
                return;
            };
            selection.extend_to(view.shown(), flat);
            if view.selection != Some(selection) {
                view.selection = Some(selection);
                cx.notify();
            }
        })
    })
    .on_click(move |_, window, cx| {
        click.update(cx, |shell, cx| {
            let view = &mut shell.review.changes;
            view.dragging = false;
            // Pressed with the keyboard or a screen reader: no button went down on the line.
            if view.selection.is_none_or(|s| s.cursor() != flat) {
                view.selection = Selection::at(view.shown(), flat, side);
            }
            comment(shell, window, cx);
        })
    })
    .into_any_element()
}
