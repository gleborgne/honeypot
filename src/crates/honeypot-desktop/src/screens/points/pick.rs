//! The task a note goes to, chosen in the card of the note: the one of the app, or the small
//! window opened from anywhere. In that window, the same list chooses the project of a new task.

use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::*;
use honeypot_core::TaskId;

use super::{model, quick, row};
use crate::app::Shell;
use crate::prefs;
use crate::store::Store;
use honeypot_client::board::BoardTask;
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trn};
use honeypot_ui::theme::{self, c};
use honeypot_view::board::{is_finished, is_landed};
use honeypot_view::points::Destinations;
use honeypot_view::quick_note::{ProjectRow, Spot};

/// The list of the tasks, open in the card.
pub struct Pick {
    search: Entity<InputState>,
    cursor: usize,
    scroll: ScrollHandle,
    /// The finished tasks are listed too.
    finished: bool,
}

/// The view that shows the list.
pub trait Chooser: Sized + 'static {
    fn pick(&self) -> Option<&Pick>;
    fn pick_mut(&mut self) -> Option<&mut Pick>;
    /// Where the tasks are read.
    fn store(&self) -> &Store;
    fn choose(&mut self, task: TaskId, window: &mut Window, cx: &mut Context<Self>);
    /// The lines of the list when it is one of projects. `None`: it lists the tasks.
    fn projects(&self, _query: &str) -> Option<Vec<ProjectRow>> {
        None
    }
    fn choose_project(&mut self, _spot: Spot, _window: &mut Window, _cx: &mut Context<Self>) {}
    /// What the list of the tasks says when it has none.
    fn no_task(&self) -> SharedString {
        tr("ui.points.none")
    }
}

impl Chooser for Shell {
    fn pick(&self) -> Option<&Pick> {
        self.points.note.as_ref()?.pick.as_ref()
    }

    fn pick_mut(&mut self) -> Option<&mut Pick> {
        self.points.note.as_mut()?.pick.as_mut()
    }

    fn store(&self) -> &Store {
        &self.store
    }

    fn choose(&mut self, task: TaskId, window: &mut Window, cx: &mut Context<Self>) {
        quick::into(self, task, window, cx);
    }
}

pub fn open<V: Chooser>(window: &mut Window, cx: &mut Context<V>) -> Pick {
    searching(tr("ui.points.search"), 0, window, cx)
}

/// `on`: the line under the arrows at first.
pub fn searching<V: Chooser>(
    placeholder: SharedString,
    on: usize,
    window: &mut Window,
    cx: &mut Context<V>,
) -> Pick {
    let search = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
    search.update(cx, |field, cx| field.focus(window, cx));
    cx.subscribe_in(
        &search,
        window,
        |view: &mut V, _, event: &InputEvent, window, cx| match event {
            InputEvent::Change => {
                if let Some(pick) = view.pick_mut() {
                    pick.cursor = 0;
                }
                cx.notify();
            }
            InputEvent::PressEnter { .. } => take(view, window, cx),
            _ => {}
        },
    )
    .detach();
    let scroll = ScrollHandle::new();
    scroll.scroll_to_item(on);
    Pick {
        search,
        cursor: on,
        scroll,
        finished: false,
    }
}

/// Enter: the line under the arrows.
fn take<V: Chooser>(view: &mut V, window: &mut Window, cx: &mut Context<V>) {
    let Some(pick) = view.pick() else {
        return;
    };
    if let Some(rows) = view.projects(&pick.search.read(cx).value()) {
        let spot = rows.iter().filter_map(ProjectRow::spot).nth(pick.cursor);
        if let Some(spot) = spot {
            view.choose_project(spot, window, cx);
        }
        return;
    }
    let tasks = matches(view, pick, cx).tasks;
    let task = tasks.get(pick.cursor).map(|task| task.id.clone());
    if let Some(task) = task {
        view.choose(task, window, cx);
    }
}

