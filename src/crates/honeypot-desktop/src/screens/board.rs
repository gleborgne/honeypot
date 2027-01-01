//! The Board ("Tableau"): where each task stands, without entering it. A band says what came since
//! the last visit; then the groups: the tasks that wait for the human as cards that take the answer
//! on the spot, the ones that go on without them, and the others in small cards. The tasks kept
//! for later stay in a drawer at the bottom. Resting on a card, or Space, shows the preview of its
//! task; the pin keeps it on the right.
//! The groups, sentences and numbers come from `honeypot_view::board`.

use std::borrow::Cow;
use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::time::Instant;

use gpui_kit::*;
use honeypot_core::{TaskId, Visit};
use jiff::Timestamp;

use crate::app::{Route, Shell};
use crate::prefs;
use crate::screens::{
    app_update, cut_notice, decision_queue, gauge, group_actions, machine_notice, new_task, points,
    task_filter, thread,
};
use honeypot_client::board::BoardTask;
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trn};
use honeypot_ui::layout::{viewport_height, viewport_width};
use honeypot_ui::theme::{self, c};
use honeypot_view::board::{Asked, Board, Filter, Group, KnownState, Scene, since};
use honeypot_view::board_layout::{
    PAGE_SIDE, can_pin, page_gap, page_top, page_width, pins_drawer,
};
use honeypot_view::dependents::{Sort, sort_by_held};
use honeypot_view::undo::Undo;

mod actions;
mod asked;
mod card_head;
mod chips;
mod digest;
mod first;
mod floating;
mod groups;
mod head;
mod held;
mod later;
pub(in crate::screens) mod list;
pub(in crate::screens) mod measure;
mod moving;
mod notice;
mod pinned;
mod preview;
mod preview_body;
mod reading;
mod since_band;
mod small;
mod story;

pub use actions::card_actions;
pub use groups::{group_color, list_heading, pill};
pub use held::links as held_links;
pub use later::proposal_view;
pub use preview::key_bindings;

pub struct BoardState {
    scroll: ScrollHandle,
    /// The list of the drawer "For later".
    later_scroll: ScrollHandle,
    /// The cards that list the tasks they hold.
    held_open: HashSet<TaskId>,
    /// What was chosen in the band "Since your last visit".
    filter: Option<Filter>,
    /// The groups folded or opened by hand while `filter` is on.
    folds: HashMap<Group, bool>,
    /// What the concierge was asked: "What happened?". `None`: closed.
    story: Option<Asked>,
    /// The digest of the day shows.
    digest: bool,
    /// What was just done, and can still be taken back.
    notice: Undo<notice::Taken>,
    preview: preview::PreviewState,
    /// One line for each task, in place of the cards.
    list: bool,
    /// "To watch" was folded by hand, until the app stops.
    watch_folded: bool,
    /// The chosen line of the list must come in view.
    reveal: Rc<Cell<bool>>,
    /// Where the lines of the list were at the last drawing.
    measured: Rc<Cell<list::Measured>>,
    /// The width of the window at the last drawing.
    width: f32,
}

impl BoardState {
    pub fn new(cx: &mut Context<Shell>) -> Self {
        Self {
            scroll: ScrollHandle::default(),
            later_scroll: ScrollHandle::default(),
            held_open: HashSet::new(),
            filter: prefs::board_list().then(prefs::list_filter).flatten(),
            folds: HashMap::new(),
            story: None,
            digest: false,
            notice: Undo::default(),
            preview: preview::PreviewState::new(cx),
            list: prefs::board_list(),
            watch_folded: false,
            reveal: Rc::default(),
            measured: Rc::default(),
            width: 0.,
        }
    }

    pub fn filter(&self) -> Option<Filter> {
        self.filter
    }

    pub fn scroll(&self) -> &ScrollHandle {
        &self.scroll
    }

    /// Another filter: the groups folded under the one before are open again.
    pub fn set_filter(&mut self, filter: Option<Filter>) {
        if self.filter != filter {
            self.filter = filter;
            self.folds.clear();
            self.watch_folded = false;
            if self.list {
                prefs::set_list_filter(filter);
            }
            self.scroll.set_offset(Point::default());
        }
    }

    /// Cards or list, kept for the next start. The filter of the list comes back with it; the one
    /// of the band goes, since the list has no band to take it off.
    pub fn set_list(&mut self, list: bool) {
        if self.list == list {
            return;
        }
        self.list = false;
        self.set_filter(None);
        self.list = list;
        self.preview.hide();
        prefs::set_board_list(list);
        if list {
            self.set_filter(prefs::list_filter());
        }
    }

    /// For a moment, while the queue of the decisions reads what the Board showed at its start.
    pub fn swap_filter(&mut self, filter: &mut Option<Filter>) {
        std::mem::swap(&mut self.filter, filter);
    }

