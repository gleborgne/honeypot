//! The task a note goes to, chosen in the card of the note: the one of the app, or the small
//! window opened from anywhere.

use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::*;
use honeypot_core::TaskId;

use super::{model, quick};
use crate::app::Shell;
use crate::prefs;
use crate::store::Store;
use honeypot_client::board::BoardTask;
use honeypot_ui::components::*;
use honeypot_ui::i18n::tr;
use honeypot_ui::theme::{self, c};

/// The list of the tasks, open in the card.
pub struct Pick {
    search: Entity<InputState>,
    cursor: usize,
    scroll: ScrollHandle,
}

/// The view that shows the list.
pub trait Chooser: Sized + 'static {
    fn pick(&self) -> Option<&Pick>;
    fn pick_mut(&mut self) -> Option<&mut Pick>;
    /// Where the tasks are read.
    fn store(&self) -> &Store;
    /// The task listed first.
    fn last(&self) -> Option<&TaskId>;
    fn choose(&mut self, task: TaskId, window: &mut Window, cx: &mut Context<Self>);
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

    fn last(&self) -> Option<&TaskId> {
        self.points.last.as_ref()
    }

    fn choose(&mut self, task: TaskId, window: &mut Window, cx: &mut Context<Self>) {
        quick::into(self, task, window, cx);
    }
}

pub fn open<V: Chooser>(window: &mut Window, cx: &mut Context<V>) -> Pick {
    let search = cx.new(|cx| InputState::new(window, cx).placeholder(tr("ui.points.search")));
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
            InputEvent::PressEnter { .. } => {
                let Some(pick) = view.pick() else {
                    return;
                };
                let tasks = matches(view, pick, cx);
                let task = tasks.get(pick.cursor).map(|task| task.id.clone());
                if let Some(task) = task {
                    view.choose(task, window, cx);
                }
            }
            _ => {}
        },
    )
    .detach();
    Pick {
        search,
        cursor: 0,
        scroll: ScrollHandle::new(),
    }
}

fn matches<'a, V: Chooser>(view: &'a V, pick: &Pick, cx: &App) -> Vec<&'a BoardTask> {
    model::destinations(
        &view.store().board,
        &pick.search.read(cx).value(),
        view.last(),
        prefs::point_pin().as_deref(),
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
    let n = matches(view, pick, cx).len();
    if let Some(pick) = view.pick_mut()
        && n > 0
    {
        pick.cursor = (pick.cursor + if up { n - 1 } else { 1 }) % n;
        pick.scroll.scroll_to_item(pick.cursor);
        cx.notify();
    }
}

pub fn render<V: Chooser>(view: &V, pick: &Pick, cx: &mut Context<V>) -> Div {
    let tasks = matches(view, pick, cx);
    let none = tasks.is_empty().then(|| muted(tr("ui.points.none")));
    let pin = prefs::point_pin();
    let rows: Vec<_> = (tasks.into_iter().enumerate())
        .map(|(ix, task)| line(view, task, ix == pick.cursor, pin.as_deref(), cx))
        .collect();
    let list = div()
        .id("point-results")
        .flex()
        .flex_col()
        .max_h(px(300.))
        .overflow_y_scroll()
        .track_scroll(&pick.scroll)
        .children(none)
        .children(rows);
    div()
        .flex()
        .flex_col()
        .gap_2()
        .child(Input::new(&pick.search).prefix(icon(AppIcon::Search, ICON)))
        .child(list)
}

fn line<V: Chooser>(
    view: &V,
    task: &BoardTask,
    on: bool,
    pin: Option<&str>,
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
    if view.last() == Some(&id) {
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
