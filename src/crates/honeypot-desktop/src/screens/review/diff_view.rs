//! The right side of the review: the changes, all of them or those since the last review, in one
//! column or two.

use std::collections::HashMap;
use std::ops::Range;

use gpui_kit::*;

use super::file_bar;
use super::guided::FILE_HEAD;
use super::selection::{self, diff_row};
use super::verdict_and_files::file_list;
use crate::app::Shell;
use crate::code_colors::CodeColors;
use crate::prefs;
use crate::screens::diff_split::{self, SplitRow};
use crate::screens::side_edge;
use honeypot_client::*;
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trf};
use honeypot_ui::theme::{self, c};
use honeypot_ui::view_switch::segmented;
use honeypot_view::review_files::{ReadFiles, file_of_row};
use honeypot_view::review_places::{Anchor, Changes};
use honeypot_view::review_selection::Selection;
use honeypot_view::thread::{Side, fit_files};
use honeypot_view::viewmodel;

/// What is written under a line of the changes.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Under {
    /// A comment of the last review, by its place in the list.
    Previous(usize),
    /// Its lines, with their code.
    Comment(Anchor, String),
    /// The comment being written.
    Editor(Anchor),
}

/// Where the human is in the code, in one column and in two.
#[derive(Debug, Clone, Copy)]
pub(super) struct ReadPlace([ListOffset; 2]);

pub(super) struct DiffView {
    all: Changes,
    /// The changes since the last review, when its code is still known.
    since: Option<Changes>,
    show_since: bool,
    pub(super) lines: Vec<DiffLine>,
    /// The colours of `lines`, also for the side by side view.
    pub(super) colors: CodeColors,
    list: ListState,
    /// The same diff, side by side (wide windows).
    pub(super) split_rows: Vec<SplitRow>,
    split_list: ListState,
    /// First line of each file in `lines`, then in `split_rows` (file list jumps).
    pub(super) unified_starts: Vec<usize>,
    pub(super) split_starts: Vec<usize>,
    /// The words that changed inside a line, by flat line.
    changed: HashMap<usize, Range<usize>>,
    /// The files the human marked as read.
    pub(super) read: ReadFiles,
    /// The width of the code and its files.
    room: f32,
    /// The code of one request, not all of it.
    pub(super) one_column: bool,
    /// What is said beside the path of a file changed by hand, by repository and path.
    pub(super) by_hand: HashMap<(String, String), String>,
    pub(super) selection: Option<Selection>,
    /// The mouse button is down on a line.
    pub(super) dragging: bool,
    /// What is under each flat line.
    under: HashMap<usize, Vec<Under>>,
    pub(super) focus: FocusHandle,
}

impl DiffView {
    pub(super) fn new(cx: &mut Context<Shell>) -> Self {
        // Rows with a comment are taller than the others.
        let rows = || ListState::new(0, ListAlignment::Top, px(200.));
        Self {
            all: Changes::default(),
            since: None,
            show_since: false,
            lines: vec![],
            colors: CodeColors::default(),
            list: rows(),
            split_rows: vec![],
            split_list: rows(),
            unified_starts: vec![],
            split_starts: vec![],
            changed: HashMap::new(),
            read: ReadFiles::default(),
            room: 0.,
            one_column: false,
            by_hand: HashMap::new(),
            selection: None,
            dragging: false,
            under: HashMap::new(),
            focus: cx.focus_handle(),
        }
    }

    pub(super) fn all(&self) -> &Changes {
        &self.all
    }

    pub(super) fn since(&self) -> Option<&Changes> {
        self.since.as_ref()
    }

    /// The changes on screen.
    pub(super) fn shown(&self) -> &Changes {
        match &self.since {
            Some(since) if self.show_since => since,
            _ => &self.all,
        }
    }

    pub(super) fn shows_since(&self) -> bool {
        self.show_since && self.since.is_some()
    }

    /// Takes the changes of the review, read again. `false` when they are the same.
    pub(super) fn set(&mut self, review: Option<&ReviewView>) -> bool {
        let none = DiffData::default();
        let all = review.map_or(&none, |r| &r.diff);
        let last = review.and_then(|r| r.code.last_review.as_ref());
        // With no base left, "since" would show the same as "all".
        let last = last.filter(|l| l.repos.iter().any(|r| r.base == ReviewBase::LastReview));
        let since = last.map(|last| Changes::since(last.diff.clone(), &last.repos));
        let all = Changes::all(all.clone());
        if all == self.all && since == self.since {
            return false;
        }
        self.put(all, since);
        true
    }

