//! What opens the sheet of a project from the other screens.

use gpui_kit::*;
use honeypot_client::board::BoardTask;
use honeypot_core::ProjectId;

use super::open;
use crate::app::Shell;
use honeypot_ui::components::*;
use honeypot_ui::i18n::trf;
use honeypot_ui::motion;
use honeypot_ui::theme::{self, c};

struct ProjectList {
    shell: WeakEntity<Shell>,
    projects: Vec<(ProjectId, String, bool)>,
}

impl Render for ProjectList {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let mut list = div()
            .id("project-links")
            .occlude()
            .w(px(260.))
            .max_h(px(320.))
            .overflow_y_scroll()
            .p_1()
            .rounded(theme::radius_small())
            .shadow(theme::shadow_floating())
            .bg(c(theme::SURFACE))
            .text_color(c(theme::TEXT))
            .text_size(theme::text_body());
        for (project, name, available) in &self.projects {
            let row = div().px_2().py_1().child(name.clone());
            if !available {
                list = list.child(row.text_color(c(theme::TEXT_SUBTLE)));
                continue;
            }
            let shell = self.shell.clone();
            let project = project.clone();
            list = list.child(focusable(
                row.id(SharedString::from(format!("sheet-{project}")))
                    .role(Role::Link)
                    .aria_label(name.clone())
                    .cursor_pointer()
                    .rounded(theme::radius_tiny())
                    .hover(|s| s.bg(c(theme::SURFACE_MUTED)))
                    .on_click(move |_, window, cx| {
                        cx.stop_propagation();
                        let _ =
                            shell.update(cx, |shell, cx| open(shell, project.clone(), window, cx));
                    }),
            ));
        }
        motion::tip(list)
    }
}

fn project_tip(
    link: Stateful<Div>,
    label: SharedString,
    shell: &Shell,
    task: &BoardTask,
    cx: &Context<Shell>,
) -> Stateful<Div> {
    // Drop the hover target when the sheet covers the task.
    if shell.sheets.is_open() {
        return link;
    }
    if task.projects.len() < 2 {
        return with_tooltip(link, label);
    }
    let owner = cx.weak_entity();
    let projects = task.projects.clone();
    link.hoverable_tooltip(move |_, cx| {
        let rows = owner
            .read_with(cx, |shell, _| {
                projects
                    .iter()
                    .map(|id| {
                        (
                            id.clone(),
                            shell.store.project_name(id),
                            shell.store.projects.iter().any(|p| p.id == *id),
                        )
                    })
                    .collect()
            })
            .unwrap_or_default();
        cx.new(|_| ProjectList {
            shell: owner.clone(),
            projects: rows,
        })
        .into()
    })
}

/// The project of a task that has a sheet here. The ones of another machine are settled there.
fn project_of(shell: &Shell, task: &BoardTask) -> Option<ProjectId> {
    let project = task.own_projects.first().or(task.projects.first())?;
    has_sheet(shell, task, project).then(|| project.clone())
}

fn has_sheet(shell: &Shell, task: &BoardTask, project: &ProjectId) -> bool {
    let mut known = shell.store.projects.iter();
    known.any(|known| known.id == *project) && shell.store.is_here(&task.id)
}

fn tip(shell: &Shell, project: &ProjectId) -> SharedString {
    let name = shell.store.project_name(project);
    trf("ui.sheet.open", &[("name", name)])
}

/// `words`, the project of `task` as a screen writes it: a click opens the sheet. `place` tells
/// apart two of them on one screen.
pub fn project_label(
    shell: &Shell,
    task: &BoardTask,
    place: &str,
    words: Div,
    cx: &mut Context<Shell>,
) -> AnyElement {
    match project_of(shell, task) {
        Some(project) => {
            let label = tip(shell, &project);
            let link = project_link(task, &project, place, words, label.clone(), cx);
            project_tip(link, label, shell, task, cx).into_any_element()
        }
        None => words.into_any_element(),
    }
}

/// The same for one project among those of `task`.
pub fn one_of_projects(
    shell: &Shell,
    task: &BoardTask,
    project: &ProjectId,
    place: &str,
    words: Div,
    cx: &mut Context<Shell>,
) -> AnyElement {
    if !has_sheet(shell, task, project) {
        return words.into_any_element();
    }
    let label = tip(shell, project);
    let link = project_link(task, project, place, words, label.clone(), cx);
    with_tooltip(link, label).into_any_element()
}

fn project_link(
    task: &BoardTask,
    project: &ProjectId,
    place: &str,
    words: Div,
    label: SharedString,
    cx: &mut Context<Shell>,
) -> Stateful<Div> {
    let project = project.clone();
    let id = format!("{place}-sheet-{}-{project}", task.id);
    let link = words
        .id(SharedString::from(id))
        .rounded(theme::radius_tiny())
        .cursor_pointer()
        .role(Role::Link)
        .aria_label(label)
        .hover(|s| s.underline())
        .on_click(cx.listener(move |this, _, window, cx| {
            cx.stop_propagation();
            open(this, project.clone(), window, cx);
        }));
    focusable(link)
}

/// The same as an icon, where there is no room for the name.
pub fn project_icon(
    shell: &Shell,
    task: &BoardTask,
    cx: &mut Context<Shell>,
) -> Option<Stateful<Div>> {
    let project = project_of(shell, task)?;
    let label = tip(shell, &project);
    let button = square_button("thread-sheet", AppIcon::Project, vec![], SquareKind::Head)
        .aria_label(label.clone());
    let button = project_tip(button, label, shell, task, cx);
    let button = button.size(px(32.)).bg(transparent_black());
    Some(button.on_click(cx.listener(move |this, _, window, cx| {
        open(this, project.clone(), window, cx);
    })))
}

/// The button of a line that is about the project itself.
pub fn sheet_button(
    shell: &Shell,
    project: &ProjectId,
    place: &str,
    cx: &mut Context<Shell>,
) -> Stateful<Div> {
    let label = vec![tip(shell, project)];
    let id = SharedString::from(format!("{place}-sheet-{project}"));
    let project = project.clone();
    square_button(id, AppIcon::Project, label, SquareKind::Outline)
        .size(px(34.))
        .on_click(cx.listener(move |this, _, window, cx| {
            cx.stop_propagation();
            open(this, project.clone(), window, cx);
        }))
}
