//! A terminal of the system in the folders of a project: one line for each repository.

use gpui_kit::*;
use honeypot_core::ProjectId;

use crate::app::Shell;
use crate::opener;
use crate::screens::link_picker::tree_row;
use crate::screens::pickers::{Menu, below, menu_box, toggle};
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trf};
use honeypot_ui::theme;

/// The repositories of a project, with their folders on this computer.
fn folders(shell: &Shell, project: &ProjectId) -> Vec<(String, String)> {
    let known = shell.store.projects.iter().find(|p| p.id == *project);
    known.map_or_else(Vec::new, |project| {
        let names = project.repos.iter().cloned();
        names.zip(project.folders.iter().cloned()).collect()
    })
}

fn open(shell: &mut Shell, folder: &str, cx: &mut Context<Shell>) {
    if let Err(detail) = opener::open_terminal(folder) {
        let text = trf("ui.lifecycle.open_failed", &[("detail", detail)]).to_string();
        shell.store.error = Some(text.into());
    }
    cx.notify();
}

/// The lines of a menu. With several repositories, each line says which one.
pub(super) fn lines(
    shell: &Shell,
    project: &ProjectId,
    cx: &mut Context<Shell>,
) -> Vec<Stateful<Div>> {
    let folders = folders(shell, project);
    let several = folders.len() > 1;
    let line = |(n, (repo, folder)): (usize, (String, String))| {
        let hint = if several { repo } else { String::new() };
        let label = tr("ui.tree.menu.terminal");
        let id = format!("project-terminal-{n}");
        tree_row(id, 0, AppIcon::Terminal, label, hint, true)
            .min_h(px(38.))
            .text_size(theme::text_body())
            .on_click(cx.listener(move |shell, _, _, cx| {
                shell.open_menu = None;
                open(shell, &folder, cx);
            }))
    };
    folders.into_iter().enumerate().map(line).collect()
}

/// The button of the sheet: at once for one repository, else the list of them. `None`: the project
/// has no repository.
pub fn terminal_button(shell: &Shell, project: &ProjectId, cx: &mut Context<Shell>) -> Option<Div> {
    let folders = folders(shell, project);
    let (_, first) = folders.first()?.clone();
    let several = folders.len() > 1;
    let button = square_button(
        "sheet-terminal",
        AppIcon::Terminal,
        vec![tr("ui.tree.menu.terminal")],
        SquareKind::Ghost,
    )
    .on_click(cx.listener(move |shell, _, _, cx| {
        if several {
            toggle(shell, Menu::ProjectTerminal, cx);
        } else {
            open(shell, &first, cx);
        }
    }));
    let list = (shell.open_menu == Some(Menu::ProjectTerminal)).then(|| {
        let list = menu_box("project-terminals").children(lines(shell, project, cx));
        below(list, true)
    });
    Some(div().relative().flex_none().child(button).children(list))
}
