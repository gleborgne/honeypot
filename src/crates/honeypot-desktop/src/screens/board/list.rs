//! The compact list: the same Board with one line for each task, for a day with many of them. Its
//! filters are never hidden, and the arrows go from line to line. The sections, the counts and the
//! words of a line come from `honeypot_view::board::list`.

use gpui_kit::component::WindowExt as _;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use honeypot_core::TaskId;

use super::card_head::{sign_box, told};
use super::groups::{chevron, number};
use super::preview::previewed;
use super::{Drawn, actions, asked, is_open, measure, meta, notice};
use crate::app::{Route, Shell};
use crate::focus::overlay_open;
use crate::prefs;
use crate::screens::{cut_notice, decision_queue, group_actions, machine_notice, task_filter};
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trn};
use honeypot_ui::theme::{self, c};
use honeypot_view::board::list::{self, FilterCount, Line, Part, Section};
use honeypot_view::board::{self, Board, Filter, Group, Mood, Row, Sign, sign};

/// Between the parts of the page: closer than the cards.
pub(super) const GAP_OF_PAGE: f32 = 14.;

const LINE: f32 = 40.;
/// The line that shows its two buttons.
const LINE_CHOSEN: f32 = 54.;
const HEADING: f32 = 38.;
const GAP: f32 = 14.;
const BAR: f32 = 70.;

/// How wide the columns after the sentence are.
struct Columns {
    measure: f32,
    when: f32,
    /// The button that opens the task; `None`: the page is too narrow, and Enter or a click does it.
    open: Option<f32>,
}

fn columns(drawn: &Drawn) -> Columns {
    if list::is_wide(drawn.page) {
        Columns {
            measure: 204.,
            when: 64.,
            open: Some(84.),
        }
    } else {
        Columns {
            // "3 points traités sur 9" is read whole.
            measure: 112.,
            when: 58.,
            open: None,
        }
    }
}

/// What the list shows, worked out before it is drawn: the arrows go through the same lines.
pub(super) fn sections(shell: &Shell, all: &Board, kept: &Board) -> Vec<Section> {
    let mut sections = list::of_kept(all, kept, &shell.store.scene());
    // "For later" is the drawer under the page.
    sections.retain(|section| section.part != Part::Of(Group::Later));
    sections
}

fn shows(shell: &Shell, kept: &Board, part: Part) -> bool {
    match part {
        Part::Of(group) => is_open(shell, kept, group),
        Part::Yesterday => {
            let filtered = shell.board.filter.is_some() || shell.filter.is_on();
            if filtered {
                !shell.board.yesterday_folded
            } else {
                prefs::yesterday_open()
            }
        }
    }
}

fn set_shown(shell: &mut Shell, part: Part, open: bool) {
    match part {
        Part::Of(group) => super::set_open(shell, group, open),
        Part::Yesterday if shell.board.filter.is_some() || shell.filter.is_on() => {
            shell.board.yesterday_folded = !open;
        }
        Part::Yesterday => prefs::set_yesterday_open(open),
    }
}

/// The tasks on screen, in order.
fn listed(shell: &Shell) -> Vec<TaskId> {
    let all = task_filter::filtered(shell);
    let kept = super::narrowed(shell, all.clone());
    let sections = sections(shell, &all, &kept).into_iter();
    sections
        .filter(|section| shows(shell, &kept, section.part))
        .flat_map(|section| section.rows)
        .map(|row| row.task.id)
        .collect()
}

/// Before the list is drawn: one line is always the one Tab reaches, and the keyboard that comes
/// back from the queue lands on it.
pub(super) fn prepare(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let listed = listed(shell);
    if shell.queue.back_focus.is_focused(window)
        && let Some(back) = shell.queue.back_on.take()
    {
        shell.queue.back_hidden.set(false);
        choose(shell, back, window, cx);
    }
    let on = shell.board.preview.on_card.as_ref();
    if !on.is_some_and(|on| listed.contains(on)) {
        shell.board.preview.on_card = listed.into_iter().next();
    }
}

/// The keyboard goes to this line, which comes in view.
fn choose(shell: &mut Shell, task: TaskId, window: &mut Window, cx: &mut Context<Shell>) {
    shell.board.preview.choose(task);
    shell.board.preview.card_focus.focus(window, cx);
    shell.board.reveal.set(true);
}

/// Do the arrows belong to the list now? Not while a word is typed, nor under a menu.
pub(in crate::screens) fn takes_arrows(shell: &Shell, window: &mut Window, cx: &mut App) -> bool {
    shell.route == Route::Board
        && shell.board.list
        && window.focused_input(cx).is_none()
        && !shell.board.preview.area.contains_focused(window, cx)
        && !overlay_open(shell, window, cx)
}

