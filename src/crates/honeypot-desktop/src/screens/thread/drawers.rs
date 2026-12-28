//! The column of the open task: its name, then sections stacked like drawers. One is open at a
//! time and takes all the height. Folded, the column leaves one icon per section.

use gpui_kit::*;

use super::{agent_list, files_drawer, git_actions, git_drawer, reload};
use crate::app::Shell;
use crate::prefs;
use crate::screens::board::mono_label;
use crate::screens::launch::LaunchDialog;
use crate::screens::machine_notice;
use crate::screens::points::note_at;
use crate::screens::{prepare, task_filter};
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trn};
use honeypot_ui::theme::{self, c};
use honeypot_view::board::{Row, agent_words, is_held_by_you};
use honeypot_view::branches;
use honeypot_view::points;
use honeypot_view::row_actions::{LaunchBlocker, launch_blocker};
use honeypot_view::thread::{self as model, AgentGroup, AgentState};

/// The folded column.
pub(super) const STRIP_WIDTH: f32 = 52.;

/// Space at left of what the column says.
pub(super) const SIDE: f32 = 18.;

/// A section of the column. Its place in [`Drawer::ALL`] is its place in the preferences.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Drawer {
    Agents,
    Git,
    Files,
    Points,
}

impl Drawer {
    pub(super) const ALL: [Self; 4] = [Self::Agents, Self::Git, Self::Files, Self::Points];

    pub(super) fn is_open(self) -> bool {
        Self::ALL
            .iter()
            .position(|drawer| *drawer == self)
            .is_some_and(prefs::drawer_open)
    }

    pub(super) fn open(self) {
        if let Some(ix) = Self::ALL.iter().position(|drawer| *drawer == self) {
            prefs::set_drawer_open(ix, true);
        }
    }

    fn title(self) -> SharedString {
        match self {
            Self::Agents => tr("ui.thread.agents.title"),
            Self::Git => tr("ui.thread.git.title"),
            Self::Files => tr("ui.thread.files.title"),
            Self::Points => tr("ui.points.tab"),
        }
    }

    fn icon(self) -> AppIcon {
        match self {
            Self::Agents => AppIcon::Agent,
            Self::Git => AppIcon::Branch,
            Self::Files => AppIcon::Folder,
            Self::Points => AppIcon::Points,
        }
    }
}

/// What a section says when it is closed; `alert`: something waits for the human.
struct Note {
    text: SharedString,
    alert: bool,
}

/// The agents of the open task, in the words of the Board.
pub(super) fn agent_groups(shell: &Shell, row: &Row) -> Vec<AgentGroup> {
    let mut groups = model::agent_groups(
        &shell.thread.runs,
        &shell.thread.thread,
        task_filter::scene(shell).now,
    );
    let scene = task_filter::scene(shell);
    model::tell_agents(&mut groups, &agent_words(row, &scene));
    model::add_reviewer(&mut groups, &row.task, scene.now);
    groups
}

/// `held`: nothing goes on in the task without the human.
fn agents_note(groups: &[AgentGroup], held: bool) -> Option<Note> {
    let count = |states: &[AgentState]| {
        groups
            .iter()
            .flat_map(|group| &group.rows)
            .filter(|row| states.contains(&row.state))
            .count()
    };
    let asking = count(&[AgentState::Asks]);
    let working = count(&[AgentState::Working]);
    if asking > 0 {
        Some(Note {
            text: trn("ui.thread.agents.asking", asking),
            alert: held,
        })
    } else if working > 0 {
        Some(Note {
            text: trn("ui.thread.agents.working", working),
            alert: false,
        })
    } else {
        None
    }
}

fn git_note(shell: &Shell) -> Option<Note> {
    let note = branches::note(&shell.thread.places, git_actions::conflict_count(shell))?;
    Some(Note {
        text: note.text.into(),
        alert: note.alert,
    })
}

fn points_note(row: &Row) -> Option<Note> {
    let (text, alert) = points::drawer_words(&row.task)?;
    Some(Note {
        text: text.into(),
        alert,
    })
}

