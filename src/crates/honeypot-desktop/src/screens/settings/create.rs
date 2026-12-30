//! The creation of a project: its form and its actions.

use gpui_kit::component::input::Textarea;
use gpui_kit::*;
use honeypot_core::GroupId;

use super::guard::hold;
use super::{Create, Pending, page};
use crate::app::{Route, Shell};
use crate::dictation;
use crate::screens::project_form::{self, FormTarget, field_error, labelled};
use honeypot_client::config::{ProjectConfigDraft, WriteOutcome};
use honeypot_client::*;
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trf};
use honeypot_ui::view_switch::{self};

/// Opens the creation form (switcher menu, empty state, onboarding).
pub fn open_create(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    if shell.route != Route::Settings {
        shell.go(Route::Settings, window, cx);
    }
    if shell.route != Route::Settings {
        return; // the guard of another screen stopped the navigation
    }
    if shell
        .settings
        .detail
        .as_ref()
        .is_some_and(|d| d.config_dirty(cx) || d.prompt_dirty(cx))
    {
        shell.settings.guard = Some(Pending::Route(Route::Settings));
        cx.notify();
        return;
    }
    shell.settings.create = Some(Create::new(window, cx));
    cx.notify();
}

/// Opens the creation form filled with `draft`, for a project that will go in `group`.
/// `false`: unsaved changes hold the page, and the human is asked first.
pub fn open_create_with(
    shell: &mut Shell,
    draft: &ProjectConfigDraft,
    group: Option<GroupId>,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> bool {
    if hold(shell, Pending::CloseCreate, cx) {
        return false;
    }
    open_create(shell, window, cx);
    let Some(create) = shell.settings.create.as_mut() else {
        return false;
    };
    create.form.fill(draft, window, cx);
    create.group = group;
    true
}

/// Goes to the list of the projects, from a project or from the creation form. Unsaved
/// changes ask first.
pub fn to_list(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    if hold(shell, Pending::Project(None), cx) {
        return;
    }
    shell.settings.create = None;
    shell.set_project(None, window, cx);
}

/// The arrow before a page title, back to the list of the projects.
pub(super) fn back_button(id: &'static str, cx: &mut Context<Shell>) -> impl IntoElement {
    icon_button(id, AppIcon::Back, tr("ui.project.back"), IconBtnKind::Ghost)
        .on_click(cx.listener(|this, _, window, cx| to_list(this, window, cx)))
}

fn close_create(shell: &mut Shell, cx: &mut Context<Shell>) {
    if hold(shell, Pending::CloseCreate, cx) {
        return;
    }
    shell.settings.create = None;
    cx.notify();
}

pub(super) fn create(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let Some(st) = shell.settings.create.as_mut() else {
        return;
    };
    let Some(draft) = st.form.draft(cx) else {
        return; // the concurrency field says why
    };
    let id = st.form.id_value(cx);
    let prompt = st.prompt.read(cx).value().to_string();
    let group = st.group.clone();
    st.saving = true;
    st.error = None;
    st.id_error = None;
    cx.notify();
    shell.call(
        window,
        cx,
        move |client| {
            let created = client.create_project(id.as_deref(), &draft);
            // The instructions are a file of their own, written once the project exists.
            if let Ok(WriteOutcome::Saved(project)) = &created
                && !prompt.trim().is_empty()
            {
                let _ = client.save_project_prompt(project, None, &prompt);
            }
            let placed = match (&created, &group) {
                (Ok(WriteOutcome::Saved(project)), Some(group)) => {
                    client.place_project(project, Some(group))
                }
                _ => Ok(()),
            };
            Ok((created, placed))
        },
        |shell, (created, placed), window, cx| {
            // The project exists: only its place is wrong, and the banner says so.
            shell.store.acted(placed);
            let Some(st) = shell.settings.create.as_mut() else {
                return;
            };
            st.saving = false;
            match created {
                Ok(WriteOutcome::Saved(project)) => {
                    shell.settings.create = None;
                    shell.set_project(Some(project), window, cx);
                }
                Ok(WriteOutcome::Invalid(diagnostics)) => st.diagnostics = diagnostics,
                Ok(WriteOutcome::Conflict { .. }) => {
                    st.id_error = Some(tr("ui.project.id_exists"));
                }
                Err(ClientError::Api { code, .. }) if code == "config_exists" => {
                    st.id_error = Some(tr("ui.project.id_exists"));
                }
                Err(e) => st.error = Some(e.to_string()),
            }
            cx.notify();
        },
    );
}

pub(super) fn render_create(shell: &mut Shell, cx: &mut Context<Shell>) -> Div {
    let Some(st) = shell.settings.create.as_ref() else {
        return page();
    };
    let group = st.group.as_ref();
    let group = group.and_then(|id| shell.store.tree.name(id)).map(|name| {
        div()
            .flex()
            .items_center()
            .gap_2()
            .child(icon(AppIcon::Folder, ICON_SMALL))
            .child(trf("ui.project.goes_in", &[("name", name.to_owned())]))
    });
    let mut id_errors = Vec::new();
    if let Some(e) = &st.id_error {
        id_errors.push(e.clone());
    }
    let id_field = labelled(
        tr("ui.project.id"),
        Some(tr("ui.project.id_help")),
        gpui_kit::component::input::Input::new(&st.form.id),
        id_errors,
    );
    let mut form = card()
        .p_4()
        .gap_4()
        .child(project_form::render_fields(
            &st.form,
            FormTarget::Create,
            &st.diagnostics,
            &[],
            cx,
        ))
        .child(div().w(px(320.)).child(id_field))
        .child(labelled(
            tr("ui.project.prompt"),
            Some(tr("ui.project.prompt_help")),
            dictation::beside(&st.prompt, Textarea::new(&st.prompt), cx),
            vec![],
        ));
    let unplaced = project_form::unplaced(&st.diagnostics);
    if !unplaced.is_empty() {
        form = form.child(view_switch::diagnostics_list(&unplaced));
    }
    if let Some(e) = &st.error {
        form = form.child(field_error(e.clone()));
    }
    let create = button_with_icon(
        "project-create",
        AppIcon::Plus,
        if st.saving {
            tr("ui.project.creating")
        } else {
            tr("ui.project.create")
        },
        BtnKind::Primary,
    );
    let create = if st.saving {
        disabled(create)
    } else {
        create.on_click(cx.listener(|this, _, window, cx| self::create(this, window, cx)))
    };
    page()
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(back_button("project-create-back", cx))
                .child(page_title(tr("ui.project.new_title"))),
        )
        .child(muted(tr("ui.project.new_help")))
        .children(group)
        .child(form)
        .child(
            div()
                .flex()
                .justify_end()
                .gap_2()
                .child(
                    button(
                        "project-create-cancel",
                        tr("ui.project.cancel"),
                        BtnKind::Secondary,
                    )
                    .on_click(cx.listener(|this, _, _, cx| close_create(this, cx))),
                )
                .child(create),
        )
}
