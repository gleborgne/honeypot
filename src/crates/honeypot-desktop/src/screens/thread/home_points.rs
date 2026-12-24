//! The points of the human in "The request": each one with where the agents are with it.

use gpui_kit::*;
use honeypot_core::projection::TaskPoint;
use honeypot_core::{AgentRef, ItemStatus};
use jiff::Timestamp;

use super::documents::item_sign;
use super::home_status::column_title;
use crate::app::Shell;
use crate::screens::close_task::project_of;
use crate::screens::{description, points};
use honeypot_client::board::BoardTask;
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trf, trn};
use honeypot_ui::theme::{self, c};
use honeypot_view::points as model;

/// `None` for a closed task without points. Without points, only the button to add one.
pub(super) fn section(shell: &Shell, task: &BoardTask, cx: &mut Context<Shell>) -> Option<Div> {
    if task.points.is_empty() {
        return points::entry(task, cx).map(|button| div().flex().flex_col().child(button));
    }
    let open = task.closed_at.is_none();
    let (handled, total) = model::handled(task);
    let count = trf(
        "ui.thread.items.handled",
        &[("done", handled.to_string()), ("total", total.to_string())],
    );
    let id = task.id.clone();
    let add = open.then(|| {
        icon_button(
            "add-point",
            AppIcon::Plus,
            tr("ui.points.add"),
            IconBtnKind::Ghost,
        )
        .on_click(cx.listener(move |this, _, window, cx| {
            points::open(this, Some(id.clone()), window, cx);
        }))
    });
    let mut rows = div()
        .flex()
        .flex_col()
        .rounded(theme::radius())
        .border_1()
        .border_color(c(theme::BORDER));
    for (n, point) in task.points.iter().enumerate() {
        let row = row(shell, task, point, open, cx);
        rows = rows.child(if n == 0 {
            row
        } else {
            row.border_t_1().border_color(c(theme::BORDER))
        });
    }
    // The panel shows them before anything starts.
    let waiting = model::pending(task);
    let id = task.id.clone();
    let prepare = (open && waiting > 0).then(|| {
        button(
            "prepare-points",
            trn("ui.points.prepare", waiting),
            BtnKind::Secondary,
        )
        .on_click(cx.listener(move |this, _, window, cx| {
            points::open(this, Some(id.clone()), window, cx);
        }))
    });
    Some(
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(column_title(tr("ui.points.title")))
                    .child(muted(count).flex_1())
                    .children(add),
            )
            .child(rows)
            .children(prepare),
    )
}

fn row(
    shell: &Shell,
    task: &BoardTask,
    point: &TaskPoint,
    open: bool,
    cx: &mut Context<Shell>,
) -> Div {
    let key = (task.id.clone(), point.id);
    let folds = point.item.status.is_handled();
    let whole = !folds || shell.thread.open_points.contains(&key);
    let (sign, color) = item_sign(point.item.status);
    let state = tr(model::state_key(point));
    let edit = (open && point.is_waiting()).then(|| {
        let (id, number) = key.clone();
        icon_button(
            SharedString::from(format!("edit-point-{number}")),
            AppIcon::Edit,
            tr("ui.points.edit"),
            IconBtnKind::Ghost,
        )
        .on_click(cx.listener(move |this, _, window, cx| {
            points::edit(this, &id, number, window, cx);
        }))
    });
    let title: AnyElement = if folds {
        let label = format!("{}, {state}", point.item.title);
        focusable(
            div()
                .id(SharedString::from(format!("point-{}", point.id)))
                .flex_1()
                .min_w_0()
                .truncate()
                .cursor_pointer()
                .role(Role::Button)
                .aria_label(label)
                .aria_expanded(whole)
                .hover(|s| s.underline())
                .on_click(cx.listener(move |this, _, _, cx| {
                    let open = &mut this.thread.open_points;
                    if !open.remove(&key) {
                        open.insert(key.clone());
                    }
                    cx.notify();
                })),
        )
        .child(point.item.title.clone())
        .into_any_element()
    } else {
        div().flex_1().min_w_0().into_any_element()
    };
    let text = whole.then(|| {
        description::reading(
            shell,
            &format!("point-text-{}", point.id),
            &project_of(task),
            &task.id,
            &point.text,
            cx,
        )
    });
    let head = div()
        .flex()
        .items_center()
        .gap_2()
        .min_h(px(28.))
        .child(icon_colored(sign, ICON, color));
    // A point to do starts with its state, then all of its text; a handled one with its name.
    let head = if folds {
        head.child(title).child(muted(state).flex_none())
    } else {
        head.child(muted(state)).child(title).children(edit)
    };
    div()
        .flex()
        .flex_col()
        .gap_1()
        .min_w_0()
        .px_3()
        .py_2()
        .child(head)
        .children(text.map(|text| div().min_w_0().pl(px(26.)).child(text)))
        .children(model::note(point).map(|note| {
            div()
                .min_w_0()
                .pl(px(26.))
                .child(muted(SharedString::from(note.to_owned())))
        }))
        .children(
            at_work(shell, point.item.status, point.item.agent.as_ref())
                .map(|lines| lines.pl(px(26.))),
        )
}

/// Under what an agent handles now: its last action and its silence, even when it says nothing.
pub(super) fn at_work(shell: &Shell, status: ItemStatus, agent: Option<&AgentRef>) -> Option<Div> {
    let agent = agent.filter(|_| status == ItemStatus::Doing)?;
    let lines = honeypot_view::thread::at_work(&shell.thread.runs, agent, Timestamp::now());
    (!lines.is_empty()).then(|| {
        let lines = lines.into_iter().map(|line| muted(line).truncate());
        div().flex().flex_col().min_w_0().children(lines)
    })
}
