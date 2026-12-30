//! The band under the list, once a point is ticked: who gets them, and the other ways.

use std::collections::HashSet;
use std::sync::Arc;

use gpui_kit::*;
use honeypot_core::TaskId;

use super::notice::{Told, tell};
use super::row::meta;
use super::to_task;
use crate::app::Shell;
use crate::screens::launch::LaunchDialog;
use crate::screens::pickers::{self, Menu};
use crate::screens::{cut_notice, description};
use honeypot_ui::components::*;
use honeypot_ui::theme::{self, c};
use honeypot_view::points::{self as model, Band, Sight, Way};

const INNER: f32 = 832.;
const SIDE: f32 = 24.;
const MENU: f32 = 350.;
/// Under it, the buttons go under the words.
const NARROW: f32 = 620.;

pub fn render(
    shell: &Shell,
    sight: &Sight<'_>,
    width: f32,
    cx: &mut Context<Shell>,
) -> Option<Div> {
    let task = &sight.task.id;
    let checked = shell.points.checked.get(task)?;
    let band = model::band(sight.task, checked, sight.route)?;
    let cut = shell.store.cut_for(task).is_some();
    let words = div()
        .flex()
        .flex_wrap()
        .flex_1()
        .min_w_0()
        .items_baseline()
        .gap_x(px(10.))
        .child(
            div()
                .flex_none()
                .font_weight(FontWeight::SEMIBOLD)
                .child(band.count.clone()),
        )
        .child(
            div()
                .min_w_0()
                .text_size(theme::text_secondary())
                .text_color(c(theme::TEXT_SUBTLE))
                .child(band.detail.clone()),
        );
    let of = task.clone();
    let uncheck = card_button(button(
        "points-uncheck",
        band.uncheck.clone(),
        BtnKind::Ghost,
    ))
    .on_click(cx.listener(move |shell, _, _, cx| {
        shell.points.checked.remove(&of);
        cx.notify();
    }));
    let (of, ids, way) = (task.clone(), band.ids.clone(), band.way.clone());
    let main = card_button(button_with_icon(
        "points-send",
        band.icon,
        band.button.clone(),
        BtnKind::Primary,
    ));
    let main = cut_notice::writing_main(main, cut || shell.points.busy, cx, move |shell, w, cx| {
        go(shell, &of, &ids, &way, w, cx);
    });
    let buttons = div()
        .flex()
        .flex_none()
        .items_center()
        .gap(px(6.))
        .child(uncheck)
        .child(main)
        .child(ways(shell, task, &band, cx));
    let inner = div()
        .flex()
        .items_center()
        .gap_x_3()
        .gap_y_2()
        .w_full()
        .max_w(px(INNER))
        .mx_auto()
        .child(words);
    let inner = if width < NARROW {
        inner
            .flex_col()
            .items_stretch()
            .child(buttons.justify_end())
    } else {
        inner.child(buttons)
    };
    Some(
        div()
            .flex_none()
            .px(px(SIDE))
            .py_3()
            .border_t_1()
            .border_color(c(theme::BORDER))
            .bg(c(theme::SURFACE_SOFT))
            .child(inner),
    )
}

