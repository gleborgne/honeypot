//! The Projects view: the groups, the projects in them, and under each project its tasks by
//! status. The tree is arranged here (drag and drop, or the menu of a line), and a task is
//! created right under its project. The lines come from `honeypot_view::project_tree`.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use gpui_kit::component::input::{Input, InputEvent, InputState, TextareaState};
use gpui_kit::*;
use honeypot_core::{GroupId, RemovedGroup};
use jiff::Timestamp;

use crate::app::Shell;
use crate::prefs;
use crate::screens::project_form::text_input;
use honeypot_ui::components::*;
use honeypot_ui::i18n::tr;
use honeypot_ui::theme::{self, c};
use honeypot_view::project_tree::{self, Look, Node};

mod compose;
mod demos;
mod lines;
mod menu;
mod moving;
mod naming;
mod tasks;

pub use demos::demo;
pub use moving::{show_added, show_changed};

/// How long the last action stays said at the bottom of the screen.
const SAID_FOR: Duration = Duration::from_secs(10);
/// The page never gets wider: a line must be read in one look.
const PAGE: f32 = 1720.;

pub struct TreeState {
    scroll: ScrollHandle,
    /// What just opened must be seen: the page scrolls to it once.
    show: Rc<Cell<bool>>,
    search: Entity<InputState>,
    /// Only what has a task started and not finished.
    running_only: bool,
    /// The line whose menu is open (with [`super::pickers::Menu::Tree`]).
    menu: Option<Node>,
    /// That menu shows where the line can go.
    moving: bool,
    naming: Option<Naming>,
    name: Entity<InputState>,
    /// The line a task is being written under.
    compose: Option<Node>,
    text: Entity<TextareaState>,
    /// What the new task misses, in its box.
    missing: Option<&'static str>,
    /// The creation is on its way.
    busy: bool,
    notice: Option<Notice>,
    /// Counts the notices, so that an old timer does not close a newer one.
    said: usize,
    /// The line being dragged, and the place under the mouse (`None` inside: out of the groups).
    lifted: Option<Node>,
    pub over: Option<Option<GroupId>>,
}

/// The group whose name is being written.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Naming {
    New { parent: Option<GroupId> },
    Rename(GroupId),
}

/// What was just done, with the way back.
struct Notice {
    text: SharedString,
    undo: Option<Undo>,
}

#[derive(Clone)]
enum Undo {
    /// Back where it was.
    Place(Node, Option<GroupId>),
    Restore(RemovedGroup),
}

impl TreeState {
    pub fn new(window: &mut Window, cx: &mut Context<Shell>) -> Self {
        let name = text_input(tr("ui.tree.name.placeholder"), window, cx);
        cx.subscribe_in(
            &name,
            window,
            |shell: &mut Shell, _, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    naming::keep(shell, window, cx);
                }
            },
        )
        .detach();
        Self {
            scroll: ScrollHandle::default(),
            show: Rc::default(),
            search: text_input(tr("ui.tree.search"), window, cx),
            running_only: false,
            menu: None,
            moving: false,
            naming: None,
            name,
            compose: None,
            text: compose::text_box(window, cx),
            missing: None,
            busy: false,
            notice: None,
            said: 0,
            lifted: None,
            over: None,
        }
    }
}

/// Esc: drops the name being written, else closes the box of a new task when it is empty (the
/// words written there are only lost with "Cancel").
pub fn close(shell: &mut Shell, cx: &App) -> bool {
    let st = &mut shell.tree;
    if st.naming.take().is_some() {
        return true;
    }
    let empty = st.text.read(cx).value().trim().is_empty();
    empty && st.compose.take().is_some()
}

/// A row that opens somewhere in the tree: the page scrolls until all of it shows.
fn shown(shell: &Shell, row: Div) -> Div {
    let (scroll, show) = (shell.tree.scroll.clone(), shell.tree.show.clone());
    div()
        .w_full()
        .child(row)
        .on_children_prepainted(move |rows, window, _| {
            let Some(row) = rows.first().filter(|_| show.take()) else {
                return;
            };
            let page = scroll.bounds();
            let below = row.bottom() - page.bottom();
            let above = page.top() - row.top();
            let mut offset = scroll.offset();
            if below > px(0.) {
                offset.y -= below + px(16.);
            } else if above > px(0.) {
                offset.y += above + px(16.);
            } else {
                return;
            }
            scroll.set_offset(offset);
            window.refresh();
        })
}