    /// Takes the code of one request, or of a part of the changes.
    pub(super) fn set_changes(&mut self, changes: Changes) {
        if changes == self.all && self.since.is_none() {
            return;
        }
        self.put(changes, None);
    }

    fn put(&mut self, all: Changes, since: Option<Changes>) {
        let paths = |changes: &Changes| -> Vec<_> {
            let files = changes.diff().files.iter();
            files.map(|f| (f.repo.clone(), f.path.clone())).collect()
        };
        let same = paths(&self.all) == paths(&all);
        self.all = all;
        self.since = since;
        if !same {
            self.fill();
            return;
        }
        // The human may be reading: what they look at does not jump to the top.
        let place = self.place();
        self.fill();
        self.go_back(place);
    }

    /// Whether the head of a file, or some of its lines, is on screen.
    pub(super) fn is_in_view(&self, file: usize) -> bool {
        let Some(first) = self.unified_starts.get(file).copied() else {
            return false;
        };
        let end = self.unified_starts.get(file + 1).copied();
        let end = end.unwrap_or(self.lines.len());
        let view = self.list.viewport_bounds();
        let top = self.list.logical_scroll_top().item_ix;
        (first..end).contains(&top)
            || (self.list.bounds_for_item(first)).is_some_and(|b| b.top() < view.bottom())
    }

    /// Shows all the changes, or those since the last review.
    pub(super) fn show(&mut self, since: bool) {
        if since != self.show_since {
            self.show_since = since;
            self.fill();
        }
    }

    fn fill(&mut self) {
        let diff = self.shown().diff().clone();
        self.lines = viewmodel::flatten_diff(&diff);
        self.colors = CodeColors::of_diff(&diff);
        self.unified_starts = diff_split::unified_starts(&diff);
        (self.split_rows, self.split_starts) = diff_split::split_rows(&diff);
        self.changed = diff_split::changed_words(&self.split_rows);
        self.read.show(&diff);
        self.selection = None;
        self.dragging = false;
        let row = px(theme::ROW_HEIGHT);
        self.list.reset_with_uniform_height(self.lines.len(), row);
        self.split_list
            .reset_with_uniform_height(self.split_rows.len(), row);
    }

    /// The width the code and its files have. To call before anything asks [`Self::is_split`].
    pub(super) fn set_room(&mut self, room: f32) {
        self.room = room;
    }

    fn has_several_files(&self) -> bool {
        self.shown().diff().files.len() > 1
    }

    /// Both halves would keep a readable width.
    pub(super) fn may_split(&self) -> bool {
        let files = self.has_several_files() && !files_folded(self.room);
        let files = if files { files_width(self.room) } else { 0. };
        self.room - files >= TWO_COLUMNS
    }

    pub(super) fn is_split(&self) -> bool {
        self.may_split() && !prefs::review_unified()
    }

    /// The code of a line, with the words that changed on a stronger ground.
    pub(super) fn code_text(&self, flat: usize, kind: DiffKind, text: &str) -> StyledText {
        let words = self.changed.get(&flat).cloned();
        let ground = c(viewmodel::diff_colors(kind).1).opacity(0.22);
        self.colors
            .text_marked(flat, text, words.map(|words| (words, ground)))
    }

    /// The file under the eyes.
    pub(super) fn current_file(&self) -> usize {
        let split = self.is_split();
        let row = self.rows(split).logical_scroll_top().item_ix;
        file_of_row(self.starts(split), row)
    }

    pub(super) fn is_at_top_of_file(&self) -> bool {
        let split = self.is_split();
        let top = self.rows(split).logical_scroll_top();
        top.offset_in_item <= px(0.) && self.starts(split).contains(&top.item_ix)
    }

    /// Does nothing after the last file.
    pub(super) fn show_file(&self, file: usize) {
        let split = self.is_split();
        if let Some(row) = self.starts(split).get(file) {
            self.show_row(*row, split);
        }
    }

