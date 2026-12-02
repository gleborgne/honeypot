//! Project settings, read-only: home folder, repositories and agents of one project. The
//! settings of the machine (language, notifications, harnesses) are in `global_settings.rs`.

use gpui_kit::*;
use honeypot_core::ProjectId;

use crate::app::{Route, Shell};
use crate::client::*;
use crate::components::*;
use crate::i18n::{tr, trf};
use crate::screens::remove_project;
use crate::store::Store;
use crate::theme::{self, c};
use crate::viewmodel::{self, TagKind};

#[derive(Default)]
pub struct SettingsState {
    settings: Option<ProjectSettings>,
}

impl SettingsState {
    /// Loads the settings of the filtered project, or of the first project.
    pub fn load(
        &mut self,
        project: Option<ProjectId>,
        projects: &[ProjectSummary],
        store: &mut Store,
    ) {
        let id = project.or_else(|| projects.first().map(|p| p.id.clone()));
        self.settings = id.and_then(|id| {
            let result = store.client.project_settings(&id);
            store.keep(result)
        });
    }
}

/// No project yet: how to make one, with the folder to put it in.
fn no_project(shell: &Shell, cx: &mut Context<Shell>) -> Div {
    let projects_dir = shell
        .global
        .view
        .as_ref()
        .map(|v| v.active_root.join("projets"));
    let mut actions = div().flex().gap_2();
    if let Some(dir) = projects_dir.clone() {
        actions = actions.child(
            button(
                "settings-open-projects",
                tr("ui.settings.no_project.open"),
                BtnKind::Primary,
            )
            .on_click(cx.listener(move |_, _, _, cx| cx.open_with_system(&dir))),
        );
    }
    actions = actions.child(
        button(
            "settings-reload-projects",
            tr("ui.settings.no_project.reload"),
            BtnKind::Secondary,
        )
        .on_click(cx.listener(|this, _, window, cx| {
            this.call(
                window,
                cx,
                |client| client.reload_catalog(),
                |_, (), _, _| {},
            );
        })),
    );
    let mut card = card()
        .p_6()
        .gap_3()
        .child(
            div()
                .text_size(px(16.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(tr("ui.settings.no_project.title")),
        )
        .child(muted(tr("ui.settings.no_project.help")));
    if let Some(dir) = projects_dir {
        card = card.child(
            div()
                .font_family(theme::MONO)
                .text_size(px(theme::TEXT_META))
                .text_color(c(theme::TEXT_SUBTLE))
                .child(dir.display().to_string()),
        );
    }
    card.child(actions)
}

pub fn render(shell: &mut Shell, _window: &mut Window, cx: &mut Context<Shell>) -> AnyElement {
    let mut page =
        div()
            .flex()
            .flex_col()
            .gap_4()
            .w_full()
            .max_w(px(860.))
            .p_6()
            .child(page_title(tr("ui.settings.title")))
            .child(
                card()
                    .p_4()
                    .flex_row()
                    .items_center()
                    .gap_3()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .child(
                                div()
                                    .font_weight(FontWeight::MEDIUM)
                                    .child(tr("ui.settings.machine")),
                            )
                            .child(muted(tr("ui.settings.machine_help"))),
                    )
                    .child(
                        button(
                            "settings-machine",
                            tr("ui.settings.machine_open"),
                            BtnKind::Secondary,
                        )
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.go(Route::GlobalSettings, window, cx)
                        })),
                    ),
            );
    if shell.store.projects.is_empty() {
        page = page.child(no_project(shell, cx));
    }

    if let Some(s) = &shell.settings.settings {
        page = page
            .child(
                div()
                    .flex()
                    .items_baseline()
                    .gap_3()
                    .child(
                        div()
                            .text_size(px(20.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(s.id.to_string()),
                    )
                    .child(muted(tr("ui.settings.read_only")))
                    .child(div().flex_1())
                    .child({
                        let project = s.id.clone();
                        button(
                            "settings-remove-project",
                            tr("ui.settings.remove"),
                            BtnKind::Danger,
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.remove_project = Some(remove_project::RemoveProjectDialog::new(
                                project.clone(),
                                &this.store.tasks,
                            ));
                            cx.notify();
                        }))
                    }),
            )
            .child(muted(trf("ui.settings.home", &[("path", s.home.clone())])));

        let mut repos = card()
            .p_4()
            .gap_2()
            .child(section_label(tr("ui.settings.repos")));
        for repo in &s.repos {
            repos = repos.child(
                div()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .font_weight(FontWeight::MEDIUM)
                            .child(repo.name.clone()),
                    )
                    .child(
                        div()
                            .font_family(theme::MONO)
                            .text_size(px(theme::TEXT_META))
                            .text_color(c(theme::TEXT_SUBTLE))
                            .child(if repo.setup.is_empty() {
                                repo.path.clone()
                            } else {
                                format!("{} · {}", repo.path, repo.setup)
                            }),
                    ),
            );
        }
        page = page.child(repos);

        let mut agents = card()
            .p_4()
            .gap_2()
            .child(section_label(tr("ui.settings.agents")));
        for agent in &s.agents {
            agents = agents.child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(
                        div()
                            .w(px(150.))
                            .font_weight(FontWeight::MEDIUM)
                            .child(agent.name.clone()),
                    )
                    .child(
                        div()
                            .w(px(200.))
                            .text_color(c(theme::TEXT_SUBTLE))
                            .child(format!("{} · {}", agent.harness, agent.model)),
                    )
                    .child(tag(
                        tr(viewmodel::permission_profile_key(agent.permissions)),
                        TagKind::Info,
                    ))
                    .child(tag(tr(viewmodel::scope_key(agent.scope)), TagKind::Run)),
            );
        }
        page = page.child(agents);
    }
    div()
        .id("settings")
        .size_full()
        .overflow_y_scroll()
        .flex()
        .flex_col()
        .items_center()
        .child(page.flex_none())
        .into_any_element()
}
