//! Confirmation dialog of "Remove from HoneyPot" (project settings). The service only drops the
//! project from the active list; it refuses while an execution of the project is live.

use gpui_kit::*;
use honeypot_core::ProjectId;

use crate::app::Shell;
use crate::client::*;
use crate::components::*;
use crate::i18n::{tr, trf};
use crate::theme::{self, c};
use crate::viewmodel;

pub struct RemoveProjectDialog {
    pub project: ProjectId,
    /// Live executions of the project (the removal is then refused).
    pub running: usize,
}

impl RemoveProjectDialog {
    pub fn new(project: ProjectId, tasks: &[TaskCard]) -> Self {
        let running = viewmodel::running_executions(tasks, &project);
        Self { project, running }
    }

    pub fn can_confirm(&self) -> bool {
        self.running == 0
    }
}

pub fn render(shell: &mut Shell, cx: &mut Context<Shell>) -> AnyElement {
    let Some(dialog) = shell.remove_project.as_ref() else {
        return div().into_any_element();
    };
    let can_confirm = dialog.can_confirm();
    let project = dialog.project.clone();
    let mut panel = card()
        .w(px(520.))
        .p_5()
        .gap_4()
        .rounded(theme::radius_section())
        .shadow_lg()
        .child(dialog_title(
            trf(
                "ui.remove_project.title",
                &[("project", project.to_string())],
            ),
            dialog_close("remove-project-x", true).on_click(cx.listener(|this, _, _, cx| {
                this.remove_project = None;
                cx.notify();
            })),
        ))
        .child(div().child(tr("ui.remove_project.explain")));
    if !can_confirm {
        panel = panel.child(div().text_color(c(theme::DANGER)).child(trf(
            "ui.remove_project.busy",
            &[("count", dialog.running.to_string())],
        )));
    }
    let confirm = button_with_icon(
        "remove-project-go",
        AppIcon::Trash,
        tr("ui.remove_project.confirm"),
        BtnKind::Danger,
    );
    let confirm = if can_confirm {
        confirm.on_click(cx.listener(move |this, _, window, cx| {
            let Some(dialog) = this.remove_project.take() else {
                return;
            };
            this.remove_project(dialog.project, window, cx);
            cx.notify();
        }))
    } else {
        confirm.opacity(0.4).cursor_default()
    };
    let panel = panel.child(
        div()
            .flex()
            .justify_end()
            .gap_2()
            .child(
                button(
                    "remove-project-cancel",
                    tr("ui.remove_project.cancel"),
                    BtnKind::Secondary,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.remove_project = None;
                    cx.notify();
                })),
            )
            .child(confirm),
    );
    div()
        .id("remove-project-scrim")
        .absolute()
        .size_full()
        .flex()
        .items_center()
        .justify_center()
        .bg(theme::scrim())
        .occlude()
        .child(panel)
        .into_any_element()
}
