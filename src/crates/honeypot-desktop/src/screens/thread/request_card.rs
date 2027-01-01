use std::collections::HashMap;

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use honeypot_core::PlanStatus;
use honeypot_core::projection::requests::Evidence;
use honeypot_ui::components::*;
use honeypot_ui::i18n::tr;
use honeypot_ui::theme::{self, c};
use honeypot_view::thread::request_standing::{
    RequestStage, RequestStanding, StepLink, evidence_words,
};

use super::home_status::column_title;
use crate::app::Shell;

#[derive(Default)]
pub(super) struct Folds {
    steps: Option<bool>,
    history: bool,
    rows: HashMap<StepLink, Option<Result<Vec<Evidence>, ()>>>,
}

pub(super) fn card(
    shell: &Shell,
    view: &RequestStanding,
    wide: bool,
    cx: &mut Context<Shell>,
) -> Div {
    let folds = &shell.thread.home().request_folds;
    let steps_open = folds.steps.unwrap_or(wide);
    let history_open = folds.history;
    let head = div()
        .flex()
        .gap_2()
        .items_center()
        .justify_between()
        .child(column_title(view.title.clone().into()))
        .child(muted(view.when.clone()));
    let lines = view.lines.iter().enumerate().map(|(index, (label, text))| {
        let detail = (index == 2).then_some(view.now_detail.as_ref()).flatten();
        let value = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .child(
                div()
                    .when(index == 2 && view.running, |line| {
                        line.text_color(c(theme::WRITE))
                            .font_weight(FontWeight::SEMIBOLD)
                    })
                    .when(index == 3 && view.waiting, |line| {
                        line.bg(c(theme::YOUR_TURN_BG))
                            .rounded(theme::radius_small())
                            .px_1()
                    })
                    .line_clamp(if wide { 4 } else { 2 })
                    .text_ellipsis()
                    .child(text.clone()),
            )
            .children(detail.map(|text| muted(text.clone())));
        div()
            .flex()
            .gap_3()
            .items_start()
            .child(first_line(muted(label.clone())).w(px(86.)))
            .child(value)
    });
    let groups = view.team.iter().map(|(name, line)| {
        div()
            .border_t_1()
            .border_color(c(theme::BORDER))
            .py_2()
            .child(div().font_weight(FontWeight::MEDIUM).child(name.clone()))
            .child(muted(line.clone()))
    });
    let mut body = div()
        .flex()
        .flex_col()
        .gap_3()
        .p_4()
        .bg(c(theme::SURFACE))
        .border_1()
        .border_color(c(theme::BORDER))
        .rounded(theme::radius())
        .child(head)
        .children(lines)
        .children(groups);
    if let Some(title) = &view.stages {
        body = body.child(fold(
            "request-stages",
            title,
            steps_open,
            cx,
            move |shell, _, cx| {
                shell.thread.home_mut().request_folds.steps = Some(!steps_open);
                cx.notify();
            },
        ));
        let rows = steps_open.then(|| {
            let rows = div().flex().flex_col().gap_1().children(
                view.steps
                    .iter()
                    .map(|step| stage(shell, step, cx))
                    .collect::<Vec<_>>(),
            );
            fold_body("request-stage-scroll", rows, wide)
        });
        body = body.child((shell.veils).unfolding("stages-unfold", theme::SURFACE, rows));
    }
    if let Some(title) = &view.history {
        body = body.child(fold(
            "request-history",
            title,
            history_open,
            cx,
            move |shell, _, cx| {
                shell.thread.home_mut().request_folds.history = !history_open;
                cx.notify();
            },
        ));
        let rows = history_open.then(|| {
            let rows = div().children(view.earlier.iter().map(|(request, detail, result)| {
                div()
                    .border_t_1()
                    .border_color(c(theme::BORDER))
                    .py_2()
                    .child(div().child(request.clone()))
                    .child(muted(detail.clone()))
                    .children((!result.is_empty()).then(|| muted(result.clone())))
            }));
            fold_body("request-history-scroll", rows, wide)
        });
        body = body.child((shell.veils).unfolding("history-unfolds", theme::SURFACE, rows));
    }
    body
}

fn fold_body(id: &'static str, rows: Div, wide: bool) -> Stateful<Div> {
    rows.id(id)
        .when(!wide, |rows| rows.max_h(px(190.)).overflow_y_scroll())
}

fn fold(
    id: impl Into<ElementId>,
    title: &str,
    open: bool,
    cx: &mut Context<Shell>,
    act: impl Fn(&mut Shell, &mut Window, &mut Context<Shell>) + 'static,
) -> Stateful<Div> {
    let sign = icon_colored(chevron(open), ICON_SMALL, theme::TEXT_SUBTLE);
    clickable(
        div()
            .flex()
            .items_center()
            .justify_between()
            .gap_2()
            .min_h(px(36.))
            .border_t_1()
            .border_color(c(theme::BORDER))
            .child(
                div()
                    .min_w_0()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(title.to_owned()),
            )
            .child(sign),
        id,
        title,
        open,
    )
    .on_click(cx.listener(move |shell, _, window, cx| act(shell, window, cx)))
}

