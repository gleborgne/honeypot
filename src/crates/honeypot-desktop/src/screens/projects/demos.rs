//! `--screen tree-…`: the Projects view with a menu, a name or a new task already open.

use gpui_kit::*;

use super::{compose, menu, moving, naming};
use crate::app::Shell;
use crate::prefs;
use crate::screens::project_form::set_text;
use crate::screens::settings;
use honeypot_view::project_tree::Node;

/// Puts the view in the state `name` stands for. Does nothing for another name.
pub fn demo(shell: &mut Shell, name: &str, window: &mut Window, cx: &mut Context<Shell>) {
    let project = Node::Project("honeypot".into());
    let group = Node::Group("g-inwink".into());
    match name {
        "tree-open" => prefs::set_tree_open([(project.key(), true), (project.done_key(), true)]),
        "tree-menu" => menu::open(shell, project, false, cx),
        "tree-menu-group" => menu::open(shell, group, false, cx),
        "tree-move" => menu::open(shell, project, true, cx),
        "tree-compose" => compose::start(shell, project, window, cx),
        "tree-naming" => naming::start_new(shell, Some("g-inwink".into()), window, cx),
        "tree-moved" => moving::move_to(shell, project, Some("g-inwink".into()), window, cx),
        "tree-search" => set_text(&shell.tree.search, "site", window, cx),
        "tree-edit" => settings::open_dialog(shell, "honeypot".into(), window, cx),
        "tree-first" => {
            let groups: Vec<_> = shell.store.tree.groups.keys().cloned().collect();
            for id in groups {
                let _ = shell.store.client.remove_group(&id);
            }
            shell.store.refresh();
        }
        _ => {}
    }
}
