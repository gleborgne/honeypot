//! The menu "…" of a group or of a project: what can be done on it, then where it can go.

use gpui_kit::*;
use honeypot_core::{GroupId, ProjectId};

use super::{compose, moving, naming, terminal};
use crate::app::{Route, Shell};
use crate::opener;
use crate::screens::context_menu;
use crate::screens::link_picker::tree_row;
use crate::screens::pickers::{Menu, menu_box, menu_title};
use crate::screens::project_sheet;
use crate::screens::remove_project::RemoveProjectDialog;
use crate::screens::settings;
use crate::task_windows;
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trf};
use honeypot_ui::theme::{self, c};
use honeypot_view::project_picker::destinations;
use honeypot_view::project_tree::Node;

/// Opens the menu of a line, on its actions or on the places it can go to.
pub(super) fn open(shell: &mut Shell, node: Node, moving: bool, cx: &mut Context<Shell>) {
    shell.tree.menu = Some(node);
    shell.tree.moving = moving;
    shell.open_menu = Some(Menu::Tree);
    cx.notify();
}

/// The same at the mouse, after a right click on the line. "Move to…" then opens there too.
pub(super) fn open_at(shell: &mut Shell, node: Node, at: Point<Pixels>, cx: &mut Context<Shell>) {
    open(shell, node, false, cx);
    context_menu::open(shell, Menu::Tree, at, cx);
}

pub(super) fn button(shell: &Shell, node: &Node, name: &str, cx: &mut Context<Shell>) -> Div {
    let is_open = shell.open_menu == Some(Menu::Tree) && shell.tree.menu.as_ref() == Some(node);
    let clicked = node.clone();
    let more = square_button(
        SharedString::from(format!("more-{}", node.key())),
        AppIcon::More,
        vec![trf("ui.tree.actions", &[("name", name.to_owned())])],
        SquareKind::Ghost,
    )
    .size(px(34.))
    .on_click(cx.listener(move |this, _, _, cx| {
        cx.stop_propagation();
        this.menu_at = None;
        open(this, clicked.clone(), false, cx);
    }));
    let more = if is_open {
        more.bg(c(theme::SURFACE_MUTED)).text_color(c(theme::TEXT))
    } else {
        more
    };
    let menu = is_open.then(|| {
        let menu = if shell.tree.moving {
            places(shell, node, name, cx)
        } else {
            actions(shell, node, cx)
        };
        context_menu::placed(shell, Menu::Tree, menu, None)
    });
    div().relative().flex_none().child(more).children(menu)
}

fn actions(shell: &Shell, node: &Node, cx: &mut Context<Shell>) -> Stateful<Div> {
    let menu = menu_box("tree-menu");
    let write = {
        let node = node.clone();
        item(
            "new-task",
            AppIcon::Plus,
            "ui.tree.menu.new_task",
            cx,
            move |shell, window, cx| compose::start(shell, node.clone(), window, cx),
        )
    };
    let board = {
        let node = node.clone();
        item(
            "board",
            AppIcon::NavBoard,
            "ui.tree.menu.board",
            cx,
            move |shell, window, cx| show_on_board(shell, &node, window, cx),
        )
    };
    let elsewhere = {
        let node = node.clone();
        item(
            "move",
            AppIcon::MoveTo,
            "ui.tree.menu.move",
            cx,
            move |shell, _, cx| open(shell, node.clone(), true, cx),
        )
    };
    match node.clone() {
        Node::Project(id) => {
            let (edited, folder, removed) = (id.clone(), id.clone(), id.clone());
            let shown = id.clone();
            let terminals = terminal::lines(shell, &id, cx);
            let own_window = item(
                "window",
                AppIcon::OwnWindow,
                "ui.task_window.open",
                cx,
                move |shell, window, cx| task_windows::show_project(shell, &shown, window, cx),
            );
            let sheet = item(
                "sheet",
                AppIcon::Project,
                "ui.sheet.open_menu",
                cx,
                move |shell, window, cx| project_sheet::open(shell, id.clone(), window, cx),
            );
            menu.child(sheet)
                .child(own_window)
                .child(write)
                .child(board)
                .child(elsewhere)
                .child(item(
                    "edit",
                    AppIcon::Edit,
                    "ui.tree.menu.edit",
                    cx,
                    move |shell, window, cx| {
                        settings::open_dialog(shell, edited.clone(), window, cx)
                    },
                ))
                .child(item(
                    "folder",
                    AppIcon::External,
                    "ui.tree.menu.folder",
                    cx,
                    move |shell, window, cx| open_folder(shell, folder.clone(), window, cx),
                ))
                .children(terminals)
                .child(
                    item(
                        "remove",
                        AppIcon::Trash,
                        "ui.tree.menu.remove",
                        cx,
                        move |shell, window, cx| ask_remove(shell, removed.clone(), window, cx),
                    )
                    .text_color(c(theme::DANGER)),
                )
        }
        Node::Group(id) => {
            let (project, group, renamed, undone) = (id.clone(), id.clone(), id.clone(), id);
            menu.child(write)
                .child(board)
                .child(item(
                    "new-project",
                    AppIcon::Project,
                    "ui.tree.menu.new_project_here",
                    cx,
                    move |shell, window, cx| {
                        settings::open_create(shell, window, cx);
                        settings::create_in(shell, project.clone());
                    },
                ))
                .child(item(
                    "new-group",
                    AppIcon::FolderAdd,
                    "ui.tree.menu.new_group_here",
                    cx,
                    move |shell, window, cx| {
                        naming::start_new(shell, Some(group.clone()), window, cx)
                    },
                ))
                .child(item(
                    "rename",
                    AppIcon::Edit,
                    "ui.tree.menu.rename",
                    cx,
                    move |shell, window, cx| naming::rename(shell, renamed.clone(), window, cx),
                ))
                .child(elsewhere)
                .child(ungroup(undone, cx))
        }
        Node::Loose => menu,
    }
}