pub(in crate::screens) fn step(
    shell: &mut Shell,
    up: bool,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    // The first press shows which line is chosen; the next ones move.
    let state = &shell.board.preview;
    let held = state.card_focus.contains_focused(window, cx);
    let from = state.on_card.clone().filter(|_| held);
    if let Some(task) = list::step(&listed(shell), from.as_ref(), up) {
        choose(shell, task, window, cx);
    }
}

// ---------------------------------------------------------------- filters

/// One filter at a time, each with its count, and "Mark everything as seen" at the end.
pub(super) fn filters(drawn: &Drawn, all: &Board, cx: &mut Context<Shell>) -> Div {
    let filters = list::filters(all, &drawn.scene, drawn.visit);
    let new = filters
        .iter()
        .any(|f| f.filter == Some(Filter::New) && f.count > 0);
    let mut line = div().flex().flex_wrap().items_center().gap_2();
    for filter in filters {
        if filter.counts_points() {
            let rule = div().flex_none().w(px(1.)).h(px(20.)).mx_1();
            line = line.child(rule.bg(c(theme::BORDER_STRONG)));
        }
        line = line.child(filter_button(drawn, filter, cx));
    }
    let seen = drawn.visit.is_some().then(|| {
        let cut = drawn.cut.is_some();
        let lines = cut_notice::named(tr("ui.since.mark_seen"), cut);
        let button = square_button("board-seen", AppIcon::AllSeen, lines, SquareKind::Outline);
        let button = card_square(button).ml_auto();
        if new {
            cut_notice::writing_icon(button, cut, cx, notice::all_seen)
        } else {
            disabled(button)
        }
    });
    line.children(seen)
}

fn filter_button(drawn: &Drawn, item: FilterCount, cx: &mut Context<Shell>) -> Stateful<Div> {
    let filter = item.filter;
    let on = drawn.shell.board.filter == filter;
    let label = item.label();
    let id = filter.map_or("list-filter-all".to_owned(), |f| {
        format!("list-filter-{f:?}")
    });
    let faint = !on && item.count == 0;
    let button = low(button(id, label.clone(), BtnKind::Secondary))
        .aria_label(format!("{label} {}", item.count))
        .aria_selected(on)
        .gap_1p5()
        .children((filter == Some(Filter::New) && item.count > 0).then(new_dot))
        .child(
            div()
                .font_weight(FontWeight::NORMAL)
                .text_color(c(theme::TEXT_SUBTLE))
                .child(item.count.to_string()),
        );
    button
        .when(faint, |button| button.text_color(c(theme::TEXT_SUBTLE)))
        .when(on, |button| {
            button
                .border_color(c(theme::TEXT))
                .bg(c(theme::SURFACE_MUTED))
                .font_weight(FontWeight::SEMIBOLD)
        })
        .on_click(cx.listener(move |this, _, _, cx| {
            this.board.set_filter(filter);
            cx.notify();
        }))
}

fn new_dot() -> Div {
    div()
        .flex_none()
        .size(px(7.))
        .rounded_full()
        .bg(c(theme::TEXT))
}

// ---------------------------------------------------------------- table

pub(super) fn table(
    drawn: &Drawn,
    all: &Board,
    kept: &Board,
    window: &Window,
    cx: &mut Context<Shell>,
) -> Option<Div> {
    let shell = drawn.shell;
    let card = div()
        .flex()
        .flex_col()
        .rounded(theme::radius_section())
        .border_1()
        .border_color(c(theme::BORDER))
        .bg(c(theme::SURFACE))
        .overflow_hidden();
    if let Some(text) = list::nothing(all, shell.board.filter, &drawn.scene, drawn.visit) {
        return Some(card.child(nothing(text, cx)));
    }
    let sections = sections(shell, all, kept);
    if sections.is_empty() {
        return None;
    }
    let held = shell.board.preview.card_focus.contains_focused(window, cx);
    let mut lines: Vec<Stateful<Div>> = Vec::new();
    for section in &sections {
        let open = shows(shell, kept, section.part);
        lines.push(heading(drawn, section, open, cx));
        if open {
            let rows = section.rows.iter();
            lines.extend(rows.map(|row| line(drawn, row, held, cx)));
        }
    }
    // The card does not cut the ground of its lines at its round corners: the first and the last
    // follow them.
    let (last, round) = (lines.len() - 1, theme::radius_section() - px(1.));
    let lines = lines.into_iter().enumerate().map(|(ix, line)| {
        let line = line
            .when(ix == 0, |line| line.rounded_t(round))
            .when(ix == last, |line| line.rounded_b(round));
        super::divided(div().flex_none().child(line), ix > 0)
    });
    Some(card.children(lines.collect::<Vec<_>>()))
}

