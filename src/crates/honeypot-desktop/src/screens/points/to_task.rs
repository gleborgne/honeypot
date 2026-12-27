//! "New task" with the ticked points: its name is asked, no agent starts.

use std::sync::Arc;

use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::*;
use honeypot_core::TaskId;

use super::notice::{Told, tell};
use crate::app::Shell;
use crate::dictation;
use crate::screens::{catalog_kit::field, description};
use honeypot_ui::components::*;
use honeypot_view::points::{self as model, Done, ToTaskForm};

pub struct ToTask {
    task: TaskId,
    form: ToTaskForm,
    name: Entity<InputState>,
}

pub fn open(
    shell: &mut Shell,
    task: &TaskId,
    ids: &[u64],
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    let card = shell.store.board_task(task);
    let Some(form) = card.and_then(|card| model::to_task_form(card, ids)) else {
        return;
    };
    let name = cx.new(|cx| InputState::new(window, cx).placeholder(form.placeholder.clone()));
    name.update(cx, |name, cx| name.focus(window, cx));
    cx.subscribe_in(
        &name,
        window,
        |shell: &mut Shell, _, event: &InputEvent, window, cx| match event {
            InputEvent::PressEnter { .. } => create(shell, window, cx),
            InputEvent::Change => cx.notify(),
            _ => {}
        },
    )
    .detach();
    shell.points.to_task = Some(ToTask {
        task: task.clone(),
        form,
        name,
    });
    cx.notify();
}

fn create(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    if shell.points.busy {
        return;
    }
    let Some(asked) = &shell.points.to_task else {
        return;
    };
    let name = model::task_title(&asked.name.read(cx).value());
    let (task, ids) = (asked.task.clone(), asked.form.ids.clone());
    let count = ids.len();
    let of = task.clone();
    shell.points.busy = true;
    description::spawn_on(
        Arc::clone(&shell.store.at(&task).client),
        window,
        cx,
        move |client| client.points_to_task(&of, &ids, name.as_deref()),
        move |shell, result, window, cx| {
            shell.points.busy = false;
            shell.points.to_task = None;
            match result {
                Ok(created) => {
                    shell.points.checked.remove(&task);
                    let (text, open) = model::moved_to_task(count);
                    let done = Done { text, undo: None };
                    tell(
                        shell,
                        Told::new(&task, done).opens(open, created),
                        window,
                        cx,
                    );
                }
                Err(error) => shell.store.error = Some(error.into()),
            }
            cx.notify();
        },
    );
    cx.notify();
}

pub fn render(shell: &Shell, cx: &mut Context<Shell>) -> Option<AnyElement> {
    let asked = shell.points.to_task.as_ref()?;
    let busy = shell.points.busy;
    let form = &asked.form;
    let close =
        dialog_close("points-task-close", !busy).on_click(cx.listener(|shell, _, _, cx| {
            shell.points.close();
            cx.notify();
        }));
    let cancel = button("points-task-cancel", form.cancel.clone(), BtnKind::Ghost).on_click(
        cx.listener(|shell, _, _, cx| {
            shell.points.close();
            cx.notify();
        }),
    );
    let create = button("points-task-create", form.create.clone(), BtnKind::Primary);
    let create = if busy {
        disabled_primary(create)
    } else {
        create.on_click(cx.listener(|shell, _, window, cx| self::create(shell, window, cx)))
    };
    let panel = modal_panel(480.)
        .child(dialog_title(form.title.clone(), close))
        .child(field(
            form.name.clone().into(),
            None,
            dictation::beside(
                &asked.name,
                Input::new(&asked.name).aria_label(form.name.clone()),
                cx,
            ),
        ))
        .child(muted(form.detail.clone()))
        .child(
            div()
                .flex()
                .justify_end()
                .gap_2()
                .child(cancel)
                .child(create),
        );
    Some(modal("points-task", panel))
}