type Act = dyn Fn(&mut Shell, &mut Window, &mut Context<Shell>);

fn row(
    id: &str,
    sign: AppIcon,
    label: &str,
    hint: &str,
    cx: &mut Context<Shell>,
    act: Box<Act>,
) -> Stateful<Div> {
    let hint = if hint.is_empty() {
        SharedString::default()
    } else {
        tr(hint)
    };
    tree_row(format!("tree-menu-{id}"), 0, sign, tr(label), hint, true)
        .min_h(px(38.))
        .text_size(theme::text_body())
        .on_click(cx.listener(move |this, _, window, cx| {
            this.open_menu = None;
            act(this, window, cx);
            cx.notify();
        }))
}

fn item(
    id: &str,
    sign: AppIcon,
    label: &str,
    cx: &mut Context<Shell>,
    act: impl Fn(&mut Shell, &mut Window, &mut Context<Shell>) + 'static,
) -> Stateful<Div> {
    row(id, sign, label, "", cx, Box::new(act))
}

fn ungroup(id: GroupId, cx: &mut Context<Shell>) -> Stateful<Div> {
    row(
        "ungroup",
        AppIcon::Ungroup,
        "ui.tree.menu.ungroup",
        "ui.tree.menu.ungroup_hint",
        cx,
        Box::new(move |shell, window, cx| moving::ungroup(shell, id.clone(), window, cx)),
    )
}

/// The groups the line can go in.
fn places(shell: &Shell, node: &Node, name: &str, cx: &mut Context<Shell>) -> Stateful<Div> {
    let title = trf("ui.tree.move.title", &[("name", name.to_owned())]);
    let mut menu = menu_box("tree-move-menu").child(menu_title(title));
    let outside = tr("ui.tree.move.outside").to_string();
    for place in destinations(&shell.store.tree, node, outside) {
        let (id, sign) = match &place.group {
            Some(id) => (format!("move-to-{id}"), AppIcon::Folder),
            None => ("move-out".to_owned(), AppIcon::NavProjects),
        };
        if place.here {
            let hint = tr("ui.tree.move.here");
            menu = menu.child(tree_row(id, place.depth, sign, place.name, hint, false));
            continue;
        }
        let (node, group) = (node.clone(), place.group);
        menu = menu.child(
            tree_row(id, place.depth, sign, place.name, "", true).on_click(cx.listener(
                move |this, _, window, cx| {
                    this.open_menu = None;
                    moving::move_to(this, node.clone(), group.clone(), window, cx);
                    cx.notify();
                },
            )),
        );
    }
    menu
}

fn show_on_board(shell: &mut Shell, node: &Node, window: &mut Window, cx: &mut Context<Shell>) {
    match node.clone() {
        Node::Project(id) => shell.set_project(Some(id), window, cx),
        Node::Group(id) => shell.set_group(id, window, cx),
        Node::Loose => return,
    }
    shell.go(Route::Board, window, cx);
}

/// Opens the folder of the project, the one of its `project.yaml`.
pub fn open_folder(shell: &mut Shell, id: ProjectId, window: &mut Window, cx: &mut Context<Shell>) {
    shell.call(
        window,
        cx,
        move |client| client.project_config(&id),
        |_, config, _, cx| {
            if let Some(dir) = config.path.parent() {
                opener::open_with_system(dir, cx);
            }
        },
    );
}

fn ask_remove(shell: &mut Shell, id: ProjectId, window: &mut Window, cx: &mut Context<Shell>) {
    let asked = id.clone();
    shell.call(
        window,
        cx,
        // A project whose file cannot be read can still be taken out.
        move |client| Ok(client.project_config(&asked).ok()),
        move |shell, config, _, cx| {
            let mut dialog = RemoveProjectDialog::new(id, &shell.store.tasks);
            if let Some(file) = config {
                let folder = file.path.parent().map(|dir| dir.to_path_buf());
                let config = file.config;
                let repos = config.repos.into_iter().map(|repo| repo.path).collect();
                dialog = dialog.with_details(config.name, folder, repos);
            }
            shell.remove_project = Some(dialog);
            cx.notify();
        },
    );
}
