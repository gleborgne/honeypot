//! The list of the projects, and what shows when there is none.

use gpui_kit::*;
use honeypot_core::ExecutionStatus;

use super::create::open_create;
use super::{mono_meta, on_machines, page};
use crate::app::Shell;
use crate::screens::{config_page, project_sheet};
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trn};
use honeypot_ui::theme::{self, c};

/// No project yet: what a project is, and the button to create one.
fn no_project(shell: &Shell, cx: &mut Context<Shell>) -> Div {
    let projects_dir = shell
        .global
        .view
        .as_ref()
        .map(|v| v.active_root.join("projects"));
    let mut actions = div().flex().gap_2().child(
        button_with_icon(
            "settings-create-first",
            AppIcon::Plus,
            tr("ui.project.create_first"),
            BtnKind::Primary,
        )
        .on_click(cx.listener(|this, _, window, cx| open_create(this, window, cx))),
    );
    if let Some(dir) = projects_dir.clone() {
        actions = actions.child(
            button_with_icon(
                "settings-open-projects",
                AppIcon::FolderOpen,
                tr("ui.settings.no_project.open"),
                BtnKind::Secondary,
            )
            .on_click(cx.listener(move |_, _, _, cx| crate::opener::open_with_system(&dir, cx))),
        );
    }
    actions = actions.child(
        icon_button(
            "settings-reload-projects",
            AppIcon::Refresh,
            tr("ui.settings.no_project.reload"),
            IconBtnKind::Ghost,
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
                .text_size(theme::text_heading())
                .font_weight(FontWeight::SEMIBOLD)
                .child(tr("ui.settings.no_project.title")),
        )
        .child(div().child(tr("ui.project.empty_help")));
    if let Some(dir) = projects_dir {
        card = card.child(mono_meta(dir.display().to_string()));
    }
    card.child(actions)
}

/// The list of the projects shows those of several machines.
fn wide(shell: &Shell) -> bool {
    let list = shell.settings.create.is_none() && shell.project.is_none();
    list && !shell.store.away.is_empty()
}

pub(super) fn render_list(shell: &mut Shell, cx: &mut Context<Shell>) -> Div {
    let several = wide(shell);
    let lead = tr(if several {
        "ui.machines.projects.lead"
    } else {
        "ui.project.list_lead"
    });
    let new = button_with_icon(
        "project-new",
        AppIcon::Plus,
        tr("ui.project.new"),
        BtnKind::Primary,
    )
    .on_click(cx.listener(|this, _, window, cx| open_create(this, window, cx)));
    let mut page = page().child(config_page::head(
        tr("ui.project.list_title"),
        Some(lead),
        None,
        Some(new.into_any_element()),
    ));
    if several {
        page = page
            .max_w(px(config_page::WIDE))
            .child(on_machines::table(shell, cx));
    } else if shell.store.projects.is_empty() {
        page = page.child(no_project(shell, cx));
    } else {
        let mut list = card();
        let last = shell.store.projects.len() - 1;
        for (ix, project) in shell.store.projects.clone().into_iter().enumerate() {
            let id = project.id.clone();
            let name = shell.store.project_name(&id);
            let running = shell
                .store
                .tasks
                .iter()
                .filter(|t| t.project == id && t.status == Some(ExecutionStatus::Running))
                .count();
            let mut row =
                focusable_inset(div().id(SharedString::from(format!("project-row-{id}"))))
                    .role(Role::Button)
                    .aria_label(name.clone())
                    .flex()
                    .items_center()
                    .gap_4()
                    .px_4()
                    .py_3()
                    .cursor_pointer()
                    .hover(|s| s.bg(c(theme::SURFACE_MUTED)))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .overflow_hidden()
                                    .text_ellipsis()
                                    .whitespace_nowrap()
                                    .child(name),
                            )
                            .child(mono_meta(format!("{id} · {}", project.repos.join(", ")))),
                    )
                    .children(
                        (project.active_tasks > 0)
                            .then(|| muted(trn("ui.header.active_tasks", project.active_tasks))),
                    );
            if running > 0 {
                row = row.child(tag(
                    trn("ui.project.running", running),
                    honeypot_view::viewmodel::TagKind::Run,
                ));
            }
            row = row.child(project_sheet::sheet_button(shell, &id, "settings", cx));
            if ix > 0 {
                row = row.border_t_1().border_color(c(theme::BORDER));
            } else {
                row = row.rounded_t(theme::radius());
            }
            if ix == last {
                row = row.rounded_b(theme::radius());
            }
            let target = id.clone();
            list = list.child(row.on_click(cx.listener(move |this, _, window, cx| {
                this.set_project(Some(target.clone()), window, cx)
            })));
        }
        page = page.child(list);
    }
    page
}
