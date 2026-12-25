//! What a task is linked to: groups and projects as chips, then "+" with the tree of the groups
//! to choose from. The rows of the tree also serve the project filter and "Move to…".

use gpui_kit::component::input::{Input, InputState};
use gpui_kit::*;
use honeypot_core::ProjectTree;

use crate::app::Shell;
use crate::screens::pickers::{Menu, Place, below, menu_title};
use crate::screens::project_form::text_input;
use honeypot_client::*;
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trn};
use honeypot_ui::theme::{self, c};
use honeypot_view::project_picker::{self, Pick, PickLine, Unfolded};
use honeypot_view::project_tree::Node;

type SetLinks = fn(&mut Shell, Links, &mut Window, &mut Context<Shell>);

/// The width of a menu that shows the tree.
const MENU: f32 = 320.;
/// How far a line stands from the one it is under.
const STEP: f32 = 18.;
/// The room of the arrow that folds a group.
const ARROW: f32 = 30.;

/// The search box at the top of these menus: one for all, only one menu is open at a time.
pub fn search_box(window: &mut Window, cx: &mut Context<Shell>) -> Entity<InputState> {
    text_input(tr("ui.pick.search"), window, cx)
}

/// Empties the search box, puts the cursor in it and folds the groups, for a menu that opens.
pub fn start_search(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    shell.picker_unfolded.clear();
    shell.picker_search.update(cx, |i, cx| {
        i.set_value("", window, cx);
        i.set_placeholder(tr("ui.pick.search"), window, cx);
        i.focus(window, cx);
    });
}

pub fn open(shell: &mut Shell, place: Place, window: &mut Window, cx: &mut Context<Shell>) {
    shell.open_menu = Some(Menu::Projects(place));
    start_search(shell, window, cx);
    cx.notify();
}

/// The icon of a line of the tree.
pub fn mark(node: &Node) -> AppIcon {
    match node {
        Node::Group(_) => AppIcon::Folder,
        Node::Project(_) => AppIcon::Project,
        Node::Loose => AppIcon::Inbox,
    }
}

/// The box of a menu that shows the tree, with its search on top. `rows` scroll.
pub fn tree_menu(shell: &Shell, id: &'static str, rows: Div) -> Stateful<Div> {
    let search = Input::new(&shell.picker_search)
        .prefix(icon_colored(
            AppIcon::Search,
            ICON_SMALL,
            theme::TEXT_SUBTLE,
        ))
        .aria_label(tr("ui.pick.search"));
    div()
        .id(id)
        .occlude()
        .w(px(MENU))
        .p_1()
        .flex()
        .flex_col()
        .gap_1()
        .bg(c(theme::SURFACE))
        .border_1()
        .border_color(c(theme::BORDER_STRONG))
        .rounded(theme::radius_menu())
        .shadow(theme::shadow_floating())
        .child(search)
        .child(
            div()
                .id("tree-menu-rows")
                .max_h(px(360.))
                .overflow_y_scroll()
                .child(rows.flex().flex_col()),
        )
}

/// A line of the tree in a menu. `active`: it can be clicked.
pub fn tree_row(
    id: String,
    depth: usize,
    mark: AppIcon,
    name: impl Into<SharedString>,
    hint: impl Into<SharedString>,
    active: bool,
) -> Stateful<Div> {
    let (name, hint) = (name.into(), hint.into());
    let row = div()
        .id(SharedString::from(id))
        .flex()
        .flex_none()
        .items_center()
        .gap_2()
        .min_h(px(34.))
        .pl(px(8. + depth as f32 * STEP))
        .pr_2()
        .rounded(theme::radius_small())
        .text_size(theme::text_secondary())
        .child(icon_colored(mark, ICON_SMALL, theme::TEXT_SUBTLE))
        .child(div().flex_1().min_w_0().truncate().child(name.clone()))
        .children((!hint.is_empty()).then(|| {
            div()
                .flex_none()
                .text_size(theme::text_meta())
                .text_color(c(theme::TEXT_SUBTLE))
                .child(hint)
        }));
    if !active {
        return row.text_color(c(theme::TEXT_SUBTLE));
    }
    focusable(
        row.cursor_pointer()
            .role(Role::MenuItem)
            .aria_label(name)
            .hover(|s| s.bg(c(theme::SURFACE_MUTED))),
    )
}

