//! Confirmation dialog of "Remove the project" (project page). The project leaves HoneyPot; on
//! request its folder (`projets/<id>/`: `projet.yaml`, `AGENTS.md`, its agents and
//! orchestrations) is deleted too. The repositories are never touched. The service refuses while
//! an execution of the project is live, and keeps the folder when a repository lies inside it.

use std::path::PathBuf;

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
    /// The name of the project (its id when unknown).
    pub name: String,
    /// Live executions of the project (the removal is then refused).
    pub running: usize,
    /// The folder of the project, deleted with "also delete the files".
    pub folder: Option<PathBuf>,
    /// The paths of its repositories (said to be kept).
    pub repos: Vec<String>,
    /// "Also delete the files of the project" is ticked.
    pub delete_files: bool,
    pub busy: bool,
    /// Removed, but the folder was kept: a repository lies inside it.
    pub kept_files: bool,
    pub error: Option<String>,
}

impl RemoveProjectDialog {
    pub fn new(project: ProjectId, tasks: &[TaskCard]) -> Self {
        let running = viewmodel::running_executions(tasks, &project);
        Self {
            name: project.to_string(),
            project,
            running,
            folder: None,
            repos: Vec::new(),
            delete_files: false,
            busy: false,
            kept_files: false,
            error: None,
        }
    }

    /// What the dialog says about the files: the name, the folder and the repositories.
    pub fn with_details(
        mut self,
        name: String,
        folder: Option<PathBuf>,
        repos: Vec<String>,
    ) -> Self {
        if !name.is_empty() {
            self.name = name;
        }
        self.folder = folder;
        self.repos = repos;
        self
    }

    pub fn can_confirm(&self) -> bool {
        self.running == 0 && !self.busy
    }
}

fn confirm(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let Some(dialog) = shell.remove_project.as_mut() else {
        return;
    };
    dialog.busy = true;
    dialog.error = None;
    let project = dialog.project.clone();
    let files = dialog.delete_files;
    cx.notify();
    shell.call(
        window,
        cx,
        move |client| Ok(client.delete_project(&project, files)),
        move |shell, result, window, cx| {
            let Some(dialog) = shell.remove_project.as_mut() else {
                return;
            };
            dialog.busy = false;
            let project = dialog.project.clone();
            match result {
                Ok(()) => {
                    shell.remove_project = None;
                    shell.forget_project(&project, window, cx);
                }
                // The project is out of HoneyPot; its folder stays (a repository is in it).
                Err(ClientError::Api { code, .. }) if code == "repo_inside_project" => {
                    dialog.kept_files = true;
                    shell.forget_project(&project, window, cx);
                }
                Err(e) => dialog.error = Some(e.to_string()),
            }
            cx.notify();
        },
    );
}