/// Folds or unfolds a line, by its key.
fn fold(key: String, open: bool, cx: &mut Context<Shell>) {
    prefs::set_tree_open([(key, open)]);
    cx.notify();
}

fn say(
    shell: &mut Shell,
    text: SharedString,
    undo: Option<Undo>,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    let st = &mut shell.tree;
    st.notice = Some(Notice { text, undo });
    st.said += 1;
    let said = st.said;
    cx.spawn_in(window, async move |this, cx| {
        cx.background_executor().timer(SAID_FOR).await;
        let _ = this.update(cx, |shell, cx| {
            if shell.tree.said == said {
                shell.tree.notice = None;
                cx.notify();
            }
        });
    })
    .detach();
    cx.notify();
}

pub fn render(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) -> AnyElement {
    if !cx.has_active_drag() {
        shell.tree.lifted = None;
        shell.tree.over = None;
    }
    let store = &shell.store;
    let board = honeypot_view::board::board(
        &store.board,
        &store.tasks,
        &store.inbox,
        None,
        Timestamp::now(),
    );
    let query = shell.tree.search.read(cx).value();
    let open = prefs::tree_open();
    let look = Look {
        query: &query,
        running_only: shell.tree.running_only,
        open: &open,
    };
    let lines = project_tree::lines(&store.tree, &store.projects, &board, look);
    let title = project_tree::title(store.projects.len(), &board);
    let nothing = store.projects.is_empty() && store.tree.groups.is_empty();
    let first = store.tree.groups.is_empty() && !nothing && shell.tree.naming.is_none();

    let nodes = project_tree::nodes(&store.tree, &store.projects);
    let any_open = project_tree::any_open(&nodes, &open);
    let head = div()
        .flex()
        .flex_wrap()
        .items_center()
        .justify_between()
        .gap_x_4()
        .gap_y_3()
        .child(
            div()
                .text_size(px(28.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(title),
        )
        .child(toolbar(shell, nodes, any_open, cx));

    let table = if lines.is_empty() && shell.tree.naming.is_none() {
        let why = if !query.trim().is_empty() {
            "ui.tree.empty.query"
        } else if nothing {
            "ui.tree.empty.projects"
        } else {
            "ui.tree.empty.running"
        };
        div()
            .py(px(80.))
            .flex()
            .flex_col()
            .items_center()
            .child(empty_state_icon(AppIcon::NavProjects, tr(why)))
            .into_any_element()
    } else {
        lines::table(shell, lines, &query, window, cx).into_any_element()
    };

    let page = div()
        .flex()
        .flex_col()
        .gap(px(20.))
        .w_full()
        .max_w(px(PAGE))
        .mx_auto()
        .px(px(32.))
        .pt(px(28.))
        .pb(px(88.))
        .child(head)
        .children(first.then(|| first_visit(cx)))
        .child(table);
    div()
        .relative()
        .size_full()
        .child(
            div()
                .id("tree")
                .size_full()
                .overflow_y_scroll()
                .track_scroll(&shell.tree.scroll)
                .child(page),
        )
        .children(notice(shell, cx))
        .into_any_element()
}

fn toolbar(shell: &Shell, nodes: Vec<Node>, any_open: bool, cx: &mut Context<Shell>) -> Div {
    let search = Input::new(&shell.tree.search)
        .prefix(icon_colored(
            AppIcon::Search,
            ICON_SMALL,
            theme::TEXT_SUBTLE,
        ))
        .cleanable(true)
        .aria_label(tr("ui.tree.search"))
        .min_h(px(TALL));
    let on = shell.tree.running_only;
    let label = tr("ui.tree.running_only");
    let running = focusable(
        div()
            .id("tree-running")
            .flex()
            .flex_none()
            .items_center()
            .h(px(TALL))
            .px(px(14.))
            .rounded(theme::radius())
            .border_1()
            .cursor_pointer()
            .role(Role::Button)
            .aria_label(label.clone())
            .aria_selected(on)
            .on_click(cx.listener(|this, _, _, cx| {
                this.tree.running_only = !this.tree.running_only;
                cx.notify();
            })),
    )
    .child(label);
    let running = if on {
        running
            .border_color(c(theme::TEXT))
            .bg(c(theme::SURFACE_MUTED))
            .font_weight(FontWeight::SEMIBOLD)
    } else {
        running
            .border_color(c(theme::BORDER_STRONG))
            .bg(c(theme::SURFACE))
            .hover(|s| s.bg(c(theme::SURFACE_SOFT)))
    };
    let (sign, tip) = if any_open {
        (AppIcon::FoldAll, tr("ui.tree.fold_all"))
    } else {
        (AppIcon::UnfoldAll, tr("ui.tree.unfold_all"))
    };
    let folds = square_button("tree-fold-all", sign, vec![tip], SquareKind::Ghost).on_click(
        cx.listener(move |_, _, _, cx| {
            // Everything folds; what unfolds is the groups, so that the projects show.
            prefs::set_tree_open(
                nodes
                    .iter()
                    .map(|n| (n.key(), !any_open && matches!(n, Node::Group(_)))),
            );
            cx.notify();
        }),
    );
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap_2()
        .child(div().w(px(280.)).child(search))
        .child(running)
        .child(folds)
        .child(
            div()
                .flex_none()
                .w(px(1.))
                .h(px(24.))
                .mx_1()
                .bg(c(theme::BORDER)),
        )
        .child(
            tall(button_with_icon(
                "tree-new-group",
                AppIcon::FolderAdd,
                tr("ui.tree.new_group"),
                BtnKind::Secondary,
            ))
            .on_click(cx.listener(|this, _, window, cx| naming::start_new(this, None, window, cx))),
        )
        .child(
            tall(button_with_icon(
                "tree-new-project",
                AppIcon::Project,
                tr("ui.tree.new_project"),
                BtnKind::Secondary,
            ))
            .on_click(cx.listener(|this, _, window, cx| {
                crate::screens::settings::open_create(this, window, cx)
            })),
        )
}

/// What the groups are for, until there is one.
fn first_visit(cx: &mut Context<Shell>) -> Div {
    div()
        .flex()
        .items_center()
        .justify_between()
        .gap_4()
        .px(px(18.))
        .py(px(14.))
        .bg(c(theme::SURFACE))
        .border_1()
        .border_color(c(theme::BORDER))
        .rounded(theme::radius_section())
        .child(div().flex_1().min_w_0().child(tr("ui.tree.first")))
        .child(
            tall(button_with_icon(
                "tree-first-group",
                AppIcon::FolderAdd,
                tr("ui.tree.first_button"),
                BtnKind::Primary,
            ))
            .flex_none()
            .on_click(cx.listener(|this, _, window, cx| naming::start_new(this, None, window, cx))),
        )
}

/// What was just done, at the bottom of the screen, with "Undo".
fn notice(shell: &Shell, cx: &mut Context<Shell>) -> Option<Div> {
    let notice = shell.tree.notice.as_ref()?;
    let action = |id: &'static str, label: SharedString| {
        focusable(
            div()
                .id(id)
                .flex()
                .flex_none()
                .items_center()
                .h(px(32.))
                .px_2()
                .rounded(theme::radius_small())
                .cursor_pointer()
                .role(Role::Button)
                .aria_label(label)
                .hover(|s| s.bg(c(theme::TEXT_STRONG_MUTED))),
        )
    };
    let undo = notice.undo.clone().map(|undo| {
        let label = tr("ui.tree.undo");
        action("tree-undo", label.clone())
            .font_weight(FontWeight::SEMIBOLD)
            .child(label)
            .on_click(cx.listener(move |this, _, window, cx| {
                this.tree.notice = None;
                moving::undo(this, undo.clone(), window, cx);
            }))
    });
    let close = action("tree-notice-close", tr("ui.icons.close"))
        .child(icon(AppIcon::Close, ICON_SMALL))
        .on_click(cx.listener(|this, _, _, cx| {
            this.tree.notice = None;
            cx.notify();
        }));
    let card = div()
        .id("tree-notice")
        .occlude()
        .flex()
        .items_center()
        .gap_2()
        .max_w(px(720.))
        .pl_4()
        .pr_2()
        .py_2()
        .rounded(theme::radius_menu())
        .bg(c(theme::TEXT))
        .text_color(c(theme::SURFACE))
        .shadow_lg()
        .child(div().min_w_0().truncate().child(notice.text.clone()))
        .children(undo)
        .child(close);
    Some(
        div()
            .absolute()
            .bottom(px(24.))
            .left_0()
            .right_0()
            .flex()
            .justify_center()
            .child(card),
    )
}