    /// Another screen opens: nothing floats over it.
    pub fn leave(&mut self) {
        self.preview.hide();
        self.preview.hovered = None;
    }

    /// Returns whether a preview was floating.
    pub fn hide_preview(&mut self) -> bool {
        self.preview.hide()
    }

    /// Esc: the preview that floats, then the one kept on the right.
    pub fn close_preview(&mut self) -> bool {
        self.preview.escape(can_pin(self.width))
    }
}

/// What the parts of the Board read, worked out once for each drawing.
struct Drawn<'a> {
    shell: &'a Shell,
    scene: Scene<'a>,
    visit: Option<&'a Visit>,
    /// The service of this computer does not answer.
    cut: Option<KnownState>,
    /// The hour now, whatever the scene knows.
    clock: Timestamp,
    /// The width of the page, without the preview kept on the right.
    page: f32,
}

impl Drawn<'_> {
    /// The cut, for a task of this computer: another machine still answers for its own.
    fn cut_for(&self, task: &TaskId) -> Option<KnownState> {
        self.cut.filter(|_| self.shell.store.is_here(task))
    }
}

/// The tasks the Board shows, in its order: the ones the filters keep, sorted as chosen. The queue
/// of the decisions follows it.
pub fn visible(shell: &Shell) -> Board {
    narrowed(shell, task_filter::filtered(shell))
}

/// `--screen board-…`: the Board in one of its states.
pub fn demo(shell: &mut Shell, name: &str, window: &mut Window, cx: &mut Context<Shell>) {
    let task = TaskId::from("t-azure");
    match name {
        "board-story" | "board-told" => story::demo(shell, false),
        "board-told-refused" => story::demo(shell, true),
        "board-digest" => shell.board.digest = true,
        "board-list" | "board-list-40" | "board-list-120" => shell.board.set_list(true),
        "board-list-blocked" | "board-list-empty" | "board-list-machines" => {
            shell.board.set_list(true);
            if name.ends_with("-empty") {
                shell.filter.write("notifications", window, cx);
            }
            if !name.ends_with("-machines") {
                shell.board.set_filter(Some(Filter::Blocked));
            }
        }
        "board-quiet" => {
            let _ = shell.store.client.seen();
            shell.store.refresh();
        }
        "board-finished" => shell.board.set_filter(Some(Filter::Finished)),
        "board-points" => shell.board.set_filter(Some(Filter::PointsToCheck)),
        "board-preview" => preview::toggle(shell, &task, window, cx),
        "board-pinned" => preview::pin(shell, &task, window, cx),
        _ => {}
    }
}

fn for_display<'a>(shell: &Shell, all: &'a Board) -> Cow<'a, Board> {
    if shell.board.filter.is_none() && prefs::your_turn_sort() != Sort::Unblocks {
        Cow::Borrowed(all)
    } else {
        Cow::Owned(narrowed(shell, all.clone()))
    }
}

fn narrowed(shell: &Shell, board: Board) -> Board {
    let store = &shell.store;
    let mut board = match shell.board.filter {
        Some(filter) => filter.only(board, &store.scene(), store.visit.as_ref()),
        None => board,
    };
    if prefs::your_turn_sort() == Sort::Unblocks {
        sort_by_held(&mut board.your_turn, &store.board);
    }
    board
}

/// Does this group show its tasks? While the band filters, one folded before opens: a task that is
/// part of the answer must not stay hidden.
pub fn is_open(shell: &Shell, board: &Board, group: Group) -> bool {
    let chosen = shell.board.folds.get(&group).copied();
    chosen.unwrap_or_else(|| {
        let filtered = shell.board.filter.is_some() && group != Group::Later;
        filtered || task_filter::is_open(shell, board, group)
    })
}

fn set_open(shell: &mut Shell, group: Group, open: bool) {
    if shell.board.filter.is_some() {
        shell.board.folds.insert(group, open);
    } else {
        task_filter::set_open(shell, group, open);
    }
}

/// What goes on by itself, at each pump: the end of an undo, a filter with nothing left.
pub fn follow(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    if let Some(taken) = shell.board.notice.due(Instant::now()) {
        notice::settle(shell, taken, window, cx);
        cx.notify();
    }
    if shell.route != Route::Board {
        return;
    }
    let tasks = &shell.store.board;
    (shell.board.preview).retain(|id| tasks.iter().any(|task| &task.id == id));
    // In the list a filter stays, even with nothing left: its title says so.
    let Some(filter) = shell.board.filter.filter(|_| !shell.board.list) else {
        return;
    };
    let (store, all) = (&shell.store, task_filter::board_of(shell, None));
    let left = filter.item(&all, &store.scene(), store.visit.as_ref());
    if left.is_some() {
        return;
    }
    shell.board.set_filter(None);
    if filter == Filter::PointsToCheck
        && !points::was_last(shell)
        && shell.board.notice.current().is_none()
    {
        notice::tell(shell, notice::Taken::AllChecked, window, cx);
    }
    cx.notify();
}