fn nothing(text: String, cx: &mut Context<Shell>) -> Div {
    div()
        .flex()
        .flex_col()
        .items_center()
        .gap_2()
        .px(px(20.))
        .py(px(44.))
        .child(div().font_weight(FontWeight::SEMIBOLD).child(text))
        .child(
            button("list-show-all", tr("ui.since.show_all"), BtnKind::Secondary).on_click(
                cx.listener(|this, _, _, cx| {
                    this.board.set_filter(None);
                    cx.notify();
                }),
            ),
        )
}

fn heading(drawn: &Drawn, section: &Section, open: bool, cx: &mut Context<Shell>) -> Stateful<Div> {
    let (part, count) = (section.part, section.count());
    let title = part.title();
    let yours = part == Part::Of(Group::YourTurn);
    let more = match part {
        Part::Of(group) => group_actions::more(drawn.shell, group, cx),
        Part::Yesterday => None,
    };
    let count = if yours && !open {
        number(section.rows.len(), true).into_any_element()
    } else {
        let count = div().text_color(c(theme::TEXT_SUBTLE)).child(count.clone());
        count.into_any_element()
    };
    focusable(
        div()
            .id(SharedString::from(format!("list-{part:?}")))
            .flex()
            .items_center()
            .gap_2()
            .min_h(px(HEADING))
            .px_4()
            .bg(c(theme::SURFACE_SOFT))
            .cursor_pointer()
            .role(Role::Button)
            .aria_label(format!("{title} {}", section.count()))
            .aria_expanded(open),
    )
    .on_click(cx.listener(move |this, _, _, cx| {
        set_shown(this, part, !open);
        cx.notify();
    }))
    .child(chevron(open))
    .child(div().font_weight(FontWeight::SEMIBOLD).child(title))
    .child(count)
    .children(more)
    .children(yours.then(|| {
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap_2()
            .ml_auto()
            .children(actions::resume_all(drawn.shell, &section.rows, cx))
            .child(queue(drawn, section.rows.len(), cx))
    }))
}

/// The queue of the cards, light: the dark button of the list is the answer of its chosen line.
fn queue(drawn: &Drawn, count: usize, cx: &mut Context<Shell>) -> Stateful<Div> {
    let cut = drawn.cut.is_some();
    let queue = low(button_with_icon(
        "board-queue",
        AppIcon::Play,
        trn("ui.board.queue", count),
        BtnKind::Secondary,
    ))
    .font_weight(FontWeight::SEMIBOLD);
    let queue = if cut {
        queue
    } else {
        with_tooltip(queue, tr("ui.board.queue_tip"))
    };
    cut_notice::writing(queue, cut, cx, decision_queue::start)
}