/// A tick box with its label and an explanation under it.
fn tick(
    checked: bool,
    label: SharedString,
    help: SharedString,
    cx: &mut Context<Shell>,
) -> Stateful<Div> {
    let mut boxed = div()
        .flex_none()
        .mt(px(2.))
        .size(px(16.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(4.))
        .border_1();
    boxed = if checked {
        boxed
            .bg(c(theme::DANGER))
            .border_color(c(theme::DANGER))
            .child(icon(AppIcon::Check, 12.).text_color(c(theme::SURFACE)))
    } else {
        boxed
            .bg(c(theme::SURFACE))
            .border_color(c(theme::BORDER_STRONG))
    };
    div()
        .id("remove-project-files")
        .flex()
        .items_start()
        .gap_2()
        .p_3()
        .rounded(theme::radius_small())
        .border_1()
        .border_color(c(if checked {
            theme::DANGER_BORDER
        } else {
            theme::BORDER
        }))
        .cursor_pointer()
        .hover(|s| s.bg(c(theme::SURFACE_MUTED)))
        .child(boxed)
        .child(
            div()
                .flex()
                .flex_col()
                .gap_0p5()
                .flex_1()
                .min_w_0()
                .child(div().font_weight(FontWeight::MEDIUM).child(label))
                .child(muted(help)),
        )
        .on_click(cx.listener(|this, _, _, cx| {
            if let Some(dialog) = this.remove_project.as_mut()
                && !dialog.busy
            {
                dialog.delete_files = !dialog.delete_files;
                cx.notify();
            }
        }))
}

fn mono(text: impl Into<SharedString>) -> Div {
    div()
        .font_family(theme::MONO)
        .text_size(px(theme::TEXT_META))
        .text_color(c(theme::TEXT_SUBTLE))
        .overflow_hidden()
        .text_ellipsis()
        .whitespace_nowrap()
        .child(text.into())
}

fn close_button(cx: &mut Context<Shell>) -> Stateful<Div> {
    button(
        "remove-project-close",
        tr("ui.remove_project.close"),
        BtnKind::Primary,
    )
    .on_click(cx.listener(|this, _, _, cx| {
        this.remove_project = None;
        cx.notify();
    }))
}

pub fn render(shell: &mut Shell, cx: &mut Context<Shell>) -> AnyElement {
    let Some(dialog) = shell.remove_project.as_ref() else {
        return div().into_any_element();
    };
    let title = div()
        .text_size(px(18.))
        .font_weight(FontWeight::SEMIBOLD)
        .child(trf(
            "ui.remove_project.title",
            &[("project", dialog.name.clone())],
        ));
    let mut panel = card()
        .w(px(540.))
        .p_5()
        .gap_4()
        .rounded(theme::radius_section())
        .shadow_lg();
    if dialog.kept_files {
        // Done, but the folder could not go: say why, and what is left.
        panel = panel
            .child(title)
            .child(div().child(tr("ui.remove_project.kept_body")));
        if let Some(folder) = &dialog.folder {
            panel = panel.child(mono(folder.display().to_string()));
        }
        panel = panel
            .child(muted(tr("ui.remove_project.kept_help")))
            .child(div().flex().justify_end().child(close_button(cx)));
    } else {
        panel = panel
            .child(title)
            .child(div().child(tr("ui.remove_project.leaves")));
        if let Some(folder) = &dialog.folder {
            let help = trf(
                "ui.remove_project.files_help",
                &[("folder", folder.display().to_string())],
            );
            panel = panel.child(tick(
                dialog.delete_files,
                tr("ui.remove_project.files"),
                help,
                cx,
            ));
        }
        let mut repos = div()
            .flex()
            .flex_col()
            .gap_1()
            .child(muted(tr("ui.remove_project.repos_kept")));
        for path in &dialog.repos {
            repos = repos.child(mono(path.clone()));
        }
        panel = panel.child(repos);
        if dialog.running > 0 {
            panel = panel.child(
                div()
                    .flex()
                    .items_start()
                    .gap_2()
                    .text_color(c(theme::DANGER))
                    .child(div().pt(px(2.)).child(icon(AppIcon::Failure, 14.)))
                    .child(div().flex_1().min_w_0().child(trf(
                        "ui.remove_project.busy",
                        &[("count", dialog.running.to_string())],
                    ))),
            );
        }
        if let Some(e) = &dialog.error {
            panel = panel.child(div().text_color(c(theme::DANGER)).child(e.clone()));
        }
        let label = if dialog.busy {
            tr("ui.remove_project.removing")
        } else if dialog.delete_files {
            tr("ui.remove_project.confirm_files")
        } else {
            tr("ui.remove_project.confirm")
        };
        let go = button("remove-project-go", label, BtnKind::Danger);
        let go = if dialog.can_confirm() {
            go.on_click(cx.listener(|this, _, window, cx| confirm(this, window, cx)))
        } else {
            disabled(go)
        };
        panel = panel.child(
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
                .child(go),
        );
    }
    div()
        .id("remove-project-scrim")
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .flex()
        .items_center()
        .justify_center()
        .bg(theme::scrim())
        .occlude()
        .child(panel)
        .into_any_element()
}
