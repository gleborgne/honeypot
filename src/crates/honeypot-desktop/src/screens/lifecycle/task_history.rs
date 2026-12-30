//! The task's description and its executions, in the side panel.

use gpui_kit::*;
use honeypot_core::ExecutionId;

use super::open_result;
use crate::app::{Route, Shell};
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trf};
use honeypot_ui::theme::{self, c};
use honeypot_view::viewmodel::{self};

// ---------------------------------------------------------------- side panel

/// The task's description, success criteria and ticket.
pub fn task_section(shell: &Shell, cx: &mut Context<Shell>) -> Div {
    let mut section = div()
        .flex()
        .flex_col()
        .gap_2()
        .child(section_label(tr("ui.lifecycle.task.title")));
    let Some(info) = shell.cockpit.life.info.as_ref() else {
        return section;
    };
    section = section.child(if info.description.trim().is_empty() {
        muted(tr("ui.lifecycle.task.no_description"))
    } else {
        div()
            .text_size(theme::text_secondary())
            // The images show in the Description tab; a summary keeps the words.
            .child(honeypot_client::description::without_images(
                &info.description,
            ))
    });
    if !info.criteria.is_empty() {
        section = section.child(
            div()
                .text_size(theme::text_meta())
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(c(theme::TEXT_SUBTLE))
                .child(tr("ui.lifecycle.task.criteria")),
        );
        for criterion in &info.criteria {
            section = section.child(
                div()
                    .flex()
                    .gap_1p5()
                    .text_size(theme::text_secondary())
                    .child(bullet())
                    .child(div().flex_1().min_w_0().child(criterion.clone())),
            );
        }
    }
    if let Some(ticket) = info.ticket.clone() {
        let link = ticket.starts_with("http://") || ticket.starts_with("https://");
        let mut row = div()
            .id("open-ticket")
            .text_size(theme::text_meta())
            .font_weight(FontWeight::MEDIUM)
            .text_color(c(theme::LINK))
            .child(if link {
                tr("ui.lifecycle.task.ticket").to_string()
            } else {
                ticket.clone()
            });
        if link {
            row = focusable(row)
                .role(Role::Link)
                .aria_label(tr("ui.lifecycle.task.ticket"))
                .rounded(theme::radius_tiny())
                .cursor_pointer()
                .hover(|s| s.text_color(c(theme::LINK_HOVER)))
                .on_click(cx.listener(move |this, _, _, cx| {
                    open_result(this, crate::opener::open_url(&ticket));
                    cx.notify();
                }));
        }
        section = section.child(row);
    }
    section
}

/// Every execution of the task, newest first; a click reads an older one.
pub fn history_section(shell: &Shell, current: &ExecutionId, cx: &mut Context<Shell>) -> Div {
    let mut section = div()
        .flex()
        .flex_col()
        .gap_1()
        .child(section_label(tr("ui.lifecycle.history.title")));
    let Some(info) = shell.cockpit.life.info.as_ref() else {
        return section;
    };
    let total = info.executions.len();
    for (ix, run) in info.executions.iter().enumerate() {
        let latest = ix == 0;
        let selected = &run.id == current;
        let status = match run.status {
            Some(status) => tr(viewmodel::status_label_key(status)).to_string(),
            None => tr("ui.lifecycle.history.unknown_status").to_string(),
        };
        let dot = run.status.map(|s| viewmodel::status_colors(s).2);
        let mut title = trf(
            "ui.lifecycle.history.run",
            &[("n", (total - ix).to_string())],
        )
        .to_string();
        if latest {
            title = format!("{title} · {}", tr("ui.lifecycle.history.latest"));
        }
        let id = run.id.clone();
        let mut row = focusable(div().id(SharedString::from(format!("run-{}", run.id))))
            .role(Role::Button)
            .aria_label(title.clone())
            .border_1()
            .border_color(transparent_black())
            .flex()
            .gap_2()
            .px_2()
            .py(px(6.))
            .rounded(theme::radius_small())
            .cursor_pointer()
            .hover(|s| s.bg(c(theme::SURFACE_MUTED)))
            .on_click(cx.listener(move |this, _, window, cx| {
                // Read on its own page, which says it is an older one.
                if this.route != Route::Cockpit {
                    this.go(Route::Cockpit, window, cx);
                }
                this.cockpit.life.viewing = (!latest).then(|| id.clone());
                this.cockpit.life.confirm = None;
                this.cockpit.reload(&mut this.store);
                cx.notify();
            }))
            .child(div().mt(px(5.)).child(status_dot(dot)))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .min_w_0()
                    .child(
                        div()
                            .text_size(theme::text_secondary())
                            .font_weight(FontWeight::MEDIUM)
                            .child(title),
                    )
                    .child(
                        div()
                            .text_size(theme::text_meta())
                            .text_color(c(theme::TEXT_SUBTLE))
                            .child(viewmodel::join_meta([
                                status,
                                honeypot_view::board::launcher_name(&run.orchestration).to_owned(),
                                viewmodel::format_age(run.minutes_ago),
                            ])),
                    ),
            );
        if selected {
            row = row.bg(c(theme::SURFACE)).border_color(c(theme::BORDER));
        }
        section = section.child(row);
    }
    section
}
