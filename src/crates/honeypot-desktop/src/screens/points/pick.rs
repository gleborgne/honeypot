//! The task a note goes to, chosen in the card of the note.

use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::*;
use honeypot_core::TaskId;

use super::{model, quick};
use crate::app::Shell;
use crate::prefs;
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

pub fn open(window: &mut Window, cx: &mut Context<Shell>) -> Pick {
    let search = cx.new(|cx| InputState::new(window, cx).placeholder(tr("ui.points.search")));
    search.update(cx, |field, cx| field.focus(window, cx));
    cx.subscribe_in(
        &search,
        window,
        |shell: &mut Shell, _, event: &InputEvent, window, cx| match event {
            InputEvent::Change => {
                if let Some(pick) = picked_from(shell) {
                    pick.cursor = 0;
                }
                cx.notify();
            }
            InputEvent::PressEnter { .. } => {
                let Some(pick) = shell.points.note.as_ref().and_then(|n| n.pick.as_ref()) else {
                    return;
                };
                let tasks = matches(shell, pick, cx);
                let task = tasks.get(pick.cursor).map(|task| task.id.clone());
                if let Some(task) = task {
                    quick::into(shell, task, window, cx);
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

fn picked_from(shell: &mut Shell) -> Option<&mut Pick> {
    shell.points.note.as_mut()?.pick.as_mut()
}

fn matches<'a>(shell: &'a Shell, pick: &Pick, cx: &App) -> Vec<&'a BoardTask> {
    model::destinations(
        &shell.store.board,
        &pick.search.read(cx).value(),
        shell.points.last.as_ref(),
        prefs::point_pin().as_deref(),
        |task, project| shell.store.at(task).project_name(project),
    )
}

/// The arrows walk the tasks, not the text.
pub fn picking(shell: &Shell) -> bool {
    let note = shell.points.note.as_ref();
    note.is_some_and(|note| note.pick.is_some())
}

pub fn step(shell: &mut Shell, up: bool, cx: &mut Context<Shell>) {
    let Some(pick) = shell.points.note.as_ref().and_then(|n| n.pick.as_ref()) else {
        return;
    };
    let n = matches(shell, pick, cx).len();
    if let Some(pick) = picked_from(shell)
        && n > 0
    {
        pick.cursor = (pick.cursor + if up { n - 1 } else { 1 }) % n;
        pick.scroll.scroll_to_item(pick.cursor);
        cx.notify();
    }
}

pub fn render(shell: &Shell, pick: &Pick, cx: &mut Context<Shell>) -> Div {
    let tasks = matches(shell, pick, cx);
    let none = tasks.is_empty().then(|| muted(tr("ui.points.none")));
    let pin = prefs::point_pin();
    let rows: Vec<_> = (tasks.into_iter().enumerate())
        .map(|(ix, task)| line(shell, task, ix == pick.cursor, pin.as_deref(), cx))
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

fn line(
    shell: &Shell,
    task: &BoardTask,
    on: bool,
    pin: Option<&str>,
    cx: &mut Context<Shell>,
) -> Stateful<Div> {
    let id = task.id.clone();
    let pinned = pin == Some(id.as_str());
    let projects = task.projects.iter();
    let mut words: Vec<String> = projects
        .map(|project| shell.store.at(&id).project_name(project))
        .collect();
    if pinned {
        words.push(tr("ui.points.pinned").to_string());
    }
    if shell.points.last.as_ref() == Some(&id) {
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
    .on_click(cx.listener(move |shell, _, window, cx| {
        quick::into(shell, id.clone(), window, cx);
    }))
}

/// Keeps a task first in this list.
fn pin_button(task: &TaskId, pinned: bool, cx: &mut Context<Shell>) -> Stateful<Div> {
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
