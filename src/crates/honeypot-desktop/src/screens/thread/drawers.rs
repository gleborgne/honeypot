//! The column of the open task: sections stacked like drawers. One is open at a
//! time and takes all the height. Folded, the column leaves one icon per section.

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::new_agent;
use super::{agent_list, files_drawer, git_actions, git_drawer, git_pulls, reload};
use crate::app::Shell;
use crate::prefs;
use crate::screens::points::note_at;
use crate::screens::{cut_notice, task_filter};
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trf, trn};
use honeypot_ui::theme::{self, c};
use honeypot_view::board::{Row, agent_words};
use honeypot_view::branches::{self, Step};
use honeypot_view::points;
use honeypot_view::row_actions::{LaunchBlocker, launch_blocker};
use honeypot_view::task_pulls;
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

fn agents_note(groups: &[AgentGroup]) -> Option<Note> {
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
            alert: true,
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
    let note = branches::note(&shell.thread.places, git_actions::conflict_count(shell));
    let pulls = task_pulls::note(&git_pulls::rows(shell));
    let alert = note.as_ref().is_some_and(|note| note.alert);
    // What waits for the human comes first; without it, an open pull request is the news.
    let text = match (note, pulls) {
        (Some(note), Some(pulls)) if alert => format!("{}, {pulls}", note.text),
        (_, Some(pulls)) => pulls,
        (Some(note), None) => note.text,
        (None, None) => return None,
    };
    Some(Note {
        text: text.into(),
        alert,
    })
}

fn points_note(row: &Row) -> Option<Note> {
    let (text, alert) = points::drawer_words(&row.task)?;
    Some(Note {
        text: text.into(),
        alert,
    })
}

/// `points`: what the section of the points shows, when it is open.
pub(super) fn column(
    shell: &Shell,
    row: &Row,
    width: f32,
    mut points: Option<AnyElement>,
    cx: &mut Context<Shell>,
) -> Div {
    let mut groups = agent_groups(shell, row);
    let mut column = div()
        .flex()
        .flex_col()
        .flex_none()
        .w(px(width))
        .h_full()
        .bg(c(theme::SURFACE_SOFT))
        .border_r_1()
        .border_color(c(theme::BORDER));
    for (ix, drawer) in Drawer::ALL.into_iter().enumerate() {
        let open = prefs::drawer_open(ix);
        let (note, body, tools) = match drawer {
            Drawer::Agents => (
                agents_note(&groups),
                open.then(|| agent_list::agents(shell, &mut groups, cx).into_any_element()),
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
                push_button(shell, cx),
            ),
            Drawer::Files => (
                None,
                open.then(|| files_drawer::files(shell, cx).into_any_element()),
                None,
            ),
            Drawer::Points => (
                points_note(row),
                points.take(),
                open.then(|| div().flex_none().child(add_point(row, cx))),
            ),
        };
        let section = div()
            .flex()
            .flex_col()
            .min_h_0()
            .when(ix > 0, |s| s.border_t_1().border_color(c(theme::BORDER)))
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .h(px(44.))
                    .pr(px(8.))
                    .child(heading(ix, drawer, note, open, cx))
                    .children(tools)
                    .children((ix == 0).then(|| fold_button(cx))),
            )
            .child(
                shell
                    .veils
                    .unfolding(("drawer-unfolds", ix), theme::SURFACE_SOFT, body),
            );
        column = column.child(if open {
            section.flex_1()
        } else {
            section.flex_none()
        });
    }
    column
}

/// Sends the commits that wait, also while the section is closed: it opens on the question.
fn push_button(shell: &Shell, cx: &mut Context<Shell>) -> Option<Div> {
    let repos = branches::repos(&shell.thread.places);
    let branch = branches::to_push(&repos)?;
    let lines = vec![
        branch.step_label(Step::Push).into(),
        trf(
            "ui.thread.git.push_now",
            &[("branch", branch.title.clone())],
        ),
    ];
    let push = square_button("git-push", AppIcon::Push, lines, SquareKind::Ghost).size(px(36.));
    let push = if cut_notice::open_is_quiet(shell) {
        disabled(push)
    } else {
        let place = branch.place.id.clone();
        push.on_click(cx.listener(move |this, _, window, cx| {
            Drawer::Git.open();
            git_actions::ask_push(this, &place, window, cx);
            reload(this);
        }))
    };
    Some(div().flex_none().child(push))
}

fn fold_button(cx: &mut Context<Shell>) -> Stateful<Div> {
    square_button(
        "column-fold",
        AppIcon::PanelFold,
        vec![tr("ui.thread.column.fold")],
        SquareKind::Ghost,
    )
    .size(px(36.))
    .on_click(cx.listener(|_, _, _, cx| {
        prefs::set_column_folded(true);
        cx.notify();
    }))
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
            .when(drawer == Drawer::Agents, |s| {
                s.font_family(theme::display())
                    .text_size(theme::text_lead())
            })
            .child(drawer.title()),
    )
    .children(note.map(|note| {
        let text = div().min_w_0().truncate();
        let text = match note.alert {
            true => text
                .px_2()
                .rounded_full()
                .bg(c(theme::HONEY))
                .text_size(theme::text_meta())
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(c(theme::ON_ACCENT)),
            false => text
                .text_size(theme::text_secondary())
                .text_color(c(theme::TEXT_SUBTLE)),
        };
        text.child(note.text)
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

/// "+": opens a conversation with one more agent of the task. When it is off, its tooltip says why.
fn add_button(row: &Row, cx: &mut Context<Shell>) -> Stateful<Div> {
    let blocker = launch_blocker(&row.task);
    let mut lines = vec![tr("ui.thread.agents.add")];
    if blocker == Some(LaunchBlocker::Dependency) {
        lines.push(tr("ui.thread.agents.add_blocked"));
    } else if row.task.closed_at.is_some() {
        lines.push(tr("ui.thread.agents.add_closed"));
    }
    let add = square_button("agents-add", AppIcon::Plus, lines, SquareKind::Ghost).size(px(36.));
    if blocker.is_some() {
        return disabled(add);
    }
    let task = row.task.id.clone();
    add.on_click(cx.listener(move |this, _, window, cx| new_agent::open(this, &task, window, cx)))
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
            Drawer::Agents => agents_note(&groups),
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