/// The chevron and its menu, over the band.
fn ways(shell: &Shell, task: &TaskId, band: &Band, cx: &mut Context<Shell>) -> Div {
    let open = shell.open_menu == Some(Menu::PointWays);
    let chevron = card_square(
        square_button(
            "points-ways",
            AppIcon::ChevronDown,
            vec![band.other.clone().into()],
            SquareKind::Ghost,
        )
        .border_1()
        .border_color(c(theme::BORDER_STRONG))
        .bg(c(theme::SURFACE)),
    )
    .on_click(cx.listener(|shell, _, _, cx| pickers::toggle(shell, Menu::PointWays, cx)));
    let list = open.then(|| {
        let rows: Vec<_> = (band.choices.iter().enumerate())
            .map(|(n, choice)| {
                let (of, ids, way) = (task.clone(), band.ids.clone(), choice.way.clone());
                let row = pickers::choice_row(
                    SharedString::from(format!("points-way-{n}")),
                    choice.icon,
                    choice.label.clone(),
                    Some(choice.detail.clone()),
                )
                .on_click(cx.listener(move |shell, _, window, cx| {
                    go(shell, &of, &ids, &way, window, cx);
                }));
                if n == 0 {
                    row.bg(c(theme::SURFACE_MUTED))
                } else {
                    row
                }
            })
            .collect();
        let list = pickers::menu_box("points-ways-menu")
            .role(Role::Menu)
            .w(px(MENU))
            .children(rows);
        div().absolute().right_0().top(px(-6.)).child(deferred(
            anchored()
                .anchor(Anchor::BottomRight)
                .snap_to_window_with_margin(px(8.))
                .child(list),
        ))
    });
    div().relative().child(chevron).children(list)
}

/// Gives one point alone, the way of the button of the band.
pub fn send_one(
    shell: &mut Shell,
    task: &TaskId,
    id: u64,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    let read = shell.points.read.get(task);
    let route = read.and_then(|read| read.route.as_ref());
    let band = (shell.store.board_task(task))
        .and_then(|card| model::band(card, &HashSet::from([id]), route));
    if let Some(band) = band {
        go(shell, task, &band.ids, &band.way, window, cx);
    }
}

/// Gives the points this way.
fn go(
    shell: &mut Shell,
    task: &TaskId,
    ids: &[u64],
    way: &Way,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    shell.open_menu = None;
    cx.notify();
    if shell.points.busy {
        return;
    }
    let (of, sent) = (task.clone(), ids.to_vec());
    let client = Arc::clone(&shell.store.at(task).client);
    match way.clone() {
        Way::Agent(agent) => {
            shell.points.busy = true;
            description::spawn_on(
                client,
                window,
                cx,
                move |client| {
                    let route = client.send_points(&of, &sent, Some(&agent))?;
                    let done = model::sent(&sent, &route);
                    Ok((of, sent, done))
                },
                given,
            );
        }
        Way::Promise(when) => {
            shell.points.busy = true;
            let before = shell.store.board_task(task).cloned();
            description::spawn_on(
                client,
                window,
                cx,
                move |client| {
                    client.promise_points(&of, &sent, Some(when))?;
                    let done = model::promised(before.as_ref(), &sent, when);
                    Ok((of, sent, done))
                },
                given,
            );
        }
        // The launch says what leaves with it: those ticked here, and no other.
        Way::Launch => {
            let Some(card) = shell.store.board_task(task) else {
                return;
            };
            let others = model::ready(card)
                .map(|p| p.id)
                .filter(|id| !ids.contains(id));
            let others = others.collect();
            shell.points.excluded.insert(task.clone(), others);
            shell.launch = Some(LaunchDialog::for_task(task, &shell.store));
        }
        Way::NewTask => to_task::open(shell, task, ids, window, cx),
    }
}

fn given(
    shell: &mut Shell,
    result: honeypot_client::ClientResult<(TaskId, Vec<u64>, model::Done)>,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    shell.points.busy = false;
    match result {
        Ok((task, sent, done)) => {
            // Those that did not leave stay ticked.
            if let Some(checked) = shell.points.checked.get_mut(&task) {
                checked.retain(|id| !sent.contains(id));
            }
            tell(shell, Told::new(&task, done), window, cx);
        }
        Err(error) => shell.store.error = Some(error.into()),
    }
    cx.notify();
}

/// "Also leaving: points 3 and 8, kept for your review".
pub fn also(also: &model::AlsoLeaving) -> Div {
    div()
        .flex()
        .flex_wrap()
        .gap_x_2()
        .child(
            div()
                .text_size(theme::text_meta())
                .font_weight(FontWeight::SEMIBOLD)
                .child(also.title.clone()),
        )
        .child(meta(also.text.clone()))
}
