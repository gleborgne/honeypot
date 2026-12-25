//! The points of the human on the first page: the ones to do by name. A click opens the tab
//! "Points" on the one asked for: the gestures are there only.

use gpui_kit::*;
use honeypot_core::projection::PointView;
use honeypot_core::{AgentRef, ItemStatus};
use jiff::Timestamp;

use super::documents::item_sign;
use super::side_rows::{self, Said};
use crate::app::Shell;
use crate::screens::points;
use honeypot_client::board::BoardTask;
use honeypot_ui::components::*;
use honeypot_ui::i18n::tr;
use honeypot_view::points::{self as model, PointKey};
use honeypot_view::thread::{excerpt, points_count};

/// How far the text of a point is from the left of its line.
const INDENT: f32 = 26.;

/// `None` for a closed task without points. Without points, only the button to add one.
pub(super) fn section(shell: &Shell, task: &BoardTask, cx: &mut Context<Shell>) -> Option<Div> {
    if task.points.is_empty() {
        return points::entry(task, cx).map(|button| div().flex().flex_col().child(button));
    }
    let id = task.id.clone();
    let add = (task.closed_at.is_none()).then(|| {
        icon_button(
            "add-point",
            AppIcon::Plus,
            tr("ui.points.add"),
            IconBtnKind::Ghost,
        )
        .on_click(cx.listener(move |this, _, window, cx| {
            points::note_at(this, Some(id.clone()), None, window, cx);
        }))
        .into_any_element()
    });
    let left = task.points.iter().filter(|point| {
        let said = !point.item.title.trim().is_empty() || !point.text.trim().is_empty();
        said && !point.state.is_closed()
    });
    let left: Vec<_> = left.map(|point| row(shell, task, point, cx)).collect();
    let id = task.id.clone();
    let all = low(button(
        "open-points",
        tr("ui.home.points.all"),
        BtnKind::Secondary,
    ))
    .on_click(cx.listener(move |this, _, window, cx| {
        points::show(this, &id, None, window, cx);
    }));
    let heading = side_rows::heading(
        tr("ui.home.points"),
        points_count(task),
        add.into_iter().collect(),
    );
    Some(
        side_rows::section(heading)
            .children(left)
            .child(div().flex().pt_1().child(all)),
    )
}

/// Opens the first of these points in the tab.
pub(super) fn show(
    shell: &mut Shell,
    numbers: &[u32],
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    let Some(task) = shell.thread.task.clone() else {
        return;
    };
    let all = shell.store.board_task(&task).map(|task| &task.points);
    let mut all = all.into_iter().flatten();
    let named = all.find(|point| numbers.contains(&point.number));
    let named = named.map(|point| PointKey::Shared(point.id));
    points::show(shell, &task, named, window, cx);
}

fn row(shell: &Shell, task: &BoardTask, point: &PointView, cx: &mut Context<Shell>) -> Div {
    let (sign, color) = item_sign(point.item.status);
    let said = Said {
        title: format!("{}. {}", point.number, excerpt(&point.item.title)).into(),
        when: model::state_word(point.state).into(),
        ..Said::default()
    };
    let (id, key) = (task.id.clone(), PointKey::Shared(point.id));
    let head = side_rows::opening(
        SharedString::from(format!("point-{}", point.id)),
        icon_colored(sign, ICON, color),
        said,
        cx,
        move |shell, window, cx| points::show(shell, &id, Some(key.clone()), window, cx),
    );
    let at_work = at_work(shell, point.item.status, point.item.agent.as_ref())
        .map(|lines| lines.pl(px(INDENT)));
    let line = div().flex().flex_col().min_w_0().child(head);
    line.children(at_work)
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
