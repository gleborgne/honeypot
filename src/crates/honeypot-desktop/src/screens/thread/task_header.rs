//! The header of the open task: title, progress, actions on its run, tabs.

use gpui_kit::*;

use super::panel_parts::{SIDE, segment_line};
use super::{Panel, open_panel};
use crate::app::{Route, Shell};
use crate::screens::board::{mono_label, projects_text};
use crate::screens::lifecycle;
use honeypot_ui::components::*;
use honeypot_ui::i18n::tr;
use honeypot_ui::theme::{self, c};
use honeypot_view::board::Row;
use honeypot_view::thread::{self as model};

/// The title of the task, where it stands, what the human can do on its run, and the two tabs.
pub(super) fn task_header(
    shell: &Shell,
    row: &Row,
    agents_hidden: bool,
    cx: &mut Context<Shell>,
) -> Div {
    let task = &row.task;
    let title = div()
        .flex()
        .items_center()
        .gap_3()
        .children(agents_hidden.then(|| {
            square_button(
                "agents-show",
                AppIcon::PanelShow,
                vec![tr("ui.thread.agents.show")],
                SquareKind::Ghost,
            )
            .on_click(cx.listener(|this, _, _, cx| {
                this.thread.agents_shown = Some(true);
                cx.notify();
            }))
        }))
        .child(
            div()
                .flex()
                .flex_1()
                .min_w_0()
                .items_baseline()
                .gap_3()
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_size(px(22.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(task.title.clone()),
                )
                .child(mono_label(projects_text(task)).flex_shrink_0()),
        )
        .children(actions(shell, row, cx));
    let segments = model::task_segments(row);
    let bar = if segments.is_empty() {
        div()
            .w(px(200.))
            .child(progress_bar(row.done, theme::SUCCESS))
    } else {
        segment_line(&segments, 34., false)
    };
    let progress = div()
        .flex()
        .items_center()
        .gap(px(18.))
        .child(
            div()
                .flex_none()
                .text_size(px(17.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(row.progress.clone()),
        )
        .children(task.progress.is_some().then_some(bar))
        .child(
            div()
                .min_w_0()
                .truncate()
                .text_color(c(theme::TEXT_STRONG_MUTED))
                .child(model::task_summary(row)),
        );
    let description = shell.thread.panel == Panel::Description;
    div()
        .flex()
        .flex_none()
        .flex_col()
        .gap(px(10.))
        .pt_5()
        .px(px(SIDE))
        .border_b_1()
        .border_color(c(theme::BORDER))
        .child(title)
        .child(progress)
        .child(
            div()
                .flex()
                .gap_3()
                .mb(px(-1.))
                .child(
                    panel_tab("tab-talk", tr("ui.thread.tab.talk"), !description)
                        .on_click(cx.listener(|this, _, _, cx| open_panel(this, Panel::Talk, cx))),
                )
                .child(
                    panel_tab(
                        "tab-description",
                        tr("ui.thread.tab.description"),
                        description,
                    )
                    .on_click(
                        cx.listener(|this, _, _, cx| open_panel(this, Panel::Description, cx)),
                    ),
                ),
        )
}

pub(super) fn panel_tab(id: &'static str, label: SharedString, selected: bool) -> Stateful<Div> {
    tab(id, label, selected)
        .px(px(2.))
        .mr_3()
        .text_size(px(15.))
}

/// What the human can do on the run, then "the technical details".
pub(super) fn actions(shell: &Shell, row: &Row, cx: &mut Context<Shell>) -> Option<Div> {
    let mut bar = div().flex().flex_none().items_center().gap_2();
    if row.task.closed_at.is_some() {
        let (project, task) = (
            row.task
                .project()
                .cloned()
                .unwrap_or_else(|| honeypot_client::api::NO_PROJECT.into()),
            row.task.id.clone(),
        );
        return Some(
            bar.child(
                button_with_icon(
                    "reopen-task",
                    AppIcon::Reopen,
                    tr("ui.icons.reopen"),
                    BtnKind::Secondary,
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    crate::screens::close_task::reopen(
                        this,
                        project.clone(),
                        task.clone(),
                        window,
                        cx,
                    );
                })),
            ),
        );
    }
    let card = shell.store.task(&row.task.id)?;
    if let Some(exec) = &shell.cockpit.exec {
        bar = bar.child(lifecycle::action_bar(shell, card, exec, true, cx));
    }
    Some(
        bar.child(
            square_button(
                "open-details",
                AppIcon::PanelDetails,
                vec![tr("ui.thread.details")],
                SquareKind::Outline,
            )
            .on_click(cx.listener(|this, _, window, cx| this.go(Route::Cockpit, window, cx))),
        ),
    )
}
