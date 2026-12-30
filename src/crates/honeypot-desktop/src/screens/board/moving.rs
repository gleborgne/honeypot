//! The cards that only tell how a task goes: the ones that go on without the human, and the
//! finished ones when the band asks for them.

use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use super::card_head::{frame, place, sentence, title_row};
use super::preview::previewed;
use super::{Drawn, chips, measure, notice};
use crate::app::Shell;
use crate::screens::cut_notice::{named, writing_icon};
use crate::screens::{machine_notice, row_actions, thread};
use honeypot_client::{Decision, DecisionBody};
use honeypot_core::AgentRef;
use honeypot_ui::components::*;
use honeypot_ui::i18n::tr;
use honeypot_ui::theme::{self, c};
use honeypot_view::board::{self, Group, Row, SayKind};
use honeypot_view::board_layout::{filled, moving_columns};

pub(super) fn grid(drawn: &Drawn, rows: &[Row], cx: &mut Context<Shell>) -> Div {
    let columns = filled(moving_columns(drawn.page), rows.len());
    let cards = rows
        .iter()
        .map(|row| previewed(card(drawn, row, cx), drawn, row, cx));
    div()
        .grid()
        .grid_cols(columns)
        .gap(px(14.))
        .children(cards.collect::<Vec<_>>())
}

fn card(drawn: &Drawn, row: &Row, cx: &mut Context<Shell>) -> Stateful<Div> {
    let (shell, task) = (drawn.shell, &row.task);
    let say = board::sentence(row, &drawn.scene);
    let faded = drawn.cut_for(&task.id).is_some();
    // How far it went is of no use once it is over.
    let moving = row.group == Group::Moving;
    let measure = board::measure(row).filter(|_| moving);
    let silent = shell.store.silent_place(&task.id);
    let alert = drawn.scene.alert(task);
    let alert = alert.filter(|_| say.kind == SayKind::Alert && silent.is_none());
    let circles = alert.is_some_and(board::is_circles);
    let buttons = alert.map(|alert| alert_buttons(row, alert, faded, cx));
    let group = SharedString::from(format!("board-card-{}", task.id));
    let pin = row_actions::pin_icon(shell, row, &group, cx);
    // Cards of one row are as high as the tallest: their bars stay on one line.
    let words = div()
        .flex()
        .flex_grow(1.)
        .items_start()
        .gap_3()
        .child(match shell.update.on_card(&task.id) {
            Some((_, Some(paused))) => div().flex_1().min_w_0().child(paused),
            _ => sentence(&say).flex_1(),
        })
        .children(buttons)
        .children(pin);
    let place = place(shell, row, cx);
    // Without a bar, the project starts the line of the small facts.
    let (bar, facts) = match &measure {
        Some(measure) => {
            let line = div()
                .flex()
                .items_center()
                .gap_3()
                .min_h(px(18.))
                .children(place)
                .child(measure::bar(measure, faded))
                .child(measure::words_going(measure));
            (Some(line), Vec::new())
        }
        None => (None, place),
    };
    frame(drawn, row)
        .group(group)
        .gap(px(11.))
        .px_5()
        .py_4()
        .when(circles, |card| {
            card.bg(c(theme::DANGER_BG))
                .border_color(c(theme::DANGER_BORDER))
        })
        .when(silent.is_none() && !circles, |card| {
            card.hover(|s| s.bg(c(theme::SURFACE_SOFT)))
        })
        .child(title_row(drawn, row, &say))
        .child(words)
        .children(board::synthesis::parallel(row).map(super::meta))
        .children(silent.and_then(machine_notice::last_news))
        .children(bar)
        .children(chips::line(drawn, row, &say, facts))
}

/// What can be done about an alert without leaving the Board: see the tries, write to the agent,
/// or hide it.
fn alert_buttons(row: &Row, alert: &Decision, cut: bool, cx: &mut Context<Shell>) -> Div {
    let task = &row.task.id;
    let opens = |what: &str, name: AppIcon, lines: Vec<SharedString>| {
        icon_button_lines(
            SharedString::from(format!("{what}-{task}")),
            name,
            lines,
            IconBtnKind::Ghost,
        )
    };
    let see = opens("tries", AppIcon::OpenTask, vec![tr("ui.board.alert.tries")]);
    let id = task.clone();
    let see = writing_icon(see, false, cx, move |this, window, cx| {
        this.open_task(&id, window, cx);
    });
    let agent = match &alert.body {
        DecisionBody::StuckAlert { agent, .. } => agent.clone().filter(|agent| !agent.is_empty()),
        _ => None,
    };
    // Which agent is not always known: there is then nobody to write to.
    let write = agent.map(|agent| {
        let (id, execution) = (task.clone(), alert.execution.clone());
        let to = AgentRef { execution, agent };
        let lines = named(tr("ui.board.alert.write"), cut);
        let button = opens("write", AppIcon::NavThread, lines);
        writing_icon(button, cut, cx, move |this, window, cx| {
            thread::open_to_write(this, &id, &to, window, cx);
        })
    });
    let lines = named(tr("ui.board.alert.hide"), cut);
    let alert = alert.clone();
    let hide = writing_icon(
        opens("hide", AppIcon::DismissAlert, lines),
        cut,
        cx,
        move |this, window, cx| notice::hide_alert(this, &alert, window, cx),
    );
    div()
        .flex()
        .flex_none()
        .gap_1()
        .mt(px(-4.))
        .mr(px(-6.))
        .mb(px(-4.))
        .child(see)
        .children(write)
        .child(hide)
}
