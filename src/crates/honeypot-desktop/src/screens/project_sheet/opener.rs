//! What opens the sheet of a project from the other screens.

use gpui_kit::*;
use honeypot_client::board::BoardTask;
use honeypot_core::ProjectId;

use super::open;
use crate::app::Shell;
use honeypot_ui::components::*;
use honeypot_ui::i18n::trf;
use honeypot_ui::theme;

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
        Some(project) => one_of_projects(shell, task, &project, place, words, cx),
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
    let project = project.clone();
    let label = tip(shell, &project);
    let id = format!("{place}-sheet-{}-{project}", task.id);
    let link = words
        .id(SharedString::from(id))
        .rounded(theme::radius_tiny())
        .cursor_pointer()
        .role(Role::Link)
        .aria_label(label.clone())
        .hover(|s| s.underline())
        .on_click(cx.listener(move |this, _, window, cx| {
            cx.stop_propagation();
            open(this, project.clone(), window, cx);
        }));
    with_tooltip(focusable(link), label).into_any_element()
}

/// The same as an icon, where there is no room for the name.
pub fn project_icon(
    shell: &Shell,
    task: &BoardTask,
    cx: &mut Context<Shell>,
) -> Option<Stateful<Div>> {
    let project = project_of(shell, task)?;
    let label = vec![tip(shell, &project)];
    let button = square_button("thread-sheet", AppIcon::Project, label, SquareKind::Head);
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
