//! The points a launch takes along: ticked in the page of a task never started and in the launch
//! dialog. The ticks are those of the Points panel.

use gpui_kit::*;
use honeypot_core::{PointPromise, TaskId};

use super::{Draft, model, open, project_of};
use crate::app::Shell;
use crate::screens::description;
use honeypot_client::board::BoardTask;
use honeypot_ui::checkbox::checkbox;
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trn};
use honeypot_ui::theme::{self, c};

/// The points not sent yet that the human left ticked.
pub fn included(shell: &Shell, task: &TaskId) -> Vec<u64> {
    let Some(task) = shell.store.board_task(task) else {
        return Vec::new();
    };
    match shell.points.excluded.get(&task.id) {
        Some(excluded) => model::selected(task, excluded, PointPromise::NextBatch),
        None => model::selected(task, &Default::default(), PointPromise::NextBatch),
    }
}

/// Ticks or unticks a point.
pub(super) fn toggle(shell: &mut Shell, task: &TaskId, point: u64) {
    let excluded = shell.points.excluded.entry(task.clone()).or_default();
    if !excluded.remove(&point) {
        excluded.insert(point);
    }
}

/// Opens the panel on one point, to change it. Words being written there stay.
pub fn edit(
    shell: &mut Shell,
    task: &TaskId,
    point: u64,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    open(shell, Some(task.clone()), window, cx);
    let found = shell.store.board_task(task).and_then(|t| {
        let point = t.points.iter().find(|p| p.id == point)?;
        Some((point.text.clone(), point.review))
    });
    let st = &mut shell.points;
    let (Some((text, review)), Some(draft)) = (found, st.drafts.get_mut(task)) else {
        return;
    };
    if st.target.as_ref() != Some(task) || !draft.text.trim().is_empty() || draft.replaces.is_some()
    {
        return;
    }
    *draft = Draft {
        review,
        replaces: Some(point),
        ..Default::default()
    };
    st.text.set_value(text, window, cx);
    st.text.focus(window, cx);
}

/// The points still to send, each with its box; `None` when there is none.
pub fn list(shell: &Shell, task: &BoardTask, cx: &mut Context<Shell>) -> Option<Div> {
    let count = model::pending(task);
    if count == 0 {
        return None;
    }
    let ticked = included(shell, &task.id);
    let also = model::also_leaving(task, PointPromise::NextBatch);
    let free = model::ready(task).filter(|p| p.promised.is_none()).count();
    let project = project_of(task);
    let mut rows = div()
        .flex()
        .flex_col()
        .rounded(theme::radius())
        .border_1()
        .border_color(c(theme::BORDER));
    // A promised point leaves, or stays, whatever is ticked: it has no box.
    let pending = model::ready(task).filter(|p| p.promised.is_none());
    for (n, point) in pending.enumerate() {
        let (id, key) = (task.id.clone(), point.id);
        let on = ticked.contains(&key);
        let label = trn("ui.points.number", point.number);
        let tick = checkbox(SharedString::from(format!("take-point-{key}")), label, on).on_click(
            cx.listener(move |this, _, _, cx| {
                toggle(this, &id, key);
                cx.notify();
            }),
        );
        let id = task.id.clone();
        let edits = model::gestures(task, point).offers(model::PointGesture::Edit);
        let change = edits.then(|| {
            icon_button(
                SharedString::from(format!("change-point-{key}")),
                AppIcon::Edit,
                tr("ui.points.edit"),
                IconBtnKind::Ghost,
            )
            .on_click(cx.listener(move |this, _, window, cx| edit(this, &id, key, window, cx)))
        });
        let text = description::reading(
            shell,
            &format!("take-point-text-{key}"),
            &project,
            &task.id,
            &point.text,
            cx,
        );
        let text = if on { text } else { text.opacity(0.55) };
        let row = div()
            .flex()
            .flex_col()
            .flex_none()
            .gap_1()
            .px_3()
            .py_2()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(tick)
                    .children(change),
            )
            .child(div().pl(px(26.)).child(text));
        rows = rows.child(if n == 0 {
            row
        } else {
            row.border_t_1().border_color(c(theme::BORDER))
        });
    }
    let hint = if ticked.is_empty() {
        tr("ui.points.included_none")
    } else {
        trn("ui.points.included", ticked.len())
    };
    Some(
        div()
            .flex()
            .flex_col()
            .gap_2()
            .children((free > 0).then_some(rows))
            .children(also.map(|also| muted(format!("{}. {}", also.title, also.text))))
            .child(muted(hint)),
    )
}