/// The name of the task; the pencil changes it in place.
fn title(shell: &Shell, row: &Row, cx: &mut Context<Shell>) -> Div {
    let line = div().flex().items_start().gap_1().min_w_0();
    if let Some(input) = prepare::name_input(shell, &row.task, cx) {
        return line.child(input);
    }
    let name = div()
        .flex_1()
        .min_w_0()
        .text_size(theme::text_lead())
        .font_weight(FontWeight::SEMIBOLD)
        .line_clamp(2)
        .text_ellipsis()
        .child(prepare::name(shell, &row.task, cx));
    // Never started, its own page has the name.
    if row.task.latest_execution.is_none() || row.task.closed_at.is_some() {
        return line.child(name);
    }
    let task = row.task.clone();
    line.child(name).child(
        icon_button(
            "rename-task",
            AppIcon::Edit,
            tr("ui.thread.rename"),
            IconBtnKind::Ghost,
        )
        .on_click(
            cx.listener(move |this, _, window, cx| prepare::start_naming(this, &task, window, cx)),
        ),
    )
}

/// `points`: what the section of the points shows, when it is open.
pub(super) fn column(
    shell: &Shell,
    row: &Row,
    width: f32,
    mut points: Option<AnyElement>,
    cx: &mut Context<Shell>,
) -> Div {
    let head = div()
        .flex()
        .flex_none()
        .items_start()
        .gap_2()
        .pl(px(SIDE))
        .pr(px(8.))
        .pt(px(14.))
        .pb_3()
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .gap_1()
                .child(title(shell, row, cx))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .min_w_0()
                        .child(mono_label(honeypot_view::board::linked_text(&row.task)))
                        .children(machine_notice::badge(&shell.store, &row.task.id)),
                ),
        )
        .child(
            square_button(
                "column-fold",
                AppIcon::PanelFold,
                vec![tr("ui.thread.column.fold")],
                SquareKind::Ghost,
            )
            .on_click(cx.listener(|_, _, _, cx| {
                prefs::set_column_folded(true);
                cx.notify();
            })),
        );
    let groups = agent_groups(shell, row);
    let held = is_held_by_you(row);
    let mut column = div()
        .flex()
        .flex_col()
        .flex_none()
        .w(px(width))
        .h_full()
        .bg(c(theme::SURFACE_SOFT))
        .border_r_1()
        .border_color(c(theme::BORDER))
        .child(head);
    for (ix, drawer) in Drawer::ALL.into_iter().enumerate() {
        let open = prefs::drawer_open(ix);
        let (note, body, tools) = match drawer {
            Drawer::Agents => (
                agents_note(&groups, held),
                open.then(|| agent_list::agents(shell, &groups, held, cx).into_any_element()),
                open.then(|| {
                    div()
                        .flex()
                        .flex_none()
                        .child(add_button(row, cx))
                        .child(view_button(cx))
                }),
            ),
            Drawer::Git => (
                git_note(shell).filter(|_| !open),
                open.then(|| git_drawer::git(shell, cx).into_any_element()),
                None,
            ),
            Drawer::Files => (
                None,
                open.then(|| files_drawer::files(shell, cx).into_any_element()),
                None,
            ),
            Drawer::Points => (
                points_note(row),
                points.take(),
                (open && row.task.closed_at.is_none())
                    .then(|| div().flex_none().child(add_point(row, cx))),
            ),
        };
        let section = div()
            .flex()
            .flex_col()
            .min_h_0()
            .border_t_1()
            .border_color(c(theme::BORDER))
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .h(px(44.))
                    .pr(px(8.))
                    .child(heading(ix, drawer, note, open, cx))
                    .children(tools),
            )
            .children(body);
        column = column.child(if open {
            section.flex_1()
        } else {
            section.flex_none()
        });
    }
    column
}

fn heading(
    ix: usize,
    drawer: Drawer,
    note: Option<Note>,
    open: bool,
    cx: &mut Context<Shell>,
) -> Stateful<Div> {
    focusable(
        div()
            .id(("drawer", ix))
            .flex()
            .flex_1()
            .min_w_0()
            .h_full()
            .items_center()
            .gap(px(10.))
            .pl(px(SIDE))
            .cursor_pointer()
            .role(Role::Button)
            .aria_label(drawer.title())
            .aria_expanded(open)
            .on_click(cx.listener(move |this, _, _, cx| {
                prefs::set_drawer_open(ix, !open);
                reload(this);
                cx.notify();
            })),
    )
    // Open, the agents under it say it: only what is folded shows that it opens.
    .children((!open || drawer != Drawer::Agents).then(|| {
        let sign = if open {
            AppIcon::ChevronDown
        } else {
            AppIcon::ChevronRight
        };
        icon_colored(sign, ICON, theme::TEXT_SUBTLE)
    }))
    .child(
        div()
            .flex_none()
            .font_weight(FontWeight::SEMIBOLD)
            .child(drawer.title()),
    )
    .children(note.map(|note| {
        div()
            .min_w_0()
            .truncate()
            .text_size(theme::text_secondary())
            .text_color(c(if note.alert {
                theme::LINK
            } else {
                theme::TEXT_SUBTLE
            }))
            .child(note.text)
    }))
}

