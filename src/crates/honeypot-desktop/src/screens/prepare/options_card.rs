//! The options of a task: schedule, dependencies, work mode, repositories.

use gpui_kit::component::input::Input;
use gpui_kit::*;
use honeypot_core::ExecutionStatus;

use super::launching::{plan, repos};
use super::{block, criteria};
use crate::app::Shell;
use honeypot_client::board::BoardTask;
use honeypot_client::*;
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trn};
use honeypot_ui::theme::{self, c};
use honeypot_view::viewmodel;

/// Tasks shown under the search of "wait for another task".
const DEPENDS_SHOWN: usize = 6;

// ---------------------------------------------------------------- render

pub(super) fn label(text: SharedString) -> Div {
    div()
        .text_size(px(theme::TEXT_BODY))
        .font_weight(FontWeight::SEMIBOLD)
        .child(text)
}

fn planning(shell: &Shell, task: &BoardTask, cx: &mut Context<Shell>) -> Div {
    let form_task = task.clone();
    let mut column = div().flex().flex_col().gap_2();
    if let Some(planned) = &task.scheduled {
        let id = task.id.clone();
        column = column.child(
            div()
                .flex()
                .items_center()
                .gap_1()
                .child(icon(AppIcon::Schedule, ICON_SMALL))
                .child(div().px_1().child(viewmodel::scheduled_when(planned.at)))
                .child(
                    icon_button(
                        "prepare-unschedule",
                        AppIcon::Close,
                        tr("ui.prepare.unplan"),
                        IconBtnKind::Ghost,
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        let id = id.clone();
                        this.call(
                            window,
                            cx,
                            move |client| client.unschedule_task(&id),
                            |_, (), _, _| {},
                        );
                    })),
                ),
        );
    }
    column.child(
        div()
            .flex()
            .items_center()
            .gap_2()
            .child(
                div()
                    .w(px(240.))
                    .child(Input::new(&shell.prepare.when).aria_label(tr("ui.prepare.plan"))),
            )
            .child(
                button("prepare-plan", tr("ui.prepare.plan_go"), BtnKind::Secondary).on_click(
                    cx.listener(move |this, _, window, cx| plan(this, &form_task, window, cx)),
                ),
            ),
    )
}

fn depends(shell: &Shell, task: &BoardTask, cx: &mut Context<Shell>) -> Div {
    let mut column = div().flex().flex_col().gap_2();
    for on in &task.depends_on {
        let title = shell
            .store
            .board_task(on)
            .map_or_else(|| on.to_string(), |t| t.title.clone());
        let (id, on) = (task.id.clone(), on.clone());
        column = column.child(
            div()
                .flex()
                .items_center()
                .gap_1()
                .child(div().min_w_0().truncate().child(title))
                .child(
                    icon_button(
                        SharedString::from(format!("dep-clear-{on}")),
                        AppIcon::Close,
                        tr("ui.new_task.depends_clear"),
                        IconBtnKind::Ghost,
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        let (id, on) = (id.clone(), on.clone());
                        this.call(
                            window,
                            cx,
                            move |client| client.remove_dependency(&id, &on),
                            |_, (), _, _| {},
                        );
                    })),
                ),
        );
    }
    let search = &shell.prepare.dep_search;
    let query = search.read(cx).value().trim().to_lowercase();
    column = column.child(
        div()
            .max_w(px(420.))
            .child(Input::new(search).prefix(icon_colored(
                AppIcon::Search,
                ICON,
                theme::TEXT_SUBTLE,
            ))),
    );
    // The whole list says nothing useful before a word is typed.
    if query.is_empty() {
        return column;
    }
    let found: Vec<&BoardTask> = shell
        .store
        .board
        .iter()
        .filter(|t| {
            t.id != task.id
                && t.closed_at.is_none()
                && t.status != Some(ExecutionStatus::Succeeded)
                && !task.depends_on.contains(&t.id)
                && t.title.to_lowercase().contains(&query)
        })
        .collect();
    let mut list = div().flex().flex_col();
    for other in found.iter().take(DEPENDS_SHOWN) {
        let (id, on) = (task.id.clone(), other.id.clone());
        list = list.child(
            focusable(
                div()
                    .id(SharedString::from(format!("dep-{on}")))
                    .flex()
                    .items_center()
                    .px_2()
                    .py_1()
                    .rounded(theme::radius_small())
                    .cursor_pointer()
                    .role(Role::Button)
                    .aria_label(other.title.clone())
                    .hover(|s| s.bg(c(theme::SURFACE_MUTED))),
            )
            .child(div().min_w_0().truncate().child(other.title.clone()))
            .on_click(cx.listener(move |this, _, window, cx| {
                let search = this.prepare.dep_search.clone();
                search.update(cx, |i, cx| i.set_value("", window, cx));
                let (id, on) = (id.clone(), on.clone());
                this.call(
                    window,
                    cx,
                    move |client| client.add_dependency(&id, &on),
                    |_, (), _, _| {},
                );
            })),
        );
    }
    if found.is_empty() {
        list = list.child(muted(tr("ui.new_task.depends_empty")));
    } else if found.len() > DEPENDS_SHOWN {
        list = list.child(muted(trn(
            "ui.new_task.depends_more",
            found.len() - DEPENDS_SHOWN,
        )));
    }
    column.child(list)
}