/// `held`: the list has the keyboard.
fn line(drawn: &Drawn, row: &Row, held: bool, cx: &mut Context<Shell>) -> Stateful<Div> {
    let (shell, id) = (drawn.shell, &row.task.id);
    let state = &shell.board.preview;
    let says = list::line(row, &drawn.scene, drawn.visit);
    let columns = columns(drawn);
    let on_it = state.on_card.as_ref() == Some(id);
    let chosen = held && on_it || state.hovered.as_ref() == Some(id);
    let marked = chosen || state.floating() == Some(id);
    let silent = shell.store.silent_place(id);
    let answers = actions::on_line(shell, row, says.allows && chosen, cx);
    let asks = answers.is_some();
    let cut = drawn.cut_for(id);
    let sign = sign(
        row,
        &says.say,
        drawn.scene.alert(&row.task),
        silent.is_some(),
        cut.is_some(),
    );
    let sign = match sign {
        // Quiet here: a line is read by its words.
        Sign::Done => div()
            .flex()
            .flex_none()
            .w(px(ICON))
            .justify_center()
            .child(status_dot(Some(theme::SUCCESS))),
        sign => sign_box(sign, cut.is_some()),
    };
    let title = div()
        .flex()
        .items_center()
        .gap(px(7.))
        .flex_grow(1.1)
        .flex_basis(px(0.))
        .min_w(px(if columns.open.is_some() { 150. } else { 130. }))
        .child(
            div()
                .min_w_0()
                .truncate()
                .font_weight(FontWeight::MEDIUM)
                .child(row.task.title.clone()),
        )
        .children(says.is_new.then(|| {
            let dot = new_dot().id(format!("new-{id}"));
            with_tooltip(dot.role(Role::Image), tr("ui.since.badge"))
        }))
        .children(machine_notice::sign(&shell.store, id));
    let when = match cut.filter(|_| row.group == Group::Moving) {
        Some(known) => known.hour(drawn.clock),
        None => says.when.clone(),
    };
    let end = match answers {
        Some(answers) => {
            let width = columns.measure + GAP + columns.when;
            vec![
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .justify_end()
                    .gap(px(6.))
                    .min_w(px(width))
                    .children(answers),
            ]
        }
        None => vec![
            progress(row, &says, &columns, cut.is_some(), silent),
            meta(when)
                .flex_none()
                .w(px(columns.when))
                .text_right()
                .whitespace_nowrap(),
        ],
    };
    let open = columns.open.map(|width| {
        let place = div().flex().flex_none().justify_end().w(px(width));
        place.child(open_button(id, cx))
    });
    let shape = div()
        .id(format!("line-{id}"))
        .flex()
        .items_center()
        .gap(px(GAP))
        .min_h(px(if asks { LINE_CHOSEN } else { LINE }))
        // The room of the focus ring: inside, since the card cuts what is drawn around a line.
        .border_2()
        .pl(px(14.))
        .pr(px(8.))
        .when(asks, |line| line.py(px(6.)))
        .cursor_pointer()
        .role(Role::Button)
        .aria_label(format!("{}. {}", row.task.title, says.say.whole()))
        .focus_visible(|line| line.border_color(c(theme::TEXT)));
    let shape = match (marked, silent.is_some()) {
        (true, _) => shape.bg(c(theme::SURFACE_MUTED)),
        (false, true) => shape.bg(c(theme::SURFACE_SOFT)),
        (false, false) => shape,
    };
    let shape = shape
        .when(held && on_it, |line| {
            line.child(asked::reveal(&shell.board.reveal, &shell.board.scroll))
        })
        .child(sign)
        .child(title)
        .child(sentence(&says, asks, columns.open.is_some()))
        .children(end)
        .children(open);
    // Black around a card whose preview floats; here the ground of the line says it.
    previewed(shape, drawn, row, cx).border_color(transparent_black())
}

/// One line, cut at its end. On the line that shows its buttons it is whole: nobody allows what
/// they did not read.
fn sentence(says: &Line, whole: bool, wide: bool) -> Div {
    let color = match says.say.mood {
        Mood::Alert => theme::DANGER,
        _ => theme::TEXT,
    };
    let text = div()
        .min_w_0()
        .text_color(c(color))
        .child(told(&says.say, color));
    let words = div()
        .flex_grow(2.)
        .flex_basis(px(0.))
        .min_w_0()
        .child(if whole { text } else { text.truncate() });
    match says.others.clone().filter(|_| whole) {
        None => words,
        Some(others) if wide => words.child(meta(others)),
        Some(others) => words.child(meta(others)).py_0p5(),
    }
}

fn progress(
    row: &Row,
    says: &Line,
    columns: &Columns,
    cut: bool,
    silent: Option<&crate::store::Away>,
) -> Div {
    let place = div()
        .flex()
        .flex_none()
        .items_center()
        .gap_2()
        .w(px(columns.measure))
        .overflow_hidden();
    if let Some(news) = silent.and_then(machine_notice::last_news) {
        return place.child(news.truncate());
    }
    // A finished task says what came out of it.
    let finished = matches!(
        row.group,
        Group::DoneToday | Group::DoneEarlier | Group::Closed
    );
    let measure = board::measure(row).filter(|_| columns.open.is_some() && !finished);
    place
        .children(measure.map(|measure| measure::small_bar(&measure, cut).w(px(BAR)).flex_none()))
        .children(says.measure.clone().map(|words| meta(words).truncate()))
}

/// Enter does the same on the line: one stop of Tab for each task would be too many.
fn open_button(task: &TaskId, cx: &mut Context<Shell>) -> Stateful<Div> {
    let id = format!("open-{task}");
    let task = task.clone();
    icon_button(
        id,
        AppIcon::OpenTask,
        tr("ui.list.open"),
        IconBtnKind::Ghost,
    )
    .tab_stop(false)
    .on_click(cx.listener(move |this, _, window, cx| {
        cx.stop_propagation();
        this.open_task(&task, window, cx);
    }))
}
