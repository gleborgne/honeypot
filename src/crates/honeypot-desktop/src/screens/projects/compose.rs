//! "+" on a line of the tree: the New task dialog, already linked to that project or group.

use gpui_kit::*;

use super::fold;
use crate::app::Shell;
use crate::screens::new_task;
use honeypot_client::Links;
use honeypot_view::project_picker;
use honeypot_view::project_tree::Node;

/// Opens the dialog. The line unfolds: the new task shows under it.
pub(super) fn start(shell: &mut Shell, node: Node, window: &mut Window, cx: &mut Context<Shell>) {
    fold(node.key(), true, cx);
    let links = project_picker::toggle(&shell.store.tree, &Links::default(), &node);
    new_task::open(shell, window, cx);
    shell.new_task.link_to(links);
}
