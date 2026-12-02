//! Settings: the language switch (the only editable part), then the project settings, read-only.

use gpui_kit::*;
use honeypot_core::ProjectId;

use crate::app::Shell;
use crate::client::*;
use crate::components::*;
use crate::i18n::{LANGUAGES, tr, trf};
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

fn yes_no(on: bool) -> SharedString {
    tr(if on { "ui.common.on" } else { "ui.common.off" })
}

pub fn render(shell: &mut Shell, _window: &mut Window, cx: &mut Context<Shell>) -> AnyElement {
    let current = honeypot_i18n::current_locale();
    let mut languages = div().flex().gap_2();
    for (code, label) in LANGUAGES {
        languages = languages.child(
            choice(format!("lang-{code}"), label, current.starts_with(code)).on_click(
                cx.listener(move |this, _, window, cx| this.set_language(code, window, cx)),
            ),
        );
    }
    let mut page = div()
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
                .gap_2()
                .child(section_label(tr("ui.settings.language")))
                .child(languages),
        );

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
                            .child(format!("{} · {}", repo.path, repo.setup)),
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

        let mut harnesses = card()
            .p_4()
            .gap_2()
            .child(section_label(tr("ui.settings.harnesses")));
        for h in &s.harnesses {
            harnesses = harnesses.child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(status_dot(Some(if h.available {
                        theme::SUCCESS
                    } else {
                        theme::DANGER
                    })))
                    .child(
                        div()
                            .w(px(120.))
                            .font_weight(FontWeight::MEDIUM)
                            .child(h.name.clone()),
                    )
                    .child(
                        div()
                            .flex_1()
                            .text_color(c(theme::TEXT_SUBTLE))
                            .child(h.how.clone()),
                    )
                    .child(muted(format!("{}/{}", h.used, h.total))),
            );
        }
        page = page.child(harnesses);

        page = page
            .child(
                card()
                    .p_4()
                    .gap_2()
                    .child(section_label(tr("ui.settings.rules")))
                    .child(mono_block(s.rules.clone())),
            )
            .child(
                card()
                    .p_4()
                    .gap_1()
                    .child(section_label(tr("ui.settings.notifications")))
                    .child(div().child(trf(
                        "ui.settings.notify_waiting",
                        &[("state", yes_no(s.notify_waiting).to_string())],
                    )))
                    .child(div().child(trf(
                        "ui.settings.notify_finished",
                        &[("state", yes_no(s.notify_finished).to_string())],
                    ))),
            );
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
