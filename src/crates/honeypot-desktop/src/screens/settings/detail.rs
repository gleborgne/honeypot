//! The page of one project: its header, its cards and its removal. Only what belongs to the
//! project is here: what runs is in the Projects view, what is shared in the other pages.

use gpui_kit::*;

use super::cards::{config_card, project_agents_card, prompt_card};
use super::create::back_button;
use super::guard::has_unsaved;
use super::saving::reload;
use super::{Conflict, mono_meta, page};
use crate::app::Shell;
use crate::screens::project_form::field_error;
use crate::screens::{project_learned, project_sheet, remove_project};
use honeypot_ui::components::*;
use honeypot_ui::i18n::tr;
use honeypot_ui::theme::{self};

pub(super) fn open_remove(shell: &mut Shell, cx: &mut Context<Shell>) {
    let Some(d) = &shell.settings.detail else {
        return;
    };
    let folder = d
        .file
        .as_ref()
        .and_then(|f| f.path.parent().map(|p| p.to_path_buf()));
    let repos = d
        .file
        .as_ref()
        .map(|f| f.config.repos.iter().map(|r| r.path.clone()).collect())
        .unwrap_or_default();
    let name = d
        .file
        .as_ref()
        .map(|f| f.config.name.clone())
        .unwrap_or_default();
    shell.remove_project = Some(
        remove_project::RemoveProjectDialog::new(d.id.clone(), &shell.store.tasks)
            .with_details(name, folder, repos),
    );
    cx.notify();
}

pub(super) fn render_detail(shell: &mut Shell, cx: &mut Context<Shell>) -> Div {
    let Some(d) = shell.settings.detail.as_ref() else {
        return page();
    };
    let Some(file) = &d.file else {
        let mut page = page().child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(back_button("project-back", cx))
                .child(page_title(d.id.to_string())),
        );
        page = match &d.error {
            Some(e) => page.child(field_error(e.clone())),
            None => page.child(muted(tr("ui.project.loading"))),
        };
        return page;
    };
    let folder = file.path.parent().map(|p| p.to_path_buf());
    let id = d.id.clone();
    let sheet = button_with_icon(
        "project-sheet",
        AppIcon::Project,
        tr("ui.sheet.open_menu"),
        BtnKind::Secondary,
    )
    .on_click(
        cx.listener(move |this, _, window, cx| project_sheet::open(this, id.clone(), window, cx)),
    );
    let mut actions = div().flex().items_center().gap_1().child(sheet);
    if let Some(dir) = folder.clone() {
        actions = actions.child(
            icon_button(
                "project-open-folder",
                AppIcon::FolderOpen,
                tr("ui.project.open_folder"),
                IconBtnKind::Ghost,
            )
            .on_click(cx.listener(move |_, _, _, cx| crate::opener::open_with_system(&dir, cx))),
        );
    }
    actions = actions
        .child(
            icon_button(
                "project-reload",
                AppIcon::Refresh,
                tr("ui.project.reload"),
                IconBtnKind::Ghost,
            )
            .on_click(cx.listener(|this, _, window, cx| {
                if has_unsaved(this, cx) {
                    if let Some(d) = this.settings.detail.as_mut() {
                        d.conflict = Some(Conflict { current: None });
                    }
                    cx.notify();
                } else {
                    reload(this, window, cx)
                }
            })),
        )
        .child(
            icon_button(
                "project-remove",
                AppIcon::Trash,
                tr("ui.project.remove"),
                IconBtnKind::Danger,
            )
            .on_click(cx.listener(|this, _, _, cx| open_remove(this, cx))),
        );
    let header = div()
        .flex()
        .items_center()
        .gap_2()
        .child(back_button("project-back", cx))
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .font_family(theme::display())
                        .text_size(theme::text_page_title())
                        .font_weight(FontWeight::SEMIBOLD)
                        .overflow_hidden()
                        .text_ellipsis()
                        .whitespace_nowrap()
                        .child(if file.config.name.is_empty() {
                            d.id.to_string()
                        } else {
                            file.config.name.clone()
                        }),
                )
                .child(mono_meta(match &folder {
                    Some(dir) => format!("{} · {}", d.id, dir.display()),
                    None => d.id.to_string(),
                })),
        )
        .child(actions);
    page()
        .child(header)
        .child(config_card(d, cx))
        .child(prompt_card(d, cx))
        .children(project_agents_card(d, cx))
        .child(project_learned::render(shell, cx))
}
