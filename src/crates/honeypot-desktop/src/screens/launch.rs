//! Launch dialog: orchestration, work mode and repos of a new execution. Opened by dropping a
//! "To do" card onto "In progress", or by the "Launch" button of the cockpit.

use gpui_kit::*;
use honeypot_core::TaskId;

use crate::app::Shell;
use crate::client::*;
use crate::components::*;
use crate::i18n::{tr, trf};
use crate::store::Store;
use crate::theme;

pub struct LaunchDialog {
    pub task: TaskId,
    pub title: String,
    pub orchestrations: Vec<String>,
    pub options: LaunchOptions,
    /// Repos of the project with their checkbox.
    pub repos: Vec<(String, bool)>,
}

impl LaunchDialog {
    pub fn for_task(task: &TaskId, store: &Store) -> Self {
        let card = store.task(task);
        let project = card.map(|t| t.project.clone());
        let repos = store
            .projects
            .iter()
            .find(|p| Some(&p.id) == project.as_ref())
            .map(|p| p.repos.iter().map(|r| (r.clone(), true)).collect())
            .unwrap_or_default();
        let orchestrations = store
            .client
            .orchestrations()
            .map(|list| list.into_iter().map(|o| o.id).collect())
            .unwrap_or_default();
        Self {
            task: task.clone(),
            title: card.map(|t| t.title.clone()).unwrap_or_default(),
            orchestrations,
            options: LaunchOptions {
                orchestration: card.map(|t| t.orchestration.clone()).unwrap_or_default(),
                mode: WorkMode::Worktree,
                repos: vec![],
            },
            repos,
        }
    }

    /// Options as the service wants them: only the checked repos.
    pub fn final_options(&self) -> LaunchOptions {
        LaunchOptions {
            repos: self
                .repos
                .iter()
                .filter(|(_, on)| *on)
                .map(|(name, _)| name.clone())
                .collect(),
            ..self.options.clone()
        }
    }
}

pub fn render(shell: &mut Shell, cx: &mut Context<Shell>) -> AnyElement {
    let Some(dialog) = shell.launch.as_ref() else {
        return div().into_any_element();
    };
    let mut orchestrations = div().flex().flex_wrap().gap_2();
    for name in &dialog.orchestrations {
        let pick = name.clone();
        orchestrations = orchestrations.child(
            choice(
                format!("launch-orch-{name}"),
                name.clone(),
                dialog.options.orchestration == *name,
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                if let Some(d) = this.launch.as_mut() {
                    d.options.orchestration = pick.clone();
                }
                cx.notify();
            })),
        );
    }
    let mode = |id: &'static str, key: &'static str, value: WorkMode, cx: &mut Context<Shell>| {
        choice(id, tr(key), dialog.options.mode == value).on_click(cx.listener(
            move |this, _, _, cx| {
                if let Some(d) = this.launch.as_mut() {
                    d.options.mode = value;
                }
                cx.notify();
            },
        ))
    };
    let modes = div()
        .flex()
        .gap_2()
        .child(mode(
            "launch-worktree",
            "ui.mode.worktree",
            WorkMode::Worktree,
            cx,
        ))
        .child(mode(
            "launch-branch",
            "ui.mode.current_branch",
            WorkMode::CurrentBranch,
            cx,
        ));
    let mut repos = div().flex().flex_wrap().gap_2();
    for (ix, (name, on)) in dialog.repos.iter().enumerate() {
        repos = repos.child(
            choice(("launch-repo", ix), name.clone(), *on).on_click(cx.listener(
                move |this, _, _, cx| {
                    if let Some(d) = this.launch.as_mut() {
                        d.repos[ix].1 = !d.repos[ix].1;
                    }
                    cx.notify();
                },
            )),
        );
    }
    let title = trf("ui.launch.title", &[("title", dialog.title.clone())]);
    let panel = card()
        .w(px(520.))
        .p_5()
        .gap_4()
        .rounded(theme::radius_section())
        .shadow_lg()
        .child(dialog_title(
            title,
            dialog_close("launch-x", true).on_click(cx.listener(|this, _, _, cx| {
                this.launch = None;
                cx.notify();
            })),
        ))
        .child(field(tr("ui.launch.orchestration"), orchestrations))
        .child(field(tr("ui.launch.mode"), modes))
        .child(field(tr("ui.launch.repos"), repos))
        .child(
            div()
                .flex()
                .justify_end()
                .gap_2()
                .child(
                    button("launch-cancel", tr("ui.common.cancel"), BtnKind::Secondary).on_click(
                        cx.listener(|this, _, _, cx| {
                            this.launch = None;
                            cx.notify();
                        }),
                    ),
                )
                .child(
                    button_with_icon(
                        "launch-go",
                        AppIcon::Play,
                        tr("ui.launch.confirm"),
                        BtnKind::Primary,
                    )
                    .on_click(cx.listener(|this, _, window, cx| {
                        let Some(dialog) = this.launch.take() else {
                            return;
                        };
                        let task = dialog.task.clone();
                        let options = dialog.final_options();
                        this.call(
                            window,
                            cx,
                            move |client| client.start_execution(&task, options),
                            move |this, _, window, cx| this.open_task(&dialog.task, window, cx),
                        );
                        cx.notify();
                    })),
                ),
        );
    div()
        .id("launch-scrim")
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

fn field(label: impl Into<SharedString>, content: impl IntoElement) -> Div {
    div()
        .flex()
        .flex_col()
        .gap_1p5()
        .child(section_label(label))
        .child(content)
}