fn matches<'a, V: Chooser>(view: &'a V, pick: &Pick, cx: &App) -> Destinations<'a> {
    let last = prefs::point_task().map(TaskId::from);
    model::destinations(
        &view.store().board,
        &pick.search.read(cx).value(),
        last.as_ref(),
        prefs::point_pin().as_deref(),
        pick.finished,
        |task, project| view.store().at(task).project_name(project),
    )
}

/// The arrows walk the tasks, not the text.
pub fn picking<V: Chooser>(view: &V) -> bool {
    view.pick().is_some()
}

pub fn step<V: Chooser>(view: &mut V, up: bool, cx: &mut Context<V>) {
    let Some(pick) = view.pick() else {
        return;
    };
    // Where each line that can be chosen is drawn.
    let lines: Vec<usize> = match view.projects(&pick.search.read(cx).value()) {
        Some(rows) => (rows.iter().enumerate())
            .filter(|(_, row)| row.spot().is_some())
            .map(|(ix, _)| ix)
            .collect(),
        None => (0..matches(view, pick, cx).tasks.len()).collect(),
    };
    let n = lines.len();
    if let Some(pick) = view.pick_mut()
        && n > 0
    {
        pick.cursor = (pick.cursor + if up { n - 1 } else { 1 }) % n;
        pick.scroll.scroll_to_item(lines[pick.cursor]);
        cx.notify();
    }
}

pub fn render<V: Chooser>(view: &V, pick: &Pick, cx: &mut Context<V>) -> Div {
    let lines = match view.projects(&pick.search.read(cx).value()) {
        Some(rows) => project_lines(rows, pick.cursor, cx),
        None => task_lines(view, pick, cx),
    };
    let list = div()
        .id("point-results")
        .flex()
        .flex_col()
        .max_h(px(300.))
        .overflow_y_scroll()
        .track_scroll(&pick.scroll)
        .children(lines);
    div()
        .flex()
        .flex_col()
        .gap_2()
        .child(Input::new(&pick.search).prefix(icon(AppIcon::Search, ICON)))
        .child(list)
}

fn task_lines<V: Chooser>(view: &V, pick: &Pick, cx: &mut Context<V>) -> Vec<AnyElement> {
    let found = matches(view, pick, cx);
    let (pin, last) = (prefs::point_pin(), prefs::point_task());
    let mut lines: Vec<AnyElement> = (found.tasks.into_iter().enumerate())
        .map(|(ix, task)| {
            let kept = (pin.as_deref(), last.as_deref());
            line(view, task, ix == pick.cursor, kept, cx).into_any_element()
        })
        .collect();
    if lines.is_empty() {
        lines.push(muted(view.no_task()).into_any_element());
    }
    if found.finished > 0 {
        lines.push(finished_switch(pick.finished, found.finished, cx).into_any_element());
    }
    lines
}

/// Lists the finished tasks too, or no longer. It says how many answer the search.
fn finished_switch<V: Chooser>(shown: bool, count: usize, cx: &mut Context<V>) -> Stateful<Div> {
    let (sign, label) = match shown {
        true => (AppIcon::DismissAlert, tr("ui.points.hide_finished")),
        false => (AppIcon::Preview, trn("ui.points.show_finished", count)),
    };
    low(button("point-finished", label, BtnKind::Ghost))
        .child(icon(sign, ICON_SMALL))
        .flex_none()
        .on_click(cx.listener(|view: &mut V, _, _, cx| {
            if let Some(pick) = view.pick_mut() {
                pick.finished = !pick.finished;
                pick.cursor = 0;
            }
            cx.notify();
        }))
}