    fn starts(&self, split: bool) -> &[usize] {
        if split {
            &self.split_starts
        } else {
            &self.unified_starts
        }
    }

    pub(super) fn place(&self) -> ReadPlace {
        ReadPlace([&self.list, &self.split_list].map(|rows| rows.logical_scroll_top()))
    }

    /// Where the human was, if the code still goes that far.
    pub(super) fn go_back(&self, place: ReadPlace) {
        for (rows, top) in [&self.list, &self.split_list].into_iter().zip(place.0) {
            if top.item_ix < rows.item_count() {
                rows.scroll_to(top);
            }
        }
    }

    fn rows(&self, split: bool) -> &ListState {
        if split { &self.split_list } else { &self.list }
    }

    /// Scrolls the changes to a row of the view on screen: right under the bar of the file.
    pub(super) fn show_row(&self, row: usize, split: bool) {
        let rows = self.rows(split);
        rows.scroll_to(ListOffset {
            item_ix: row,
            offset_in_item: px(0.),
        });
        // The path of a file is under the bar, which says the same.
        if self.starts(split).binary_search(&row).is_err() {
            rows.scroll_by(px(-FILE_HEAD));
        }
    }

    /// Scrolls just enough to see a flat line.
    pub(super) fn reveal(&self, flat: usize, split: bool) {
        let Some(row) = self.row_of(flat, split) else {
            return;
        };
        let rows = self.rows(split);
        let hidden = rows
            .bounds_for_item(row)
            .is_none_or(|line| line.top() < rows.viewport_bounds().top() + px(FILE_HEAD));
        if row <= rows.logical_scroll_top().item_ix + 3 && hidden {
            self.show_row(row, split);
        } else {
            rows.scroll_to_reveal_item(row);
        }
    }

