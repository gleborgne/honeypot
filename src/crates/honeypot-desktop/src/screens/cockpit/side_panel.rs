//! The right column, with the folders where the agents work.

use gpui_kit::*;

use crate::app::Shell;
use crate::screens::lifecycle::{self};
use honeypot_client::*;
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trf};
use honeypot_ui::theme::{self, c};
use honeypot_view::viewmodel::{self};

// ---------------------------------------------------------------- right column

pub(super) fn side_panel(
    shell: &mut Shell,
    exec: &ExecutionView,
    width: Pixels,
    cx: &mut Context<Shell>,
) -> impl IntoElement {
    let mut panel = div()
        .id("side-panel")
        .flex()
        .flex_col()
        .gap_3()
        .flex_none()
        .w(width)
        .h_full()
        .p_4()
        .border_l_1()
        .border_color(c(theme::BORDER))
        .overflow_y_scroll();
    panel = panel
        .child(lifecycle::task_section(shell, cx))
        .child(lifecycle::history_section(shell, &exec.id, cx))
        .child(facts(shell, exec, cx));
    panel
}

/// How often each agent said where it is: the measure that tells whether the rule is followed.
fn tracking_section(shell: &Shell, exec: &ExecutionView) -> Option<Div> {
    let run = (shell.thread.runs.iter()).find(|run| run.execution == exec.id)?;
    let rows = honeypot_view::thread::tracking(run);
    (!rows.is_empty()).then(|| {
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(section_label(tr("ui.thread.tracking")))
            .children(rows.into_iter().map(|(name, count)| {
                div()
                    .flex()
                    .flex_col()
                    .min_w_0()
                    .child(
                        div()
                            .truncate()
                            .text_size(theme::text_secondary())
                            .child(name),
                    )
                    .child(muted(count))
            }))
    })
}

/// The next decision, the folders, the news of the agents and the checkpoints of a run.
pub(super) fn facts(shell: &Shell, exec: &ExecutionView, cx: &mut Context<Shell>) -> Div {
    let mut panel = div().flex().flex_col().gap_3();
    let older = shell.cockpit.life.viewing.is_some();
    if let Some(next) = &exec.next_decision {
        panel = panel.child(
            div()
                .flex()
                .flex_col()
                .gap_1()
                .p_3()
                .rounded(theme::radius())
                .bg(c(theme::SURFACE_SOFT))
                .border_1()
                .border_color(c(theme::BORDER))
                // Neutral until it is the user's turn: the accent is kept for "your turn".
                .child(section_label_icon(
                    AppIcon::HumanGate,
                    tr("ui.cockpit.next_decision"),
                ))
                .child(div().text_size(theme::text_secondary()).child(trf(
                    "ui.cockpit.next_decision_body",
                    &[
                        ("step", next.step.to_string()),
                        ("minutes", next.in_minutes.to_string()),
                    ],
                ))),
        );
    }
    let here = shell.open_machine().is_none();
    panel = panel.children(workdirs_section(exec, here, cx));
    panel = panel.children(tracking_section(shell, exec));
    panel = panel.child(section_label(tr("ui.cockpit.checkpoints")));
    if exec.checkpoints.is_empty() {
        panel = panel.child(muted(tr("ui.cockpit.no_checkpoints")));
    }
    for checkpoint in &exec.checkpoints {
        let id = checkpoint.id.clone();
        let label = viewmodel::checkpoint_label(&checkpoint.label);
        let (steps, files) =
            viewmodel::rewind_cost(&checkpoint.label, &exec.steps, &shell.cockpit.entries);
        let cost = viewmodel::rewind_text(steps, files);
        panel = panel.child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .pl_2()
                .pr_1()
                .py_1p5()
                .rounded(theme::radius_small())
                .border_1()
                .border_color(c(theme::BORDER))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .text_size(theme::text_secondary())
                                .font_weight(FontWeight::MEDIUM)
                                .child(viewmodel::checkpoint_label(&checkpoint.label)),
                        )
                        .child(
                            div()
                                .text_size(theme::text_meta())
                                .text_color(c(theme::TEXT_SUBTLE))
                                .child(viewmodel::join_meta([
                                    viewmodel::format_age(checkpoint.minutes_ago),
                                    viewmodel::rewind_undoes(steps, files).unwrap_or_default(),
                                ])),
                        ),
                )
                .children((!older).then(|| {
                    icon_button(
                        SharedString::from(format!("goback-{}", checkpoint.id)),
                        AppIcon::Rollback,
                        cost.clone(),
                        IconBtnKind::Ghost,
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        lifecycle::ask_rewind(this, id.clone(), label.clone(), cx)
                    }))
                })),
        );
    }
    panel
}

/// Where the agents work (worktree or repository), with a button to open the folder. `here`: the
/// folders are on this computer.
fn workdirs_section(exec: &ExecutionView, here: bool, cx: &mut Context<Shell>) -> Option<Div> {
    if exec.workdirs.is_empty() {
        return None;
    }
    let mut section = div().flex().flex_col().gap_1().child(section_label_icon(
        AppIcon::Worktree,
        tr("ui.cockpit.workdir_title"),
    ));
    for (ix, dir) in exec.workdirs.iter().enumerate() {
        let open = dir.clone();
        section = section.child(
            div()
                .flex()
                .items_center()
                .gap_1()
                .child(with_tooltip(
                    div()
                        .id(("workdir", ix))
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .font_family(theme::mono())
                        .text_size(theme::text_meta())
                        .text_color(c(theme::TEXT_STRONG_MUTED))
                        .child(dir.clone()),
                    dir.clone().into(),
                ))
                .children(here.then(|| {
                    icon_button(
                        ("open-workdir", ix),
                        AppIcon::FolderOpen,
                        tr("ui.cockpit.workdir_open"),
                        IconBtnKind::Ghost,
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        lifecycle::open_result(this, crate::editor::open_folder(&open));
                        cx.notify();
                    }))
                })),
        );
    }
    Some(section)
}