fn chevron(open: bool) -> AppIcon {
    if open {
        AppIcon::ChevronUp
    } else {
        AppIcon::ChevronDown
    }
}

fn clickable(row: Div, id: impl Into<ElementId>, name: &str, open: bool) -> Stateful<Div> {
    focusable(
        row.id(id)
            .role(Role::Button)
            .aria_label(name.to_owned())
            .aria_expanded(open)
            .cursor_pointer()
            .hover(|row| row.bg(c(theme::SURFACE_MUTED))),
    )
}

/// Side of the mark of a step.
const MARK: f32 = 22.;

/// On the first line of what is next to it, however long that is.
fn first_line(child: impl IntoElement) -> Div {
    div()
        .flex()
        .flex_none()
        .items_center()
        .h(px(26.))
        .child(child)
}

fn stage(shell: &Shell, step: &RequestStage, cx: &mut Context<Shell>) -> Div {
    let state = step
        .link
        .as_ref()
        .and_then(|link| shell.thread.home().request_folds.rows.get(link));
    let open = state.is_some();
    let active = step.marker == "•";
    let ink = match step.status {
        PlanStatus::Completed => theme::SUCCESS,
        PlanStatus::InProgress if active => theme::WRITE,
        _ => theme::TEXT_SUBTLE,
    };
    let marker = div()
        .size(px(MARK))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded_full()
        .text_size(theme::text_meta())
        .text_color(c(ink))
        .map(|circle| match step.status {
            PlanStatus::Completed => {
                circle
                    .bg(c(theme::SUCCESS_BG))
                    .child(icon_colored(AppIcon::Check, 14., ink))
            }
            _ if active => circle
                .border_2()
                .border_color(c(ink))
                .child(div().size(px(8.)).rounded_full().bg(c(ink))),
            _ => circle
                .border_1()
                .border_color(c(theme::BORDER_STRONG))
                .child(step.marker.clone()),
        })
        .when(step.marker == "?", |circle| {
            circle.bg(c(theme::YOUR_TURN_BG))
        });
    let row = div()
        .flex()
        .items_start()
        .gap_3()
        .px_2()
        .py_2()
        .rounded(theme::radius_small())
        .when(active, |row| row.bg(c(theme::RUNNING_BG)))
        .child(first_line(marker))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .font_weight(FontWeight::MEDIUM)
                        .child(step.title.clone()),
                )
                .children(step.detail.as_ref().map(|text| muted(text.clone()))),
        )
        .children(
            step.duration
                .as_ref()
                .map(|time| first_line(muted(time.clone()))),
        );
    // The marks line up with the words of the card, the ground of a row goes past them.
    let wrapper = div().mx(px(-8.));
    let Some(link) = &step.link else {
        return wrapper.child(row);
    };
    let id = SharedString::from(format!(
        "request-stage-{}-{}-{}",
        link.agent.execution, link.agent.agent, link.seq
    ));
    let link = link.clone();
    let button = clickable(
        row.child(first_line(icon_colored(
            chevron(open),
            ICON_SMALL,
            theme::TEXT_SUBTLE,
        ))),
        id,
        &step.title,
        open,
    )
    .on_click(cx.listener(move |shell, _, window, cx| toggle(shell, &link, window, cx)));
    wrapper.child(button).children(state.map(|result| {
        match result {
            None => super::home_state::busy_line("request-evidence", tr("ui.project.loading")),
            Some(Ok(rows)) if rows.is_empty() => muted(tr("ui.requests.evidence_empty")),
            Some(Err(())) => muted(tr("ui.requests.evidence_failed")),
            Some(Ok(rows)) => div()
                .flex()
                .flex_col()
                .gap_2()
                .pl(px(8. + MARK + 12.))
                .pr_2()
                .pb_2()
                .children(
                    rows.iter()
                        .cloned()
                        .map(evidence_words)
                        .map(|(label, text)| div().child(muted(label)).child(div().child(text))),
                ),
        }
    }))
}

fn toggle(shell: &mut Shell, link: &StepLink, window: &mut Window, cx: &mut Context<Shell>) {
    let Some(task) = shell.thread.task.clone() else {
        return;
    };
    let rows = &mut shell.thread.home_mut().request_folds.rows;
    if rows.remove(link).is_some() {
        cx.notify();
        return;
    }
    rows.insert(link.clone(), None);
    let asked = task.clone();
    let link = link.clone();
    let job = link.clone();
    shell.call_to(
        shell.machine_of(&task),
        window,
        cx,
        move |client| Ok(client.request_step(&asked, &job.agent, job.seq)),
        move |shell, result, _, cx| {
            if let Some(home) = shell.thread.home_of(&task)
                && let Some(place) = home.request_folds.rows.get_mut(&link)
            {
                *place = Some(result.map_err(|_| ()));
            }
            cx.notify();
        },
    );
    cx.notify();
}
