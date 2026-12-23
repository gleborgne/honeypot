//! The page of one project: its header, its numbers and its removal.

use gpui_kit::*;
use honeypot_core::ExecutionStatus;

use super::cards::{agents_card, config_card, prompt_card};
use super::guard::has_unsaved;
use super::saving::reload;
use super::{Conflict, Detail, mono_meta, page};
use crate::app::Shell;
use crate::screens::project_form::field_error;
use crate::screens::{project_learned, remove_project};
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trf, trn};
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

/// The numbers of the project: what runs, what waits for the human, its repositories and how
/// far they are from their upstream. A count at zero is left out (the limit of agents lives in
/// the form below).
fn stats(shell: &Shell, d: &Detail) -> Div {
    let count = |wanted: &[ExecutionStatus]| {
        shell
            .store
            .tasks
            .iter()
            .filter(|t| t.project == d.id && t.status.is_some_and(|s| wanted.contains(&s)))
            .count()
    };
    let running = count(&[ExecutionStatus::Running]);
    let waiting = count(&[
        ExecutionStatus::WaitingAnswer,
        ExecutionStatus::WaitingReview,
    ]);
    let ahead: u32 = d.repos.iter().filter_map(|r| r.ahead).sum();
    let behind: u32 = d.repos.iter().filter_map(|r| r.behind).sum();
    let stat = |value: SharedString, label: SharedString| {
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w(px(120.))
            .p_3()
            .child(
                div()
                    .text_size(px(20.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(value),
            )
            .child(muted(label))
    };
    let mut strip = card().flex_row().flex_wrap();
    if running > 0 {
        strip = strip.child(stat(
            running.to_string().into(),
            tr("ui.project.stat_running"),
        ));
    }
    if waiting > 0 {
        strip = strip.child(stat(
            waiting.to_string().into(),
            trn("ui.project.stat_waiting_you", waiting),
        ));
    }
    strip = strip.child(stat(
        d.repos.len().to_string().into(),
        trn("ui.project.stat_repos", d.repos.len()),
    ));
    let sync: SharedString = match (ahead, behind) {
        (0, 0) => tr("ui.project.stat_sync_none"),
        (a, 0) => trn("ui.project.stat_ahead", a),
        (0, b) => trn("ui.project.stat_behind", b),
        (a, b) => trf(
            "ui.project.stat_ahead_behind",
            &[("ahead", a.to_string()), ("behind", b.to_string())],
        ),
    };
    strip.child(stat(sync, tr("ui.project.stat_sync")))
}

pub(super) fn render_detail(shell: &mut Shell, cx: &mut Context<Shell>) -> Div {
    let Some(d) = shell.settings.detail.as_ref() else {
        return page();
    };
    let Some(file) = &d.file else {
        let mut page = page().child(page_title(d.id.to_string()));
        page = match &d.error {
            Some(e) => page.child(field_error(e.clone())),
            None => page.child(muted(tr("ui.project.loading"))),
        };
        return page;
    };
    let folder = file.path.parent().map(|p| p.to_path_buf());
    let mut actions = div().flex().items_center().gap_1();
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
        .items_start()
        .gap_3()
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .text_size(px(theme::TEXT_PAGE_TITLE))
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
        .child(stats(shell, d))
        .child(config_card(d, cx))
        .child(agents_card(d, cx))
        .child(prompt_card(d, cx))
        .child(project_learned::render(shell, cx))
}
