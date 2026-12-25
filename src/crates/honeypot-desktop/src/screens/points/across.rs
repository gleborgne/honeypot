//! "5 points to check" on the Board: one card per task, the same rows as in its tab.

use std::collections::HashMap;

use gpui_kit::*;

use super::Eyes;
use super::row::{self, Shape};
use crate::app::Shell;
use honeypot_client::board::BoardTask;
use honeypot_ui::components::*;
use honeypot_ui::theme::{self, c};
use honeypot_view::points as model;
use jiff::Timestamp;

const NARROW: f32 = 640.;

/// `tasks`: those the Board shows, each with the sign of its card.
pub fn render(
    shell: &Shell,
    tasks: Vec<(&BoardTask, Div)>,
    width: f32,
    cx: &mut Context<Shell>,
) -> Div {
    let check = model::to_check(tasks.iter().map(|(task, _)| *task), Timestamp::now());
    let mut signs: HashMap<_, _> = (tasks.into_iter())
        .map(|(task, sign)| (task.id.clone(), sign))
        .collect();
    let narrow = width < NARROW;
    let mut page = div()
        .flex()
        .flex_col()
        .gap_3()
        .w_full()
        .child(muted(check.hint));
    for of in check.tasks {
        let Some(eyes) = Eyes::of(shell, &of.task) else {
            continue;
        };
        let sight = eyes.sight(shell);
        let task = of.task.clone();
        let open = icon_button(
            SharedString::from(format!("points-of-{task}")),
            AppIcon::External,
            of.open.clone(),
            IconBtnKind::Ghost,
        )
        .on_click(cx.listener(move |shell, _, window, cx| {
            super::show(shell, &task, None, window, cx);
        }));
        let head = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_x(px(10.))
            .min_h(px(44.))
            .children(signs.remove(&of.task))
            .child(
                div()
                    .min_w_0()
                    .text_size(theme::text_lead())
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(of.title.clone()),
            )
            .children((!of.project.is_empty()).then(|| {
                div()
                    .font_family(theme::mono())
                    .text_size(theme::text_meta())
                    .text_color(c(theme::TEXT_SUBTLE))
                    .child(of.project.clone())
            }))
            .child(div().flex_1())
            .child(row::meta(of.count.clone()))
            .child(open);
        let shape = Shape {
            narrow,
            beside: None,
        };
        let rows: Vec<_> = (of.rows.iter())
            .map(|row| {
                let row = row::render(shell, &sight, row, shape, cx);
                row.border_t_1().border_color(c(theme::BORDER))
            })
            .collect();
        page = page.child(
            // Two tasks may both have a point 3.
            div()
                .id(SharedString::from(format!("points-to-check-{}", of.task)))
                .flex()
                .flex_col()
                .px(px(18.))
                .pt(px(6.))
                .pb_2()
                .rounded(theme::radius_section())
                .border_1()
                .border_color(c(theme::BORDER))
                .bg(c(theme::SURFACE))
                .child(head)
                .children(rows),
        );
    }
    page
}