fn project_lines<V: Chooser>(
    rows: Vec<ProjectRow>,
    cursor: usize,
    cx: &mut Context<V>,
) -> Vec<AnyElement> {
    if rows.is_empty() {
        let none = honeypot_view::quick_note::words().no_match;
        return vec![muted(SharedString::from(none)).into_any_element()];
    }
    let mut next = 0;
    let lines = rows.into_iter().enumerate().map(|(ix, row)| {
        let (mark, name, machine, spot) = match row {
            ProjectRow::Away(why) => {
                return project_line(ix, AppIcon::Unplug, why, None)
                    .text_color(c(theme::TEXT_SUBTLE))
                    .into_any_element();
            }
            ProjectRow::Project {
                spot,
                name,
                machine,
            } => (AppIcon::Folder, name, machine, spot),
            ProjectRow::NoProject(name) => (AppIcon::NoProject, name, None, Spot::default()),
        };
        let label = match &machine {
            Some(machine) => format!("{name} · {machine}"),
            None => name.clone(),
        };
        let on = next == cursor;
        next += 1;
        let line = focusable(
            project_line(ix, mark, name, machine)
                .cursor_pointer()
                .role(Role::Button)
                .aria_label(SharedString::from(label))
                .aria_selected(on)
                .hover(|s| s.bg(c(theme::SURFACE_MUTED))),
        );
        let line = if on {
            line.bg(c(theme::SURFACE_MUTED))
        } else {
            line
        };
        line.on_click(cx.listener(move |view: &mut V, _, window, cx| {
            view.choose_project(spot.clone(), window, cx);
        }))
        .into_any_element()
    });
    lines.collect()
}

/// A long name is cut, never the machine.
fn project_line(ix: usize, mark: AppIcon, name: String, machine: Option<String>) -> Stateful<Div> {
    div()
        .id(("point-project", ix))
        .flex()
        .flex_none()
        .items_center()
        .gap_2()
        .px_2()
        .py_1p5()
        .rounded(theme::radius_small())
        .child(
            div()
                .flex_none()
                .text_color(c(theme::TEXT_SUBTLE))
                .child(icon(mark, ICON_SMALL)),
        )
        .child(div().flex_1().min_w_0().truncate().child(name))
        .children(machine.map(row::meta))
}

fn line<V: Chooser>(
    view: &V,
    task: &BoardTask,
    on: bool,
    (pin, last): (Option<&str>, Option<&str>),
    cx: &mut Context<V>,
) -> Stateful<Div> {
    let id = task.id.clone();
    let pinned = pin == Some(id.as_str());
    let projects = task.projects.iter();
    let mut words: Vec<String> = projects
        .map(|project| view.store().at(&id).project_name(project))
        .collect();
    if pinned {
        words.push(tr("ui.points.pinned").to_string());
    }
    if is_finished(task) || is_landed(task) {
        words.push(tr("ui.board.say.done").to_string());
    }
    if last == Some(id.as_str()) {
        words.push(tr("ui.points.last").to_string());
    }
    let row = focusable(
        div()
            .id(SharedString::from(format!("point-to-{id}")))
            .flex()
            .flex_none()
            .items_center()
            .gap_2()
            .px_2()
            .py_1p5()
            .cursor_pointer()
            .rounded(theme::radius_small())
            .role(Role::Button)
            .aria_label(task.title.clone())
            .hover(|s| s.bg(c(theme::SURFACE_MUTED))),
    );
    let row = if on {
        row.bg(c(theme::SURFACE_MUTED))
    } else {
        row
    };
    let keep = pin_button(&id, pinned, cx);
    row.child(
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .child(div().truncate().child(task.title.clone()))
            .child(muted(words.join(" · ")).truncate()),
    )
    .child(keep)
    .on_click(cx.listener(move |view: &mut V, _, window, cx| {
        view.choose(id.clone(), window, cx);
    }))
}

/// Keeps a task first in this list.
fn pin_button<V: 'static>(task: &TaskId, pinned: bool, cx: &mut Context<V>) -> Stateful<Div> {
    let (sign, name) = if pinned {
        (AppIcon::Unpin, tr("ui.points.unpin"))
    } else {
        (AppIcon::Pin, tr("ui.points.pin"))
    };
    let task = task.to_string();
    icon_button(
        SharedString::from(format!("point-pin-{task}")),
        sign,
        name,
        IconBtnKind::Ghost,
    )
    .on_click(cx.listener(move |_, _, _, cx| {
        cx.stop_propagation();
        prefs::pin_point((!pinned).then(|| task.clone()));
        cx.notify();
    }))
}