pub fn render(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) -> AnyElement {
    let (width, height) = (viewport_width(window), viewport_height(window));
    shell.board.width = width;
    shell.board.preview.prepare(window, cx);
    let all = task_filter::filtered(shell);
    let board = for_display(shell, &all);
    let as_list = shell.board.list;
    let sections = as_list.then(|| list::sections(&all, &board));
    if let Some(sections) = &sections {
        list::prepare(shell, sections, &board, window, cx);
    }
    // The menu of the projects is drawn by the shell itself.
    let projects = shell
        .within
        .is_none()
        .then(|| shell.project_filter(false, cx));
    let shell: &Shell = shell;
    let keeps = can_pin(width) && shell.board.preview.pinned().is_some();
    let drawn = &Drawn {
        shell,
        scene: shell.store.scene(),
        visit: shell.store.visit.as_ref(),
        cut: shell.store.last_known(),
        clock: Timestamp::now(),
        page: page_width(width, keeps),
    };
    let title = head::title(drawn, &all);

    let gap = if as_list {
        list::GAP_OF_PAGE
    } else {
        page_gap(height)
    };
    let page = div()
        .flex()
        .flex_col()
        .gap(px(gap))
        .px(px(PAGE_SIDE))
        .pt(px(page_top(height)))
        .pb(px(40.))
        .children(app_update::board_band(shell, cx))
        .child(head::row(drawn, title, &board, projects, window, cx))
        .children(cut_notice::band(shell, cx))
        .children(decision_queue::summary(shell, cx))
        .children(gauge::board_notice(shell, cx))
        .children(machine_notice::board_bands(shell, cx));
    // Under the title and its tools, which stay where they are.
    let top = page;
    let mut page = div().flex().flex_col().gap(px(gap));
    // The points to check are read point by point, whatever the shape of the Board.
    let to_check = shell.board.filter == Some(Filter::PointsToCheck) && *board != Board::default();
    // Another filter opens groups too: the whole view fades then, not each of them.
    let filtered = (shell.board.filter, shell.filter.is_on());
    let unfolds = |name: &str, cards: Option<Div>| {
        let id = SharedString::from(format!("unfolds-{name}-{filtered:?}"));
        shell.veils.unfolding(id, theme::BG, cards)
    };
    let groups: &[Group] = if let Some(sections) = &sections {
        page = page.child(list::filters(drawn, &all, cx));
        if !to_check {
            page = page.children(list::table(drawn, &all, &board, sections, window, cx));
        }
        &[]
    } else {
        let mut news = since(&all, &drawn.scene, drawn.visit);
        news.when = shell.store.last_visit();
        page = page.children(since_band::band(drawn, &news, cx));
        &Group::ALL
    };

    if to_check {
        let rows = Group::ALL.into_iter().flat_map(|group| board.rows(group));
        let tasks = rows.map(|row| (&row.task, card_head::row_sign(drawn, row)));
        page = page.child(points::to_check(shell, tasks.collect(), drawn.page, cx));
    }
    let watched = if !groups.is_empty() && !to_check {
        board.watched()
    } else {
        Vec::new()
    };
    for group in groups.iter().copied().filter(|_| !to_check) {
        // Under what waits for the human, over what goes well.
        if group == Group::Moving && !watched.is_empty() {
            let open = !shell.board.watch_folded;
            let heading = groups::watch_heading(watched.len(), open, cx);
            page = page.child(div().flex().child(heading)).child(unfolds(
                "watched",
                open.then(|| moving::grid(drawn, &watched, cx)),
            ));
        }
        let rows = &*board.unwatched(group);
        // "For later" is the drawer under the page.
        if group == Group::Later || rows.is_empty() {
            continue;
        }
        let tools = (group == Group::YourTurn).then(|| asked::tools(drawn, rows, cx));
        let open = is_open(shell, &board, group);
        let more = group_actions::more(shell, group, rows, cx);
        page = page.child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap_x_4()
                .gap_y_2()
                .child(groups::group_heading(group, rows.len(), open, more, cx))
                .children(tools),
        );
        let finished = group == Group::Finished;
        let cards = open.then(|| match group {
            Group::YourTurn => asked::grid(drawn, rows, cx),
            Group::Pinned | Group::Moving => moving::grid(drawn, rows, cx),
            // The answer to "what finished?": each result has the room to be read.
            _ if finished && shell.board.filter.is_some() => moving::grid(drawn, rows, cx),
            _ => small::grid(drawn, rows, cx),
        });
        page = page.child(unfolds(group.title_key(), cards));
    }
    if shell.store.board_on_its_way() {
        page = page.children(on_its_way(shell));
    } else if *board == Board::default() {
        page = page.children(empty(shell, cx));
    }
    let shows = (as_list, shell.board.filter);
    let page = top.child((shell.veils).turning("board-shows", shows, theme::BG, page));

    let scrolled = div()
        .id("board")
        .size_full()
        .overflow_y_scroll()
        .track_scroll(&shell.board.scroll)
        .on_scroll(cx.listener(|this, _, _, cx| {
            if this.board.preview.hide_from_pointer() {
                cx.notify();
            }
        }))
        .child(page);
    let later = later::drawer(drawn, &board, width, cx);
    let (pinned, later) = match pins_drawer(height) {
        true => (later, None),
        false => (None, later),
    };
    let scrolled = scrolled.children(later.map(|later| later.max_h_full()));
    let pinned_task = keeps.then(|| pinned::panel(drawn, cx)).flatten();
    let pinned_task = pinned_task.map(|panel| {
        let task = shell.board.preview.pinned();
        (shell.veils).turning("pinned-shows", task, theme::SURFACE, panel)
    });
    div()
        .relative()
        .size_full()
        .flex()
        .flex_col()
        .child(
            div()
                .flex()
                .flex_1()
                .min_h_0()
                .child(div().flex_1().min_w_0().h_full().child(scrolled))
                .child((shell.veils).unfolding("pinned-unfolds", theme::SURFACE, pinned_task)),
        )
        .children(pinned)
        .children(floating::preview(drawn, width, height, cx))
        .children(notice::render(shell, cx))
        .into_any_element()
}