/// A line of a tree that folds: the arrow of a group, then its `row` (made with a depth of 0).
/// Nothing is added when there is no group.
pub fn foldable(
    tree: &ProjectTree,
    line: Option<&PickLine>,
    row: Stateful<Div>,
    cx: &mut Context<Shell>,
) -> Div {
    let whole = div().flex().flex_none().items_center();
    let row = row.flex_1().min_w_0();
    if tree.groups.is_empty() {
        return whole.child(row);
    }
    let arrow = line.and_then(|line| match (&line.node, line.folded) {
        (Node::Group(id), Some(folded)) => {
            let (sign, label) = if folded {
                (AppIcon::ChevronRight, "ui.tree.unfold")
            } else {
                (AppIcon::ChevronDown, "ui.tree.fold")
            };
            let key = SharedString::from(format!("pick-fold-{id}"));
            let id = id.clone();
            Some(
                icon_button(key, sign, tr(label), IconBtnKind::Ghost)
                    .aria_label(format!("{} {}", tr(label), line.name))
                    .aria_expanded(!folded)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if !this.picker_unfolded.remove(&id) {
                            this.picker_unfolded.insert(id.clone());
                        }
                        cx.notify();
                    })),
            )
        }
        _ => None,
    });
    let depth = line.map_or(0, |line| line.depth);
    whole
        .pl(px(depth as f32 * STEP))
        .child(div().flex().flex_none().w(px(ARROW)).children(arrow))
        .child(row)
}

/// The line is the one chosen.
pub fn picked(row: Stateful<Div>) -> Stateful<Div> {
    row.bg(c(theme::SURFACE_MUTED))
        .font_weight(FontWeight::SEMIBOLD)
        .child(icon(AppIcon::Check, ICON_SMALL))
}

/// "4 projects" for a group, nothing for a project.
pub fn size_hint(line: &PickLine) -> SharedString {
    match line.node {
        Node::Group(_) if line.projects == 0 => tr("ui.tree.empty_group"),
        Node::Group(_) => trn("ui.tree.projects", line.projects),
        _ => SharedString::default(),
    }
}

/// The groups, then the projects, as chips with their remove button; then "+" with the tree.
pub fn chips(
    shell: &Shell,
    place: Place,
    links: &Links,
    set: SetLinks,
    cx: &mut Context<Shell>,
) -> Div {
    let store = place.side(shell);
    let mut row = div().flex().flex_wrap().items_center().gap_2();
    let groups = links.groups.iter().map(|id| {
        let name = store.tree.name(id).unwrap_or_default().to_owned();
        let known = Links {
            projects: Vec::new(),
            groups: vec![id.clone()],
        };
        let size = known.scope(&store.tree).len();
        (Node::Group(id.clone()), name, Some(size))
    });
    let projects = links.projects.iter();
    let projects = projects.map(|id| (Node::Project(id.clone()), store.project_name(id), None));
    for (node, name, size) in groups.chain(projects) {
        row = row.child(chip(place, links, node, name, size, set, cx));
    }
    if store.projects.is_empty() && store.tree.groups.is_empty() {
        return row;
    }
    let menu = Menu::Projects(place);
    let open_now = shell.open_menu == Some(menu);
    let label = tr("ui.thread.projects.add");
    let add = square_button(
        SharedString::from(format!("link-{place:?}")),
        AppIcon::Plus,
        // Over the open menu, the tooltip would hide the search.
        if open_now {
            Vec::new()
        } else {
            vec![label.clone()]
        },
        SquareKind::Outline,
    )
    .aria_label(label)
    .on_click(cx.listener(move |this, _, window, cx| {
        if this.open_menu == Some(menu) {
            this.open_menu = None;
            cx.notify();
        } else {
            open(this, place, window, cx);
        }
    }));
    let list = open_now.then(|| links_menu(shell, place, links, set, cx));
    // Without a link the button says what it is for.
    let empty = links
        .is_empty()
        .then(|| muted(tr("ui.pick.no_project")).flex_none());
    row.child(div().relative().flex_none().child(add).children(list))
        .children(empty)
}

