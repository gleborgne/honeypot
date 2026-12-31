//! The table of the tree: its columns, and the line of a group or of a project.

use std::ops::Range;

use gpui_kit::*;

use super::moving::{self, Lifted};
use super::{Naming, compose, fold, menu, naming, tasks, worktrees};
use crate::app::Shell;
use crate::screens::board::pill;
use crate::screens::context_menu::on_right_click;
use crate::screens::project_sheet;
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trf, trn};
use honeypot_ui::theme::{self, c};
use honeypot_view::board::Group;
use honeypot_view::project_picker::place_of;
use honeypot_view::project_tree::{Counts, Head, Kind, Line, Node};
use honeypot_view::text_search::find;

/// How far a line stands from the one it is under.
const STEP: f32 = 24.;
const LEFT: f32 = 18.;
const RIGHT: f32 = 12.;
const HEAD: f32 = 50.;
/// The columns: your turn, moving, waiting, later, then the buttons.
const COLUMNS: [(&str, f32); 4] = [
    ("ui.tree.column.your_turn", 100.),
    ("ui.tree.column.moving", 100.),
    ("ui.tree.column.waiting", 100.),
    ("ui.tree.column.later", 100.),
];
const BUTTONS: f32 = 126.;

/// A line `depth` levels down, with a thin rule for each level above it.
pub(super) fn indented(depth: usize) -> Div {
    let rules = (0..depth).map(|level| {
        div()
            .absolute()
            .top_0()
            .bottom_0()
            .left(px(LEFT + level as f32 * STEP + 8.))
            .w(px(1.))
            .bg(c(theme::BORDER_STRONG))
    });
    div()
        .relative()
        .flex()
        .items_center()
        .w_full()
        .pl(px(LEFT + depth as f32 * STEP))
        .pr(px(RIGHT))
        .children(rules)
}

/// `text` with what the human looks for marked in it.
pub(super) fn marked(text: &str, query: &str) -> StyledText {
    let mark = |range: Range<usize>| {
        let style = HighlightStyle {
            background_color: Some(c(theme::ACCENT).opacity(0.35)),
            ..Default::default()
        };
        vec![(range, style)]
    };
    let found = find(text, query).map(mark).unwrap_or_default();
    StyledText::new(text.to_owned()).with_highlights(found)
}

/// Where the name of a new group is written: the end of what its parent holds.
fn place_of_new(lines: &[Line], parent: Option<&Node>) -> (usize, usize) {
    let is = |line: &Line, node: &Node| matches!(&line.kind, Kind::Head(h) if h.node == *node);
    let Some(parent) = parent else {
        let loose = lines.iter().position(|line| is(line, &Node::Loose));
        return (loose.unwrap_or(lines.len()), 0);
    };
    let Some(at) = lines.iter().position(|line| is(line, parent)) else {
        return (lines.len(), 0);
    };
    let depth = lines[at].depth;
    let after = &lines[at + 1..];
    let inside = after.iter().take_while(|line| line.depth > depth).count();
    (at + 1 + inside, depth + 1)
}

