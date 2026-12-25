//! The points of the human on the first page: the ones to do by name, the handled ones folded. A
//! click shows the whole text and where the agents are with it.

use gpui_kit::*;
use honeypot_core::projection::PointView;
use honeypot_core::{AgentRef, ItemStatus};
use jiff::Timestamp;

use super::documents::item_sign;
use super::home_state::Part;
use super::home_status::Place;
use super::side_rows::{self, Said};
use crate::app::Shell;
use crate::screens::close_task::project_of;
use crate::screens::{description, points};
use honeypot_client::board::BoardTask;
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trn};
use honeypot_view::points as model;
use honeypot_view::tabs::Tab;
use honeypot_view::thread::{excerpt, points_count};

/// How far the text of a point is from the left of its line.
const INDENT: f32 = 26.;

/// `None` for a closed task without points. Without points, only the button to add one.
pub(super) fn section(shell: &Shell, task: &BoardTask, cx: &mut Context<Shell>) -> Option<Div> {
    if task.points.is_empty() {
        return points::entry(task, cx).map(|button| div().flex().flex_col().child(button));
    }
    let open = task.closed_at.is_none();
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
        .into_any_element()
    });
    let (handled, left): (Vec<_>, Vec<_>) = (task.points.iter())
        .filter(|point| !point.item.title.trim().is_empty() || !point.text.trim().is_empty())
        .partition(|point| point.state.is_closed());
    let left: Vec<_> = left.iter().map(|p| row(shell, task, p, open, cx)).collect();
    let fold = (!handled.is_empty()).then(|| {
        let title = trn("ui.home.points.fold", handled.len());
        side_rows::fold(shell, Part::PointsDone, title, None, cx)
    });
    let whole = shell.thread.home().open.contains(&Part::PointsDone);
    let handled: Vec<_> = (handled.iter().filter(|_| whole))
        .map(|point| row(shell, task, point, open, cx))
        .collect();
    // The panel shows them before anything starts.
    let waiting = model::pending(task);
    let id = task.id.clone();
    let prepare = (open && waiting > 0).then(|| {
        let prepare = low(button(
            "prepare-points",
            trn("ui.points.prepare", waiting),
            BtnKind::Secondary,
        ))
        .on_click(cx.listener(move |this, _, window, cx| {
            points::open(this, Some(id.clone()), window, cx);
        }));
        div().flex().pt_1().child(prepare)
    });
    let heading = side_rows::heading(
        tr("ui.home.points"),
        points_count(task),
        add.into_iter().collect(),
    );
    Some(
        side_rows::section(heading)
            .children(left)
            .children(fold)
            .children(handled)
            .children(prepare),
    )
}

/// Shows these points, whole, in the column or in the band.
pub(super) fn show(shell: &mut Shell, numbers: &[u32], cx: &mut Context<Shell>) {
    let Some(task) = shell.thread.task.clone() else {
        return;
    };
    let points = shell.store.board_task(&task).map(|task| &task.points);
    let named = points.into_iter().flatten();
    let named: Vec<u64> = named
        .filter(|point| numbers.contains(&point.number))
        .map(|point| point.id)
        .collect();
    for id in named {
        shell.thread.open_points.insert((task.clone(), id));
    }
    shell.thread.home_mut().open.insert(Part::PointsDone);
    let page = shell.thread.page_mut(&Tab::Home);
    page.show_request = true;
    page.side_scroll
        .scroll_to_top_of_item(Place::Points as usize);
    cx.notify();
}

fn row(
    shell: &Shell,
    task: &BoardTask,
    point: &PointView,
    open: bool,
    cx: &mut Context<Shell>,
) -> Div {
    let key = (task.id.clone(), point.id);
    let whole = shell.thread.open_points.contains(&key);
    let (sign, color) = item_sign(point.item.status);
    let state = model::state_word(point.state);
    let said = Said {
        title: format!("{}. {}", point.number, excerpt(&point.item.title)).into(),
        when: state.into(),
        ..Said::default()
    };
    let head = side_rows::opening(
        SharedString::from(format!("point-{}", point.id)),
        icon_colored(sign, ICON, color),
        said,
        cx,
        {
            let key = key.clone();
            move |shell, _, cx| {
                let open = &mut shell.thread.open_points;
                if !open.remove(&key) {
                    open.insert(key.clone());
                }
                cx.notify();
            }
        },
    )
    .aria_expanded(whole);
    let line = div().flex().flex_col().min_w_0().child(head);
    let at_work = at_work(shell, point.item.status, point.item.agent.as_ref())
        .map(|lines| lines.pl(px(INDENT)));
    if !whole {
        return line.children(at_work);
    }
    let edits = model::gestures(task, point).offers(model::PointGesture::Edit);
    let edit = (open && edits).then(|| {
        let (id, number) = key;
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
    let text = description::reading(
        shell,
        &format!("point-text-{}", point.id),
        &project_of(task),
        &task.id,
        &point.text,
        cx,
    );
    let body = div()
        .flex()
        .items_start()
        .gap_2()
        .pl(px(INDENT))
        .pb_2()
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .gap_1()
                .child(text)
                .children(
                    model::note(point).map(|note| muted(SharedString::from(note.to_owned()))),
                ),
        )
        .children(edit);
    line.child(body).children(at_work)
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