fn chip(
    place: Place,
    links: &Links,
    node: Node,
    name: String,
    size: Option<usize>,
    set: SetLinks,
    cx: &mut Context<Shell>,
) -> Stateful<Div> {
    let key = node.key();
    let label = div().min_w_0().truncate().child(name);
    let links = links.clone();
    let chip = div()
        .id(SharedString::from(format!("linked-{place:?}-{key}")))
        .flex()
        .items_center()
        .gap_1p5()
        .h(px(34.))
        .max_w(px(280.))
        .pl(px(10.))
        .pr_1()
        .rounded(theme::radius_small())
        .border_1()
        .border_color(c(theme::BORDER))
        .bg(c(theme::SURFACE))
        .text_size(theme::text_secondary());
    let chip = match size {
        Some(size) => with_tooltip(
            chip.child(icon_colored(
                AppIcon::Folder,
                ICON_SMALL,
                theme::TEXT_SUBTLE,
            ))
            .child(label.font_weight(FontWeight::MEDIUM)),
            match size {
                0 => tr("ui.pick.empty_group"),
                n => trn("ui.tree.projects", n),
            },
        ),
        None => chip.child(label.font_family(theme::mono())),
    };
    chip.child(
        icon_button(
            SharedString::from(format!("unlink-{place:?}-{key}")),
            AppIcon::Close,
            tr("ui.thread.projects.remove"),
            IconBtnKind::Ghost,
        )
        .flex_none()
        .on_click(cx.listener(move |this, _, window, cx| {
            let rest = project_picker::toggle(&place.side(this).tree, &links, &node);
            set(this, rest, window, cx);
            cx.notify();
        })),
    )
}

fn links_menu(
    shell: &Shell,
    place: Place,
    links: &Links,
    set: SetLinks,
    cx: &mut Context<Shell>,
) -> Div {
    let store = place.side(shell);
    let query = shell.picker_search.read(cx).value();
    let unfolded = Unfolded::Only(&shell.picker_unfolded);
    let lines = project_picker::lines(&store.tree, &store.projects, links, &query, unfolded);
    let mut rows = div();
    if lines.is_empty() {
        rows = rows.child(menu_title(tr("ui.pick.none_found")));
    }
    for line in lines {
        let covered = line.pick == Pick::Covered;
        let hint = if covered {
            tr("ui.pick.covered")
        } else {
            size_hint(&line)
        };
        let id = format!("link-{}", line.node.key());
        let name = line.name.clone();
        let row = tree_row(id, 0, mark(&line.node), name, hint, !covered);
        if covered {
            rows = rows.child(foldable(&store.tree, Some(&line), row, cx));
            continue;
        }
        let row = if line.pick == Pick::Yes {
            picked(row)
        } else {
            row
        };
        let (links, node) = (links.clone(), line.node.clone());
        let row = row.on_click(cx.listener(move |this, _, window, cx| {
            this.open_menu = None;
            let links = project_picker::toggle(&place.side(this).tree, &links, &node);
            set(this, links, window, cx);
            cx.notify();
        }));
        rows = rows.child(foldable(&store.tree, Some(&line), row, cx));
    }
    below(tree_menu(shell, "projects-menu", rows), false)
}