    /// The row on screen of a line of the flat diff.
    pub(super) fn row_of(&self, flat: usize, split: bool) -> Option<usize> {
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

    /// The flat line of the first row in view: where the keyboard begins.
    pub(super) fn first_in_view(&self, split: bool) -> usize {
        let row = self.rows(split).logical_scroll_top().item_ix;
        if !split {
            return row;
        }
        if let Ok(file) = self.split_starts.binary_search(&row) {
            return self.unified_starts[file];
        }
        let cells = self.split_rows.iter().skip(row).find_map(|row| match row {
            SplitRow::Header(_) => None,
            SplitRow::Pair { old, new } => old.as_ref().or(new.as_ref()),
        });
        cells.map_or(0, |cell| cell.flat)
    }

    /// Says what is written under which line. The height of some rows changes, maybe out of sight.
    pub(super) fn put_under(&mut self, notes: impl IntoIterator<Item = (usize, Under)>) {
        let mut under: HashMap<usize, Vec<Under>> = HashMap::new();
        for (flat, note) in notes {
            under.entry(flat).or_default().push(note);
        }
        self.under = under;
        for rows in [&self.list, &self.split_list] {
            rows.remeasure_items(0..rows.item_count());
        }
    }

    pub(super) fn under(&self, flat: usize) -> &[Under] {
        self.under.get(&flat).map_or(&[], Vec::as_slice)
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Shown {
    All,
    Since,
}

/// "All changes" and "Since my last review", when both can be told apart.
fn range_switch(view: &DiffView, cx: &mut Context<Shell>) -> Option<Div> {
    view.since()?;
    let current = if view.shows_since() {
        Shown::Since
    } else {
        Shown::All
    };
    let choices = [
        (Shown::All, AppIcon::Diff, tr("ui.review.since.all")),
        (Shown::Since, AppIcon::Waiting, tr("ui.review.since.last")),
    ];
    Some(segmented(
        "review-range",
        current,
        &choices,
        cx,
        |shell: &mut Shell, range, _, cx| {
            shell.review.show_since(range == Shown::Since, cx);
            cx.notify();
        },
    ))
}

/// Why some repositories, or all of them, show more than what changed since the last review.
fn base_notes(view: &DiffView, last: &LastReview) -> Vec<String> {
    if view.since().is_some() && !view.shows_since() {
        return Vec::new();
    }
    let several = last.repos.len() > 1;
    let notes = last.repos.iter().filter_map(|repo| {
        let text = tr(match repo.base {
            ReviewBase::LastReview => return None,
            ReviewBase::Gone => "ui.review.since.gone",
            ReviewBase::Rewritten => "ui.review.since.rewritten",
        });
        Some(if several {
            trf(
                "ui.review.since.of_repo",
                &[("repo", repo.repo.clone()), ("note", text.to_string())],
            )
            .to_string()
        } else {
            text.to_string()
        })
    });
    notes.collect()
}

fn note(text: String) -> Div {
    div()
        .flex()
        .gap_2()
        .px_4()
        .py_2()
        .bg(c(theme::SURFACE_SOFT))
        .border_b_1()
        .border_color(c(theme::BORDER))
        .text_size(theme::text_secondary())
        .text_color(c(theme::TEXT_STRONG_MUTED))
        .child(div().flex_none().pt(px(2.)).child(icon_colored(
            AppIcon::Info,
            ICON_SMALL,
            theme::TEXT_SUBTLE,
        )))
        .child(div().flex_1().min_w_0().child(text))
}

/// The code with the bar of its file on top, and the files at its left. `room`: the width of all
/// of it.
pub(super) fn code(shell: &mut Shell, room: f32, cx: &mut Context<Shell>) -> Div {
    let split = shell.review.changes.is_split();
    selection::fit_columns(&mut shell.review.changes, split);
    shell.review.changes.colors.start(cx);
    let view = &shell.review.changes;
    let folded = view.has_several_files().then(|| files_folded(room));
    let files = (folded == Some(false)).then(|| {
        let width = files_width(room);
        let files = file_list(shell, cx).w(px(width));
        let column = div().h_full().child(files);
        side_edge::with_edge(Side::ReviewFiles, width, column, cx)
    });
    let view = &shell.review.changes;
    let entity = cx.entity();
    let rows = list(view.rows(split).clone(), move |ix, _, cx| {
        diff_row(&entity, ix, split, cx)
    })
    .size_full();
    // On what is around: a list does not hand its own text style to its rows.
    let rows = selection::surface(view, rows, cx)
        .font_family(theme::mono())
        .text_size(theme::text_log());
    let lines = div()
        .relative()
        .flex_1()
        .min_w_0()
        .h_full()
        .flex()
        .child(rows)
        .children(file_bar::render(shell, folded, cx));
    div().flex_1().min_h_0().flex().children(files).child(lines)
}

/// The width the code needs for two columns. With less, the list of the files leaves its place too,
/// until the human asks for it.
const TWO_COLUMNS: f32 = 1000.;

fn files_width(room: f32) -> f32 {
    fit_files(room, prefs::side_width(Side::ReviewFiles))
}

fn files_folded(room: f32) -> bool {
    prefs::review_files_folded().unwrap_or(room - files_width(room) < TWO_COLUMNS)
}

/// `room`: the width left by the other column.
pub(super) fn pane(
    shell: &mut Shell,
    review: &ReviewView,
    room: f32,
    cx: &mut Context<Shell>,
) -> Div {
    let view = &shell.review.changes;
    let totals = viewmodel::diff_totals(view.shown().diff());
    let range = range_switch(view, cx);
    let notes = review.code.last_review.as_ref();
    let notes = notes.map(|last| base_notes(view, last)).unwrap_or_default();
    let nothing = totals.files == 0 && view.shows_since();
    let shows = (view.shows_since(), view.is_split());
    let changes = match nothing {
        true => div().flex_1().min_h_0().flex().child(empty_state_icon(
            AppIcon::Diff,
            tr("ui.review.since.nothing"),
        )),
        false => code(shell, room, cx),
    };
    div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .bg(c(theme::SURFACE))
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_x_3()
                .gap_y_2()
                .px_4()
                .py_2()
                .min_h(px(44.))
                .border_b_1()
                .border_color(c(theme::BORDER))
                .children(range)
                .child(div().flex_1().min_w(px(140.)).child(muted(trf(
                    "ui.diff.stats",
                    &[
                        ("files", totals.files.to_string()),
                        ("added", totals.added.to_string()),
                        ("removed", totals.removed.to_string()),
                    ],
                )))),
        )
        .children(notes.into_iter().map(note))
        .child(
            shell
                .veils
                .turning("review-changes", shows, theme::SURFACE, changes),
        )
}
