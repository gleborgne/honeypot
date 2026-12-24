//! Arranging the tree: a line dragged onto a group, or sent there from its menu, and the way
//! back.

use gpui_kit::*;
use honeypot_core::{GroupId, ProjectId};

use super::{Undo, fold, say};
use crate::app::{Route, Shell};
use crate::screens::add_folder;
use crate::screens::link_picker::mark;
use honeypot_client::{ClientResult, ServiceClient};
use honeypot_ui::components::*;
use honeypot_ui::i18n::{trf, trn};
use honeypot_ui::theme::{self, c};
use honeypot_view::project_picker::{can_move, place_of};
use honeypot_view::project_tree::Node;

/// The line held by the mouse.
#[derive(Clone)]
pub(super) struct Lifted {
    pub node: Node,
    pub name: String,
}

/// What follows the mouse.
pub(super) struct Ghost(Lifted);

impl Render for Ghost {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .items_center()
            .gap_2()
            .h(px(40.))
            .px_3()
            .max_w(px(320.))
            .rounded(theme::radius_small())
            .border_1()
            .border_color(c(theme::BORDER_STRONG))
            .bg(c(theme::SURFACE))
            .shadow(theme::shadow_floating())
            .text_size(theme::text_body())
            .text_color(c(theme::TEXT))
            .font_family(match self.0.node {
                Node::Project(_) => theme::mono(),
                _ => theme::sans(),
            })
            .child(icon(mark(&self.0.node), ICON))
            .child(div().min_w_0().truncate().child(self.0.name.clone()))
    }
}

/// Called when a line starts to be dragged: the screen shows it as lifted.
pub(super) fn ghost(
    cx: &mut Context<Shell>,
) -> impl Fn(&Lifted, Point<Pixels>, &mut Window, &mut App) -> Entity<Ghost> + 'static {
    let weak = cx.weak_entity();
    move |lifted, _, _, app| {
        let node = lifted.node.clone();
        let _ = weak.update(app, |shell, cx| {
            shell.tree.lifted = Some(node);
            cx.notify();
        });
        let lifted = lifted.clone();
        app.new(|_| Ghost(lifted))
    }
}

/// A row where a line can be dropped, to go in `place`.
pub(super) fn target(
    row: Stateful<Div>,
    place: Option<GroupId>,
    cx: &mut Context<Shell>,
) -> Stateful<Div> {
    let (dropped, folder, held) = (place.clone(), place.clone(), place.clone());
    row.on_drag_move(
        cx.listener(move |this, event: &DragMoveEvent<Lifted>, _, cx| {
            if !event.bounds.contains(&event.event.position) {
                return;
            }
            let node = &event.drag(cx).node;
            let tree = &this.store.tree;
            let useful = can_move(tree, node, place.as_ref()) && place_of(tree, node) != place;
            let over = useful.then(|| place.clone());
            if this.tree.over != over {
                this.tree.over = over;
                cx.notify();
            }
        }),
    )
    .on_drop(cx.listener(move |this, lifted: &Lifted, window, cx| {
        this.tree.lifted = None;
        this.tree.over = None;
        cx.notify();
        move_to(this, lifted.node.clone(), dropped.clone(), window, cx);
    }))
    // A folder of the computer, to add as a project there.
    .on_drag_move(
        cx.listener(move |this, event: &DragMoveEvent<ExternalPaths>, _, cx| {
            if this.add_folder.holds_folder() && event.bounds.contains(&event.event.position) {
                this.tree.over = Some(held.clone());
                cx.notify();
            }
        }),
    )
    .on_drop(cx.listener(move |this, paths: &ExternalPaths, window, cx| {
        add_folder::propose(this, paths, folder.clone(), window, cx);
    }))
}

/// Shows projects just added, in the group they went to, and says it.
pub fn show_added(
    shell: &mut Shell,
    names: Vec<String>,
    group: Option<GroupId>,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    shell.store.refresh();
    shell.go(Route::Projects, window, cx);
    let tree = &shell.store.tree;
    let above: Vec<GroupId> = group.iter().flat_map(|g| tree.path(g)).cloned().collect();
    for id in above {
        fold(Node::Group(id).key(), true, cx);
    }
    let into = group.map(|id| name_of(shell, &Node::Group(id)));
    let text = match (names.as_slice(), into) {
        ([name], Some(group)) => trf(
            "ui.folder.added_in",
            &[("name", name.clone()), ("group", group)],
        ),
        ([name], None) => trf("ui.folder.added", &[("name", name.clone())]),
        (many, _) => trn("ui.folder.added_many", many.len()),
    };
    say(shell, text, None, window, cx);
}

fn put(client: &dyn ServiceClient, node: &Node, group: Option<&GroupId>) -> ClientResult<()> {
    match node {
        Node::Group(id) => client.move_group(id, group),
        Node::Project(id) => client.place_project(id, group),
        Node::Loose => Ok(()),
    }
}

fn name_of(shell: &Shell, node: &Node) -> String {
    match node {
        Node::Group(id) => shell.store.tree.name(id).unwrap_or_default().to_owned(),
        Node::Project(id) => shell.store.project_name(id),
        Node::Loose => String::new(),
    }
}

/// Puts a line in a group, or out of the groups.
pub(super) fn move_to(
    shell: &mut Shell,
    node: Node,
    group: Option<GroupId>,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    let tree = &shell.store.tree;
    let from = place_of(tree, &node);
    if from == group || !can_move(tree, &node, group.as_ref()) {
        return;
    }
    let name = name_of(shell, &node);
    let (sent, to) = (node.clone(), group.clone());
    shell.call(
        window,
        cx,
        move |client| put(client, &sent, to.as_ref()),
        move |shell, (), window, cx| {
            let text = match group {
                Some(id) => {
                    let into = Node::Group(id);
                    // It must be seen where it went.
                    fold(into.key(), true, cx);
                    let group = name_of(shell, &into);
                    trf("ui.tree.said.moved_in", &[("name", name), ("group", group)])
                }
                None => trf("ui.tree.said.moved_out", &[("name", name)]),
            };
            say(shell, text, Some(Undo::Place(node, from)), window, cx);
        },
    );
}

/// Undoes a group: what it holds goes up one level.
pub(super) fn ungroup(
    shell: &mut Shell,
    id: GroupId,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    let node = Node::Group(id.clone());
    let name = name_of(shell, &node);
    let above = place_of(&shell.store.tree, &node);
    let above = above.map(|id| name_of(shell, &Node::Group(id)));
    shell.call(
        window,
        cx,
        move |client| client.remove_group(&id),
        move |shell, removed, window, cx| {
            let text = match above {
                Some(group) => trf(
                    "ui.tree.said.undone_in",
                    &[("name", name), ("group", group)],
                ),
                None => trf("ui.tree.said.undone_out", &[("name", name)]),
            };
            say(shell, text, Some(Undo::Restore(removed)), window, cx);
        },
    );
}

pub(super) fn undo(shell: &mut Shell, undo: Undo, window: &mut Window, cx: &mut Context<Shell>) {
    shell.call(
        window,
        cx,
        move |client| match undo {
            Undo::Place(node, group) => put(client, &node, group.as_ref()),
            Undo::Restore(removed) => client.restore_group(&removed),
        },
        |_, (), _, _| {},
    );
    cx.notify();
}

/// A project was changed in its window: says so, under its name of now.
pub fn show_changed(
    shell: &mut Shell,
    project: &ProjectId,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    shell.store.refresh();
    let name = shell.store.project_name(project);
    let text = trf("ui.edit_project.changed", &[("name", name)]);
    say(shell, text, None, window, cx);
}