pub(super) fn table(
    shell: &Shell,
    lines: Vec<Line>,
    query: &str,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> Div {
    let new = match &shell.tree.naming {
        Some(Naming::New { parent }) => {
            let parent = parent.clone().map(Node::Group);
            Some((place_of_new(&lines, parent.as_ref()), parent))
        }
        _ => None,
    };
    let mut table = div()
        .flex()
        .flex_col()
        .overflow_hidden()
        .bg(c(theme::SURFACE))
        .border_1()
        .border_color(c(theme::BORDER))
        .rounded(theme::radius_section())
        .child(columns(shell, cx));
    let count = lines.len();
    for (ix, line) in lines.into_iter().enumerate() {
        if let Some(((at, depth), _)) = &new
            && *at == ix
        {
            table = table.child(naming::row(shell, *depth, cx));
        }
        let depth = line.depth;
        table = match line.kind {
            Kind::Head(head) => {
                let node = head.node.clone();
                let renamed = matches!((&shell.tree.naming, &node),
                    (Some(Naming::Rename(id)), Node::Group(group)) if id == group);
                if renamed {
                    table.child(naming::row(shell, depth, cx))
                } else {
                    table.child(head_row(shell, depth, head, query, cx))
                }
            }
            Kind::Task(task) => table.child(tasks::row(depth, task, query, window, cx)),
            Kind::Worktree(tree) => table.child(worktrees::row(depth, tree, cx)),
            Kind::Finished { owner, count, open } => {
                table.child(tasks::finished(depth, &owner, count, open, cx))
            }
            // Something is being written there.
            Kind::Empty(node) if matches!(&new, Some((_, Some(parent))) if *parent == node) => {
                table
            }
            Kind::Empty(node) => table.child(empty(depth, &node)),
        };
    }
    if let Some(((at, depth), _)) = new
        && at == count
    {
        table = table.child(naming::row(shell, depth, cx));
    }
    table
}

/// The names of the columns. A line dropped here goes out of the groups.
fn columns(shell: &Shell, cx: &mut Context<Shell>) -> Stateful<Div> {
    let target = shell.tree.over == Some(None);
    let name = if target {
        tr("ui.tree.move.outside")
    } else {
        tr("ui.tree.column.name")
    };
    let row = div()
        .id("tree-columns")
        .flex()
        .items_center()
        .h(px(40.))
        .pl(px(LEFT))
        .pr(px(RIGHT))
        .text_size(theme::text_secondary())
        .text_color(c(theme::TEXT_SUBTLE))
        .child(div().flex_1().min_w_0().child(name))
        .children(COLUMNS.into_iter().enumerate().map(|(ix, (key, width))| {
            let label = div()
                .flex()
                .flex_none()
                .justify_center()
                .w(px(width))
                .whitespace_nowrap()
                .child(tr(key));
            if ix < 2 {
                label
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(c(theme::TEXT))
            } else {
                label
            }
        }))
        .child(div().flex_none().w(px(BUTTONS)));
    let row = if target { outlined(row) } else { row };
    moving::target(row, None, cx)
}

/// The place a dragged line would go to.
fn outlined(row: Stateful<Div>) -> Stateful<Div> {
    row.rounded(theme::radius_small())
        .shadow(vec![BoxShadow {
            color: c(theme::TEXT),
            offset: point(px(0.), px(0.)),
            blur_radius: px(0.),
            spread_radius: px(2.),
            inset: true,
        }])
        .bg(c(theme::SURFACE_MUTED))
        .text_color(c(theme::TEXT))
        .font_weight(FontWeight::SEMIBOLD)
}

fn head_row(
    shell: &Shell,
    depth: usize,
    head: Head,
    query: &str,
    cx: &mut Context<Shell>,
) -> Stateful<Div> {
    let node = head.node.clone();
    let key = node.key();
    let open = head.open;
    let is_group = matches!(node, Node::Group(_));
    let place = match &node {
        Node::Group(id) => Some(id.clone()),
        node => place_of(&shell.store.tree, node),
    };
    let target = is_group && shell.tree.over.as_ref() == Some(&place);
    let lifted = shell.tree.lifted.as_ref() == Some(&node);

    let sign = match (&node, open) {
        (Node::Group(_), true) => AppIcon::FolderOpen,
        (Node::Group(_), false) => AppIcon::Folder,
        (Node::Project(_), _) => AppIcon::Project,
        (Node::Loose, _) => AppIcon::Inbox,
    };
    let name = div().min_w_0().truncate().font_weight(FontWeight::SEMIBOLD);
    let name = if is_group {
        name.font_family(theme::display())
            .text_size(theme::text_heading())
    } else {
        name.text_size(theme::text_lead())
    };
    let note = if target {
        Some(tr("ui.tree.drop"))
    } else if is_group {
        Some(if head.projects == 0 {
            tr("ui.tree.empty_group")
        } else {
            trn("ui.tree.projects", head.projects)
        })
    } else {
        None
    };
    let label = div()
        .flex()
        .items_center()
        .gap_2()
        .child(name.child(marked(&head.name, query)))
        .children(note.map(|note| {
            div()
                .flex_none()
                .text_size(theme::text_secondary())
                .text_color(c(theme::TEXT_SUBTLE))
                .child(note)
        }))
        .children((head.worktrees > 0).then(|| held(&key, head.worktrees)));
    let news = head.news.map(|news| {
        let emphasis = news.emphasis.into_iter().map(|range| {
            (
                range,
                HighlightStyle {
                    font_weight: Some(FontWeight::SEMIBOLD),
                    color: Some(c(theme::TEXT)),
                    ..Default::default()
                },
            )
        });
        div()
            .truncate()
            .text_size(theme::text_secondary())
            .text_color(c(theme::TEXT_STRONG_MUTED))
            .child(StyledText::new(news.text).with_highlights(emphasis))
    });
    let tip = if open {
        tr("ui.tree.fold")
    } else {
        tr("ui.tree.unfold")
    };
    let chevron = if open {
        AppIcon::ChevronDown
    } else {
        AppIcon::ChevronRight
    };

    let (click, keyed) = (key.clone(), key.clone());
    let row = focusable(
        indented(depth)
            .id(SharedString::from(format!("tree-{key}")))
            .min_h(px(if news.is_some() { 62. } else { HEAD }))
            .border_t_1()
            .border_color(c(theme::BORDER))
            .cursor_pointer()
            .role(Role::TreeItem)
            .aria_label(head.name.clone())
            .aria_expanded(open)
            .hover(|s| s.bg(c(theme::SURFACE_SOFT)))
            .on_click(cx.listener(move |_, _, _, cx| fold(click.clone(), !open, cx)))
            .on_key_down(cx.listener(move |_, event: &KeyDownEvent, _, cx| {
                match event.keystroke.key.as_str() {
                    "left" => fold(keyed.clone(), false, cx),
                    "right" => fold(keyed.clone(), true, cx),
                    _ => return,
                }
                cx.stop_propagation();
            })),
    );
    let row = if is_group {
        row.bg(c(theme::GROUP_BG))
    } else {
        row
    };
    let row = if target { outlined(row) } else { row };
    let row = if lifted { row.opacity(0.45) } else { row };
    let row = row
        .child(
            div()
                .flex()
                .flex_1()
                .min_w_0()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .flex_none()
                        .child(icon_colored(chevron, ICON, theme::TEXT_SUBTLE)),
                )
                .child(
                    div()
                        .flex_none()
                        .child(icon_colored(sign, 17., theme::TEXT_STRONG_MUTED)),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_w_0()
                        .child(label)
                        .children(news),
                ),
        )
        .children(count_cells(&key, &head.counts))
        .child(buttons(shell, &node, &head.name, cx));
    let row = with_tooltip(row, tip);
    if node == Node::Loose {
        return row;
    }
    let asked = node.clone();
    let row = on_right_click(row, cx, move |shell, at, cx| {
        menu::open_at(shell, asked.clone(), at, cx)
    });
    let row = row.on_drag(
        Lifted {
            node: node.clone(),
            name: head.name,
        },
        moving::ghost(cx),
    );
    moving::target(row, place, cx)
}