fn work_mode(shell: &Shell, cx: &mut Context<Shell>) -> Div {
    let mut row = div().flex().flex_wrap().gap_2();
    for (id, key, value) in [
        ("mode-worktree", "ui.mode.worktree", WorkMode::Worktree),
        (
            "mode-branch",
            "ui.mode.current_branch",
            WorkMode::CurrentBranch,
        ),
    ] {
        row = row.child(
            choice(id, tr(key), shell.prepare.mode == value).on_click(cx.listener(
                move |this, _, _, cx| {
                    this.prepare.mode = value;
                    cx.notify();
                },
            )),
        );
    }
    row
}

fn repo_choice(shell: &Shell, all: &[String], cx: &mut Context<Shell>) -> Div {
    let mut row = div().flex().flex_wrap().gap_2();
    let kept = all.len()
        - all
            .iter()
            .filter(|r| shell.prepare.without.contains(*r))
            .count();
    for repo in all {
        let on = !shell.prepare.without.contains(repo);
        let repo = repo.clone();
        row = row.child(
            choice(SharedString::from(format!("repo-{repo}")), repo.clone(), on).on_click(
                cx.listener(move |this, _, _, cx| {
                    let without = &mut this.prepare.without;
                    // The last one stays: a run works somewhere.
                    if !without.remove(&repo) && kept > 1 {
                        without.insert(repo.clone());
                    }
                    cx.notify();
                }),
            ),
        );
    }
    row
}

pub(super) fn options_card(shell: &Shell, task: &BoardTask, cx: &mut Context<Shell>) -> Div {
    let open = shell.prepare.options_open;
    let mark = if open {
        AppIcon::ChevronDown
    } else {
        AppIcon::ChevronRight
    };
    let head = focusable(
        div()
            .id("prepare-options")
            .flex()
            .items_center()
            .gap_2()
            .px_6()
            .py_4()
            .cursor_pointer()
            .role(Role::Button)
            .aria_label(tr("ui.prepare.options"))
            .aria_expanded(open),
    )
    .on_click(cx.listener(|this, _, _, cx| {
        this.prepare.options_open = !this.prepare.options_open;
        cx.notify();
    }))
    .child(icon(mark, ICON_SMALL))
    .child(label(tr("ui.prepare.options")))
    .child(
        div()
            .flex_1()
            .min_w_0()
            .truncate()
            .child(muted(tr("ui.prepare.options_hint"))),
    );
    let mut view = card().rounded(theme::radius_section()).child(head);
    if !open {
        return view;
    }
    let all = repos(shell, task);
    let mut body = div()
        .flex()
        .flex_col()
        .gap(px(22.))
        .px_6()
        .pb_6()
        .child(block("ui.prepare.plan", planning(shell, task, cx)))
        .child(block("ui.prepare.depends", depends(shell, task, cx)))
        .child(block("ui.prepare.criteria", criteria(shell)))
        .child(block("ui.prepare.mode", work_mode(shell, cx)));
    if all.len() > 1 {
        body = body.child(block("ui.prepare.repos", repo_choice(shell, &all, cx)));
    }
    if let Some(ticket) = task.ticket_url.clone() {
        let url = ticket.clone();
        body = body.child(block(
            "ui.calm.sheet.ticket",
            div()
                .id("prepare-ticket")
                .text_color(c(theme::LINK))
                .cursor_pointer()
                .child(ticket)
                .on_click(move |_, _, _| {
                    let _ = crate::opener::open_url(&url);
                }),
        ));
    }
    view = view.child(body);
    view
}