/// "+": notes a point on the task.
fn add_point(row: &Row, cx: &mut Context<Shell>) -> Stateful<Div> {
    let task = row.task.id.clone();
    square_button(
        "points-add",
        AppIcon::Plus,
        vec![tr("ui.points.add")],
        SquareKind::Ghost,
    )
    .size(px(36.))
    .on_click(cx.listener(move |this, _, window, cx| {
        note_at(this, Some(task.clone()), None, window, cx);
    }))
}

/// "+": launches an agent in the task. When it is off, its tooltip says why.
fn add_button(row: &Row, cx: &mut Context<Shell>) -> Stateful<Div> {
    let blocker = launch_blocker(&row.task);
    let mut lines = vec![tr("ui.thread.agents.add")];
    lines.extend(blocker.map(|blocker| {
        tr(match blocker {
            LaunchBlocker::Closed => "ui.thread.agents.add_closed",
            LaunchBlocker::Dependency => "ui.thread.agents.add_blocked",
        })
    }));
    let add = square_button("agents-add", AppIcon::Plus, lines, SquareKind::Ghost).size(px(36.));
    if blocker.is_some() {
        return disabled(add);
    }
    let task = row.task.id.clone();
    add.on_click(cx.listener(move |this, _, _, cx| {
        this.launch = Some(LaunchDialog::for_agent(&task, &this.store));
        cx.notify();
    }))
}

/// Switches between the tree and the inbox: shows the view it leads to.
fn view_button(cx: &mut Context<Shell>) -> Stateful<Div> {
    let inbox = prefs::agents_inbox();
    let (name, label) = if inbox {
        (AppIcon::ViewTree, "ui.thread.agents.tree")
    } else {
        (AppIcon::Inbox, "ui.thread.agents.inbox")
    };
    square_button("agents-view", name, vec![tr(label)], SquareKind::Ghost)
        .size(px(36.))
        .on_click(cx.listener(move |_, _, _, cx| {
            prefs::set_agents_inbox(!inbox);
            cx.notify();
        }))
}

/// The folded column: a click on a section unfolds the column with this section open.
pub(super) fn strip(shell: &Shell, row: &Row, cx: &mut Context<Shell>) -> Div {
    let groups = agent_groups(shell, row);
    let mut strip = div()
        .flex()
        .flex_col()
        .flex_none()
        .items_center()
        .gap_1p5()
        .w(px(STRIP_WIDTH))
        .h_full()
        .pt_3()
        .bg(c(theme::SURFACE_SOFT))
        .border_r_1()
        .border_color(c(theme::BORDER))
        .child(
            square_button(
                "column-unfold",
                AppIcon::PanelShow,
                vec![tr("ui.thread.column.unfold")],
                SquareKind::Ghost,
            )
            .on_click(cx.listener(|this, _, _, cx| {
                prefs::set_column_folded(false);
                reload(this);
                cx.notify();
            })),
        );
    for (ix, drawer) in Drawer::ALL.into_iter().enumerate() {
        let note = match drawer {
            Drawer::Agents => agents_note(&groups, is_held_by_you(row)),
            Drawer::Git => git_note(shell),
            Drawer::Files => None,
            Drawer::Points => points_note(row),
        };
        let alert = note.as_ref().is_some_and(|note| note.alert);
        let mut lines = vec![drawer.title()];
        lines.extend(note.map(|note| note.text));
        strip = strip.child(
            div()
                .relative()
                .child(
                    square_button(("strip", ix), drawer.icon(), lines, SquareKind::Ghost).on_click(
                        cx.listener(move |this, _, _, cx| {
                            prefs::set_column_folded(false);
                            prefs::set_drawer_open(ix, true);
                            reload(this);
                            cx.notify();
                        }),
                    ),
                )
                .children(alert.then(|| {
                    status_dot(Some(theme::ACCENT))
                        .absolute()
                        .top(px(5.))
                        .right(px(5.))
                })),
        );
    }
    strip
}