/// How many worktrees the tasks under this line hold.
fn held(key: &str, n: usize) -> Stateful<Div> {
    with_tooltip(
        div()
            .id(SharedString::from(format!("held-{key}")))
            .flex()
            .flex_none()
            .items_center()
            .gap_1()
            .pl_1()
            .text_size(theme::text_secondary())
            .text_color(c(theme::TEXT_SUBTLE))
            .child(icon(AppIcon::Branch, ICON_SMALL))
            .child(n.to_string()),
        trn("ui.board.worktrees", n),
    )
}

/// Keep the status totals visible even when the tasks are unfolded.
fn count_cells(key: &str, counts: &Counts) -> Vec<Div> {
    let numbers = [
        counts.your_turn,
        counts.moving,
        counts.waiting,
        counts.later,
    ];
    let cell = |(ix, ((label, width), n)): (usize, ((&'static str, f32), usize))| {
        let cell = div().flex().flex_none().justify_center().w(px(width));
        if n == 0 {
            return cell;
        }
        let number = match ix {
            0 => pill(n, Some(Group::YourTurn)),
            1 => pill(n, Some(Group::Moving)),
            _ => div()
                .flex()
                .items_center()
                .justify_center()
                .text_size(theme::text_secondary())
                .text_color(c(theme::TEXT_SUBTLE))
                .child(n.to_string()),
        }
        .id(SharedString::from(format!("n-{ix}-{key}")))
        .min_w(px(34.))
        .h(px(23.));
        let status = tr(label).to_string();
        cell.child(with_tooltip(
            number,
            trf("ui.tree.count", &[("status", status), ("n", n.to_string())]),
        ))
    };
    COLUMNS
        .into_iter()
        .zip(numbers)
        .enumerate()
        .map(cell)
        .collect()
}

fn buttons(shell: &Shell, node: &Node, name: &str, cx: &mut Context<Shell>) -> Div {
    let bar = div()
        .flex()
        .flex_none()
        .items_center()
        .justify_end()
        .gap_1()
        .w(px(BUTTONS));
    let named = [("name", name.to_owned())];
    let add = matches!(node, Node::Project(_)).then(|| {
        let node = node.clone();
        square_button(
            SharedString::from(format!("add-{}", node.key())),
            AppIcon::Plus,
            vec![trf("ui.tree.add_task", &named)],
            SquareKind::Outline,
        )
        .size(px(34.))
        .on_click(cx.listener(move |this, _, window, cx| {
            cx.stop_propagation();
            compose::start(this, node.clone(), window, cx);
        }))
    });
    let sheet = match node {
        Node::Project(id) => Some(project_sheet::sheet_button(shell, id, "tree", cx)),
        _ => None,
    };
    let more = (*node != Node::Loose).then(|| menu::button(shell, node, name, cx));
    bar.children(sheet).children(add).children(more)
}

fn empty(depth: usize, node: &Node) -> Div {
    let key = match node {
        Node::Group(_) => "ui.tree.empty.group",
        _ => "ui.tree.empty.project",
    };
    indented(depth).min_h(px(40.)).child(muted(tr(key)).pl_2())
}
