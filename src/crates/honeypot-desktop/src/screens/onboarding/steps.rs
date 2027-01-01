//! The frame of the pages of the guide: the bar, the steps on the side and the page itself.

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::header::logo;
use super::{Step, agents, error_line, is_running, leave, root_folder, tastes};
use crate::app::Shell;
use crate::window_bar::{SLIM, bar, still};
use honeypot_ui::components::*;
use honeypot_ui::honeycomb;
use honeypot_ui::i18n::{tr, trn};
use honeypot_ui::theme::{self, c};
use honeypot_ui::zones;

const SIDE: f32 = 280.;
/// Widest text of a page.
const PAGE: f32 = 840.;
/// The cells at the bottom of the steps, in the order they fill.
const COMB: [(f32, f32); 6] = [
    (20., 196.),
    (102., 196.),
    (184., 196.),
    (61., 125.),
    (-21., 125.),
    (20., 54.),
];
const COMB_RADIUS: f32 = 43.;
/// Under this height of the window, the cells would go under the steps.
const COMB_FROM: f32 = 720.;

const STEPS: [(Step, &str); 5] = [
    (Step::Agents, "ui.guide.step.agents"),
    (Step::Root, "ui.guide.step.root"),
    (Step::Projects, "ui.guide.step.projects"),
    (Step::Tastes, "ui.guide.step.tastes"),
    (Step::Ready, "ui.guide.step.ready"),
];

/// Puts a page in the frame.
pub(super) fn frame(
    shell: &Shell,
    content: Div,
    footer: Div,
    window: &Window,
    cx: &mut Context<Shell>,
) -> AnyElement {
    let step = shell.startup.step;
    // Opened again, or the folder is set: the rest can wait.
    let close = is_running(shell).then(|| {
        still(div()).flex_none().child(
            button("guide-leave", tr("ui.guide.leave"), BtnKind::Ghost)
                .border_color(transparent_black())
                .on_click(cx.listener(|shell, _, window, cx| leave(shell, window, cx))),
        )
    });
    // Before the folder is set there is no service: its silence is no problem to show.
    let problem = if is_running(shell) {
        crate::app::banner::render(&shell.store, cx)
    } else {
        let refused = shell.store.error.as_ref();
        refused.map(|problem| error_line(problem.text.clone()).mx_4())
    };
    let top = div()
        .flex()
        .items_center()
        .gap_3()
        .px_4()
        .child(logo())
        .child(div().flex_1())
        .children(close);
    let page = div()
        .flex()
        .flex_col()
        .gap(px(22.))
        .w_full()
        .max_w(px(PAGE))
        .px(px(40.))
        .pt(px(36.))
        .pb_6()
        .child(content.flex().flex_col().gap(px(22.)));
    let page = div()
        // Its own scroll for each page: the next one starts at its top.
        .id(SharedString::from(format!("guide-{step:?}")))
        .flex_1()
        .min_h_0()
        .overflow_y_scroll()
        .child(page);
    // The list of the steps does not move.
    let shows = std::mem::discriminant(&step);
    let panel = div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .bg(c(theme::SURFACE))
        .border_t_1()
        .border_l_1()
        .border_color(c(theme::BORDER))
        .rounded_tl(theme::radius_section())
        .child(zones::turning("guide-step", shows, theme::SURFACE, page))
        .child(
            footer
                .flex_none()
                .w_full()
                .max_w(px(PAGE))
                .px(px(40.))
                .pt_4()
                .pb_6(),
        );
    div()
        .size_full()
        .flex()
        .flex_col()
        .child(bar(SLIM, top))
        .children(problem)
        .child(
            div()
                .flex_1()
                .min_h_0()
                .flex()
                .child(side(shell, window, cx))
                .child(panel),
        )
        .into_any_element()
}

/// What was chosen at a step that is done.
fn summary(shell: &Shell, step: Step, cx: &App) -> Option<SharedString> {
    match step {
        Step::Agents => agents::summary(shell),
        Step::Root => root_folder::summary(shell, cx),
        Step::Projects => {
            let count = shell.store.projects.len();
            (count > 0).then(|| trn("ui.guide.projects.summary", count))
        }
        Step::Tastes => Some(tastes::summary(shell, cx)),
        Step::Welcome | Step::Ready => None,
    }
}

fn side(shell: &Shell, window: &Window, cx: &App) -> Div {
    let current = shell.startup.step;
    let steps = STEPS.iter().enumerate().map(|(i, (step, name))| {
        let done = *step < current;
        let now = *step == current;
        let last = i + 1 == STEPS.len();
        let line = (!last).then(|| {
            div().flex_1().w(px(2.)).bg(c(if done {
                theme::HONEY_DEEP
            } else {
                theme::HONEY_LINE
            }))
        });
        let label = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .pt(px(7.))
            .child(if now {
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(c(theme::TEXT))
                    .child(tr(name))
            } else {
                div()
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(c(theme::TEXT_STRONG_MUTED))
                    .child(tr(name))
            })
            .children(done.then(|| summary(shell, *step, cx)).flatten().map(|s| {
                div()
                    .pb_2()
                    .text_size(theme::text_meta())
                    .text_color(c(theme::TEXT_SUBTLE))
                    .child(s)
            }));
        div()
            .flex()
            .gap(px(14.))
            .when(!last, |row| row.min_h(px(74.)))
            .child(
                div()
                    .flex()
                    .flex_none()
                    .flex_col()
                    .items_center()
                    .gap(px(3.))
                    .child(mark(i + 1, done, now))
                    .children(line),
            )
            .child(label)
    });
    let filled = STEPS.iter().position(|(s, _)| *s == current);
    let comb = (f32::from(window.viewport_size().height) >= COMB_FROM)
        .then(|| comb(filled.map_or(0, |i| i + 2)));
    div()
        .relative()
        .flex_none()
        .w(px(SIDE))
        .h_full()
        .overflow_hidden()
        .children(comb)
        .child(
            div()
                .relative()
                .flex()
                .flex_col()
                .pt(px(40.))
                .pl_8()
                .pr(px(28.))
                .children(steps),
        )
}

/// The cell of a step: full of honey with a check once done.
fn mark(number: usize, done: bool, now: bool) -> Div {
    let cell = honeycomb::cell(17.)
        .text_size(theme::text_secondary())
        .font_weight(FontWeight::SEMIBOLD);
    let cell = if done {
        cell.child(honeycomb::shape(honeycomb::honey(), None))
            .child(icon_colored(AppIcon::Check, ICON, theme::ON_ACCENT))
    } else if now {
        cell.text_color(c(theme::SURFACE))
            .child(honeycomb::shape(c(theme::TEXT), None))
            .child(number.to_string())
    } else {
        cell.text_color(c(theme::TEXT_SUBTLE))
            .child(honeycomb::shape(
                c(theme::SURFACE),
                Some((1.5, c(theme::HONEY_EDGE))),
            ))
            .child(number.to_string())
    };
    div()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(36.))
        .child(cell)
}

/// The honeycomb that fills as the person goes on.
fn comb(full: usize) -> Div {
    let cells = COMB.iter().enumerate().map(|(i, at)| {
        let fill = if i < full {
            honeycomb::honey()
        } else {
            c(theme::HONEY_CELL).into()
        };
        let cell = honeycomb::cell(COMB_RADIUS - 3.).child(honeycomb::shape(fill, None));
        honeycomb::placed(cell, COMB_RADIUS - 3., *at)
    });
    div()
        .absolute()
        .left_0()
        .bottom_0()
        .w_full()
        .h(px(230.))
        .overflow_hidden()
        .children(cells)
}