/// The place of the first cards, in grey, once the wait can be felt.
fn on_its_way(shell: &Shell) -> Option<Stateful<Div>> {
    (shell.store.since.elapsed() >= thread::waiting::PATIENCE).then(|| {
        let card = |_| {
            div()
                .h(px(112.))
                .flex_1()
                .rounded(theme::radius_section())
                .bg(c(theme::BORDER))
        };
        div()
            .id("board-loading")
            .aria_label(tr("ui.project.loading"))
            .flex()
            .gap_4()
            .py_4()
            .children((0..3).map(card))
    })
}

/// `None` when the title already says that there is nothing, beside "Show everything".
fn empty(shell: &Shell, cx: &mut Context<Shell>) -> Option<Div> {
    if shell.board.filter.is_some() {
        return None;
    }
    if shell.filter.is_on() {
        return Some(task_filter::none(shell, cx).py(px(80.)));
    }
    let only = task_filter::is_scoped(shell);
    let text = if only {
        tr("ui.board.empty.filtered")
    } else {
        tr("ui.board.empty.title")
    };
    let first = tall(button_with_icon(
        "board-first",
        AppIcon::Plus,
        tr("ui.header.new_task"),
        BtnKind::Primary,
    ));
    Some(
        div()
            .flex()
            .flex_col()
            .items_center()
            .gap_3()
            .py(px(80.))
            .child(empty_state_icon(AppIcon::NavBoard, text))
            .child(first.on_click(cx.listener(|this, _, window, cx| {
                new_task::open(this, window, cx);
            })))
            .children(only.then(|| task_filter::clear_button(cx))),
    )
}

// ---------------------------------------------------------------- shared pieces

pub fn mono_label(text: impl Into<SharedString>) -> Div {
    div()
        .min_w_0()
        .truncate()
        .font_family(theme::mono())
        .text_size(theme::text_meta())
        .text_color(c(theme::TEXT_SUBTLE))
        .child(text.into())
}

/// A small quiet text: an hour, a count.
fn meta(text: impl Into<SharedString>) -> Div {
    div()
        .text_size(theme::text_meta())
        .text_color(c(theme::TEXT_SUBTLE))
        .child(text.into())
}

/// The agents at work and the worktrees of a task, each with its icon.
pub fn counts(task: &BoardTask) -> Div {
    let part = |what: &str, name: AppIcon, n: usize, tip: SharedString| {
        with_tooltip(
            div()
                .id(format!("count-{what}-{}", task.id))
                .flex()
                .items_center()
                .gap_1p5()
                .child(icon(name, ICON_SMALL))
                .child(n.to_string()),
            tip,
        )
    };
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap_3()
        .text_size(theme::text_meta())
        .text_color(c(theme::TEXT_SUBTLE))
        .child(part(
            "agents",
            AppIcon::Agent,
            task.agents,
            trn("ui.board.agents", task.agents),
        ))
        .child(part(
            "worktrees",
            AppIcon::Branch,
            task.worktrees,
            trn("ui.board.worktrees", task.worktrees),
        ))
}

fn divided<E: Styled>(row: E, line: bool) -> E {
    if line {
        row.border_t_1().border_color(c(theme::BORDER))
    } else {
        row
    }
}
