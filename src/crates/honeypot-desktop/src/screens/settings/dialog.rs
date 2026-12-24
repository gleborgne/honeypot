//! The configuration of a project in a window over the Projects view: its name, its limit and
//! its repositories. The same fields, the same save and the same checks as on its page.

use gpui_kit::*;
use honeypot_core::ProjectId;

use super::cards::config_fields;
use super::loading::read_project;
use super::saving::save;
use super::{Detail, Pending};
use crate::app::{Route, Shell};
use crate::screens::project_form::field_error;
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trf};

/// What covers the page while the window is open.
pub(super) const LAYER: &str = "edit-project-scrim";

/// Opens the window on `project`.
pub fn open_dialog(
    shell: &mut Shell,
    project: ProjectId,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    shell.settings.create = None;
    shell.settings.detail = Some(Detail::new(project, window, cx));
    shell.settings.dialog = true;
    read_project(shell, true, window, cx);
    cx.notify();
}

fn dirty(shell: &Shell, cx: &App) -> bool {
    let detail = shell.settings.detail.as_ref();
    detail.is_some_and(|d| d.config_dirty(cx))
}

/// Closes the window, dropping what is typed in it.
pub(super) fn drop_dialog(shell: &mut Shell) {
    shell.settings.dialog = false;
    shell.settings.detail = None;
}

/// Closes the window, or asks first when something typed would be lost.
pub(super) fn close(shell: &mut Shell, cx: &App) {
    if shell.settings.detail.as_ref().is_some_and(|d| d.saving) {
        return;
    }
    if dirty(shell, cx) {
        shell.settings.guard = Some(Pending::CloseDialog);
    } else {
        drop_dialog(shell);
    }
}

/// The page of the project, with everything else of it.
pub(super) fn open_page(
    shell: &mut Shell,
    project: ProjectId,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    drop_dialog(shell);
    shell.go(Route::Settings, window, cx);
    shell.set_project(Some(project), window, cx);
}

pub fn render_dialog(shell: &Shell, cx: &mut Context<Shell>) -> Option<AnyElement> {
    let d = shell.settings.detail.as_ref();
    let d = d.filter(|_| shell.settings.dialog)?;
    let x = dialog_close("edit-project-x", !d.saving).on_click(cx.listener(|this, _, _, cx| {
        close(this, cx);
        cx.notify();
    }));
    let name = shell.store.project_name(&d.id);
    let title = trf("ui.edit_project.title", &[("name", name)]);

    let body = div()
        .id("edit-project-fields")
        .flex()
        .flex_col()
        .min_h_0()
        // Room for the outline of the field in focus, which the scroll area would cut.
        .p(px(4.))
        .m(px(-4.))
        .overflow_y_scroll();
    let body = match (&d.file, &d.error) {
        (Some(_), _) => body.child(config_fields(d, cx).flex_none()),
        (None, Some(error)) => body.child(field_error(error.clone())),
        (None, None) => body.child(muted(tr("ui.project.loading"))),
    };

    let project = d.id.clone();
    let page = button(
        "edit-project-all",
        tr("ui.edit_project.all"),
        BtnKind::Ghost,
    );
    let cancel = button(
        "edit-project-cancel",
        tr("ui.project.cancel"),
        BtnKind::Secondary,
    );
    let (page, cancel) = if d.saving {
        (disabled(page), disabled(cancel))
    } else {
        let page = page.on_click(cx.listener(move |this, _, window, cx| {
            if dirty(this, cx) {
                this.settings.guard = Some(Pending::Page(project.clone()));
                cx.notify();
            } else {
                open_page(this, project.clone(), window, cx);
            }
        }));
        // The button says it plainly: no question.
        let cancel = cancel.on_click(cx.listener(|this, _, _, cx| {
            drop_dialog(this);
            cx.notify();
        }));
        (page, cancel)
    };
    let label = if d.saving {
        tr("ui.project.saving")
    } else {
        tr("ui.project.save")
    };
    let go = button("edit-project-save", label, BtnKind::Primary);
    let go = if d.config_dirty(cx) && !d.saving {
        go.on_click(cx.listener(|this, _, window, cx| save(this, None, window, cx)))
    } else {
        disabled(go)
    };
    let panel = modal_panel(760.)
        .max_h(relative(0.92))
        .child(dialog_title(title, x))
        .child(body)
        .child(
            div()
                .flex()
                .flex_none()
                .items_center()
                .gap_2()
                .child(div().flex_1().flex().child(page))
                .child(cancel)
                .child(go),
        );
    Some(modal(LAYER, panel))
}
