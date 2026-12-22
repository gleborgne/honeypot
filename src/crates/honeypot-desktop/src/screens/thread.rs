//! The thread of a task ("Fil"): the tasks on the left, the agents of the open one next to them,
//! then what the human reads: the conversation of the task, its description and documents, or the
//! work of one agent. What the blocks say comes from `crate::thread`.
//!
//! The open task is `shell.cockpit.selected`: the technical details of its run (`cockpit`) and
//! this screen always show the same one.

use std::collections::HashSet;

use gpui_kit::*;
use honeypot_core::{AgentRef, TaskId};
use jiff::Timestamp;

use crate::app::{Route, Shell};
use crate::board::{Board, Group, Row, Tone};
use crate::client::AgentTranscript;
use crate::client::board::{DocumentDetail, DocumentSummary, RunAgents, TaskNote, TaskThread};
use crate::components::*;
use crate::i18n::{tr, trn};
use crate::layout::{self, viewport_width};
use crate::prefs;
use crate::screens::board::{counts, group_color, mono_label, projects_text};
use crate::screens::conversation::Composer;
use crate::screens::{cockpit, lifecycle};
use crate::theme::{self, c};
use crate::thread::{self as model, AgentGroup, AgentRow, AgentState, ItemFilter, Place, Segment};

mod agent;
mod documents;
mod talk;

/// What the main area shows.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum Panel {
    /// The conversation of the task.
    #[default]
    Talk,
    /// Its description, documents, notes and projects.
    Description,
    Agent(AgentRef),
    Document(String),
}

pub struct ThreadState {
    pub panel: Panel,
    /// Where the back button of a document goes.
    from: Panel,
    /// The task the fields below belong to.
    task: Option<TaskId>,
    /// The thread arrived at least once.
    ready: bool,
    thread: TaskThread,
    runs: Vec<RunAgents>,
    documents: Vec<DocumentSummary>,
    notes: Vec<TaskNote>,
    document: Option<DocumentDetail>,
    transcript: Option<AgentTranscript>,

    /// Groups of agents whose fold is not the default one.
    toggled: HashSet<Place>,
    /// The human folded or unfolded the agents; `None`: by the width of the window.
    agents_shown: Option<bool>,
    show_later: bool,
    show_done: bool,
    /// Long texts and tool calls unfolded, by place in the journal.
    opened: HashSet<u64>,
    /// The whole conversation, not its last part only.
    show_all: bool,
    show_steps: bool,
    show_notes: bool,
    adding_project: bool,
    /// The report of a document, instead of its points.
    pub report: bool,
    filter: ItemFilter,
    /// The point of a document whose history shows.
    pub open_item: Option<String>,

    /// The message box of the task, and the one of an agent.
    message: Composer,
    agent_message: Composer,
    scroll: ScrollHandle,
    list_scroll: ScrollHandle,
    /// The list has yet to show the open task (once: the human may then fold or scroll).
    reveal: bool,
    pub focus: FocusHandle,
}

impl ThreadState {
    pub fn new(window: &mut Window, cx: &mut Context<Shell>) -> Self {
        Self {
            panel: Panel::Talk,
            from: Panel::Talk,
            task: None,
            ready: false,
            thread: TaskThread::default(),
            runs: Vec::new(),
            documents: Vec::new(),
            notes: Vec::new(),
            document: None,
            transcript: None,
            toggled: HashSet::new(),
            agents_shown: None,
            show_later: false,
            show_done: false,
            opened: HashSet::new(),
            show_all: false,
            show_steps: false,
            show_notes: false,
            adding_project: false,
            report: false,
            filter: ItemFilter::default(),
            open_item: None,
            message: Composer::new(tr("ui.thread.write"), talk::send, window, cx),
            agent_message: Composer::new(tr("ui.thread.write_agent"), agent::send, window, cx),
            scroll: ScrollHandle::new(),
            list_scroll: ScrollHandle::new(),
            reveal: false,
            focus: cx.focus_handle(),
        }
    }

    /// Another task: nothing of the last one stays.
    fn forget(&mut self, task: &TaskId) {
        self.task = Some(task.clone());
        self.ready = false;
        self.reveal = true;
        self.thread = TaskThread::default();
        self.runs.clear();
        self.documents.clear();
        self.notes.clear();
        self.toggled.clear();
        self.show_notes = false;
        self.adding_project = false;
        self.set(Panel::Talk);
    }

    fn set(&mut self, panel: Panel) {
        self.from = std::mem::replace(&mut self.panel, panel);
        self.document = None;
        self.transcript = None;
        self.opened.clear();
        self.show_all = false;
        self.show_steps = false;
        self.report = false;
        self.filter = ItemFilter::All;
        self.open_item = None;
        self.scroll = ScrollHandle::new();
    }

    fn agent_count(&self) -> usize {
        self.runs.iter().map(|r| r.agents.len()).sum()
    }
}

/// Reads what the open task shows. Through the cache: it never waits.
pub fn reload(shell: &mut Shell) {
    let Some(task) = shell.cockpit.selected.clone() else {
        return;
    };
    let st = &mut shell.thread;
    if st.task.as_ref() != Some(&task) {
        st.forget(&task);
    }
    let client = shell.store.client.clone();
    if let Some(thread) = shell.store.keep(client.thread(&task)) {
        st.thread = thread;
        st.ready = true;
    }
    if let Some(runs) = shell.store.keep(client.task_agents(&task)) {
        st.runs = runs;
    }
    if let Some(documents) = shell.store.keep(client.documents(&task)) {
        st.documents = documents;
    }
    match st.panel.clone() {
        Panel::Talk => {}
        Panel::Description => {
            if let Some(notes) = shell.store.keep(client.notes(&task)) {
                st.notes = notes;
            }
        }
        Panel::Agent(agent) => {
            let read = client.transcript(&agent.execution, &agent.agent);
            if let Some(transcript) = shell.store.keep(read) {
                st.transcript = Some(transcript);
            }
        }
        Panel::Document(name) => {
            if let Some(document) = shell.store.keep(client.document(&task, &name)) {
                st.document = Some(document);
            }
        }
    }
}

/// Opens a part of the task.
pub fn open_panel(shell: &mut Shell, panel: Panel, cx: &mut Context<Shell>) {
    if shell.thread.panel != panel {
        shell.thread.set(panel);
        reload(shell);
    }
    cx.notify();
}

/// `--screen thread-…` (mock): a part of the large task.
pub fn demo(shell: &mut Shell, name: &str, window: &mut Window, cx: &mut Context<Shell>) {
    shell.open_task(
        &TaskId::from(crate::client::mock::board::BIG_TASK),
        window,
        cx,
    );
    let document = Panel::Document("audit-performance".into());
    match name {
        "thread-agent" => {
            let agent = shell.thread.runs.iter().find_map(|run| {
                let agent = run.agents.iter().find(|a| a.id.contains("lot-6"))?;
                Some(AgentRef {
                    execution: run.execution.clone(),
                    agent: agent.id.clone(),
                })
            });
            if let Some(agent) = agent {
                open_panel(shell, Panel::Agent(agent), cx);
            }
        }
        "thread-agents-inbox" => prefs::set_agents_inbox(true),
        "thread-description" => open_panel(shell, Panel::Description, cx),
        "thread-document" => open_panel(shell, document, cx),
        "thread-report" => {
            open_panel(shell, document, cx);
            shell.thread.report = true;
        }
        "thread-item" => {
            open_panel(shell, document, cx);
            shell.thread.open_item = shell
                .thread
                .document
                .as_ref()
                .and_then(|d| d.items.first())
                .map(|i| i.id.clone());
        }
        _ => {}
    }
}

/// Everything, filtered by project for the list or not.
fn board(shell: &Shell, filtered: bool) -> Board {
    crate::board::board(
        &shell.store.board,
        &shell.store.tasks,
        &shell.store.inbox,
        shell.project.as_ref().filter(|_| filtered),
        Timestamp::now(),
    )
}

/// The task to open when none is: the first of the list.
pub fn default_task(shell: &Shell) -> Option<TaskId> {
    let board = board(shell, true);
    [
        Group::YourTurn,
        Group::Moving,
        Group::Waiting,
        Group::Later,
        Group::DoneToday,
        Group::DoneEarlier,
    ]
    .into_iter()
    .find_map(|group| board.rows(group).first().map(|row| row.task.id.clone()))
}

pub fn render(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) -> AnyElement {
    layout::claim_focus(shell, &shell.thread.focus, window, cx);
    let width = viewport_width(window);
    // Narrow windows keep room for the conversation.
    let (list, agents) = if width < 1300. {
        (280., 250.)
    } else {
        (340., 290.)
    };
    // One agent alone needs no list: its chip in the conversation opens it.
    let several = shell.thread.agent_count() > 1;
    let agents_open = several && shell.thread.agents_shown.unwrap_or(width >= 1100.);

    let row = shell
        .cockpit
        .selected
        .as_ref()
        .and_then(|task| board(shell, false).find(task).cloned());
    let main = match row {
        None => empty_state_icon(AppIcon::NavThread, tr("ui.cockpit.no_task")).into_any_element(),
        // Never started: its whole sheet, with "Launch".
        Some(row) if row.task.latest_execution.is_none() && row.task.closed_at.is_none() => {
            match shell.store.task(&row.task.id).cloned() {
                Some(card) => cockpit::not_started_sheet(shell, &card, window, cx),
                None => div().into_any_element(),
            }
        }
        Some(row) => match shell.thread.panel.clone() {
            Panel::Talk => talk::render(shell, &row, several && !agents_open, window, cx),
            Panel::Description => {
                documents::description(shell, &row, several && !agents_open, window, cx)
            }
            Panel::Agent(agent) => agent::render(shell, &row, &agent, window, cx),
            Panel::Document(name) => documents::document(shell, &row, &name, cx),
        },
    };
    div()
        .size_full()
        .flex()
        .child(task_list(shell, list, cx))
        .children(agents_open.then(|| agents_column(shell, agents, cx)))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .h_full()
                .flex()
                .flex_col()
                .bg(c(theme::SURFACE))
                .child(main),
        )
        .into_any_element()
}

// ---------------------------------------------------------------- the tasks

actions!(thread, [NextTask, PreviousTask]);

/// J / K: the next or the previous task. Not while typing.
pub fn key_bindings() -> Vec<KeyBinding> {
    let ctx = Some("TaskList && !Input");
    vec![
        KeyBinding::new("j", NextTask, ctx),
        KeyBinding::new("k", PreviousTask, ctx),
    ]
}

fn move_selection(shell: &mut Shell, step: isize, window: &mut Window, cx: &mut Context<Shell>) {
    let tasks: Vec<TaskId> = listed(shell, &board(shell, true))
        .into_iter()
        .flat_map(|(_, rows)| rows.into_iter().map(|row| row.task.id))
        .collect();
    let at = shell
        .cockpit
        .selected
        .as_ref()
        .and_then(|s| tasks.iter().position(|t| t == s));
    let next = match at {
        Some(ix) => ix.saturating_add_signed(step),
        None => 0,
    };
    if let Some(task) = tasks.get(next).filter(|_| at != Some(next)) {
        shell.open_task(task, window, cx);
    }
}

/// The unfolded parts of the list, in display order.
fn listed(shell: &Shell, board: &Board) -> Vec<(ListPart, Vec<Row>)> {
    let rows = |groups: &[Group]| -> Vec<Row> {
        groups
            .iter()
            .flat_map(|group| board.rows(*group).to_vec())
            .collect()
    };
    let mut parts = vec![(
        ListPart::Open,
        rows(&[Group::YourTurn, Group::Moving, Group::Waiting]),
    )];
    if shell.thread.show_later {
        parts.push((ListPart::Later, rows(&[Group::Later])));
    }
    if shell.thread.show_done {
        parts.push((
            ListPart::Done,
            rows(&[Group::DoneToday, Group::DoneEarlier]),
        ));
    }
    parts
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ListPart {
    Open,
    Later,
    Done,
}

/// Unfolds the part of the list that holds the task just opened, and scrolls to it.
fn reveal(shell: &mut Shell, board: &Board) {
    let Some(task) = shell
        .cockpit
        .selected
        .clone()
        .filter(|_| shell.thread.reveal)
    else {
        return;
    };
    let holds = |groups: &[Group]| {
        groups
            .iter()
            .any(|group| board.rows(*group).iter().any(|row| row.task.id == task))
    };
    shell.thread.show_later |= holds(&[Group::Later]);
    shell.thread.show_done |= holds(&[Group::DoneToday, Group::DoneEarlier]);
    // The titles of the parts are lines of the list too, folded or not.
    let mut line = 0;
    for (part, rows) in listed(shell, board) {
        line += match part {
            ListPart::Open => 0,
            ListPart::Later => usize::from(!board.later.is_empty()),
            ListPart::Done => {
                let folded_later = !shell.thread.show_later && !board.later.is_empty();
                1 + usize::from(folded_later)
            }
        };
        if let Some(ix) = rows.iter().position(|row| row.task.id == task) {
            shell.thread.list_scroll.scroll_to_item(line + ix);
            shell.thread.reveal = false;
            return;
        }
        line += rows.len();
    }
}

fn task_list(shell: &mut Shell, width: f32, cx: &mut Context<Shell>) -> Div {
    let board = board(shell, true);
    reveal(shell, &board);
    let mut parts = listed(shell, &board);
    let mut take = |part: ListPart| {
        parts
            .iter()
            .position(|(p, _)| *p == part)
            .map(|ix| parts.swap_remove(ix).1)
            .unwrap_or_default()
    };
    let (open, later, done) = (
        take(ListPart::Open),
        take(ListPart::Later),
        take(ListPart::Done),
    );
    let selected = shell.cockpit.selected.clone();
    let mut list = div()
        .id("task-list")
        .flex()
        .flex_col()
        .flex_1()
        .min_h_0()
        .w_full()
        .gap_0p5()
        .px_3()
        .pb_4()
        .overflow_y_scroll()
        .track_scroll(&shell.thread.list_scroll);
    let item = |row: &Row, cx: &mut Context<Shell>| {
        task_item(row, selected.as_ref() == Some(&row.task.id), cx)
    };
    for row in &open {
        list = list.child(item(row, cx));
    }
    let later_count = board.later.len();
    if later_count > 0 {
        list = list.child(
            list_fold(
                "list-later",
                AppIcon::Later,
                tr("ui.thread.list.later"),
                later_count,
                shell.thread.show_later,
            )
            .on_click(cx.listener(|this, _, _, cx| {
                this.thread.show_later = !this.thread.show_later;
                cx.notify();
            })),
        );
        for row in &later {
            list = list.child(item(row, cx));
        }
    }
    let done_count = board.done_today.len() + board.done_earlier.len();
    if done_count > 0 {
        list = list.child(
            list_fold(
                "list-done",
                AppIcon::Check,
                tr("ui.thread.list.done"),
                done_count,
                shell.thread.show_done,
            )
            .on_click(cx.listener(|this, _, _, cx| {
                this.thread.show_done = !this.thread.show_done;
                cx.notify();
            })),
        );
        for row in &done {
            list = list.child(item(row, cx));
        }
    }
    div()
        .flex()
        .flex_col()
        .flex_none()
        .w(px(width))
        .h_full()
        .border_r_1()
        .border_color(c(theme::BORDER))
        .key_context("TaskList")
        .track_focus(&shell.thread.focus)
        .on_action(
            cx.listener(|this, _: &NextTask, window, cx| move_selection(this, 1, window, cx)),
        )
        .on_action(
            cx.listener(|this, _: &PreviousTask, window, cx| move_selection(this, -1, window, cx)),
        )
        .child(
            div()
                .flex()
                .flex_none()
                .px_3()
                .pt_4()
                .pb_3()
                .child(shell.project_filter(false, cx)),
        )
        .child(list)
}

/// "For later 4": opens the part of the list under it.
fn list_fold(
    id: &'static str,
    name: AppIcon,
    label: SharedString,
    count: usize,
    open: bool,
) -> Stateful<Div> {
    focusable(
        div()
            .id(id)
            .flex()
            .flex_none()
            .items_center()
            .gap_2()
            .h(px(TALL))
            .mt_1()
            .px_3()
            .rounded(theme::radius_small())
            .cursor_pointer()
            .role(Role::Button)
            .aria_label(label.clone())
            .aria_expanded(open)
            .hover(|s| s.bg(c(theme::SURFACE_MUTED))),
    )
    .child(icon(name, ICON_SMALL))
    .child(div().flex_1().child(label))
    .child(muted(count.to_string()))
}

fn task_item(row: &Row, selected: bool, cx: &mut Context<Shell>) -> Stateful<Div> {
    let task = &row.task;
    let id = task.id.clone();
    let running = matches!(row.group, Group::YourTurn | Group::Moving | Group::Waiting);
    let mut item = focusable(
        div()
            .id(format!("task-{}", task.id))
            .flex()
            .flex_none()
            .flex_col()
            .gap_0p5()
            .px_3()
            .py(px(10.))
            .rounded(theme::radius())
            .border_1()
            .cursor_pointer()
            .role(Role::Button)
            .aria_label(task.title.clone())
            .on_click(cx.listener(move |this, _, window, cx| this.open_task(&id, window, cx))),
    )
    .child(
        div()
            .flex()
            .items_center()
            .gap_2()
            .child(status_dot(Some(group_color(row.group))))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(task.title.clone()),
            )
            .children(running.then(|| {
                div()
                    .flex_none()
                    .text_size(px(theme::TEXT_META))
                    .text_color(c(theme::TEXT_SUBTLE))
                    .child(row.progress.clone())
            })),
    )
    .child(
        div()
            .pl(px(17.))
            .truncate()
            .text_size(px(theme::TEXT_SECONDARY))
            .text_color(c(match row.tone {
                Tone::Plain => theme::TEXT_STRONG_MUTED,
                Tone::Alert => theme::DANGER,
            }))
            .child(row.sentence.clone()),
    )
    .child(
        div()
            .flex()
            .items_center()
            .justify_between()
            .gap_2()
            .pl(px(17.))
            .child(mono_label(projects_text(task)))
            .children(running.then(|| counts(task))),
    );
    item = if selected {
        item.bg(c(theme::SURFACE)).border_color(c(theme::TEXT))
    } else {
        item.border_color(gpui_kit::transparent_black())
            .hover(|s| s.bg(c(theme::SURFACE_MUTED)))
    };
    item
}

// ---------------------------------------------------------------- the agents

fn agents_column(shell: &Shell, width: f32, cx: &mut Context<Shell>) -> Div {
    let st = &shell.thread;
    let inbox = prefs::agents_inbox();
    let groups = model::agent_groups(&st.runs, &st.thread, Timestamp::now());
    let view = |id: &'static str, name: AppIcon, label: SharedString, on: bool| {
        let button = square_button(id, name, vec![label], SquareKind::Ghost);
        if on {
            button
                .bg(c(theme::SURFACE_MUTED))
                .text_color(c(theme::TEXT))
        } else {
            button
        }
    };
    let head = div()
        .flex()
        .flex_none()
        .items_center()
        .gap_0p5()
        .pl(px(8.))
        .child(
            div()
                .flex_1()
                .font_weight(FontWeight::SEMIBOLD)
                .child(tr("ui.thread.agents.title")),
        )
        .child(
            view(
                "agents-tree",
                AppIcon::ViewTree,
                tr("ui.thread.agents.tree"),
                !inbox,
            )
            .on_click(cx.listener(|_, _, _, cx| {
                prefs::set_agents_inbox(false);
                cx.notify();
            })),
        )
        .child(
            view(
                "agents-inbox",
                AppIcon::Inbox,
                tr("ui.thread.agents.inbox"),
                inbox,
            )
            .on_click(cx.listener(|_, _, _, cx| {
                prefs::set_agents_inbox(true);
                cx.notify();
            })),
        )
        .child(
            view(
                "agents-fold",
                AppIcon::PanelFold,
                tr("ui.thread.agents.fold"),
                false,
            )
            .on_click(cx.listener(|this, _, _, cx| {
                this.thread.agents_shown = Some(false);
                cx.notify();
            })),
        );
    let on_task = !matches!(st.panel, Panel::Agent(_));
    let task = focusable(
        div()
            .id("agents-task")
            .flex()
            .flex_none()
            .items_center()
            .gap_2()
            .h(px(TALL))
            .px(px(9.))
            .rounded(theme::radius_small())
            .border_1()
            .font_weight(FontWeight::SEMIBOLD)
            .cursor_pointer()
            .role(Role::Button)
            .aria_label(tr("ui.thread.agents.task"))
            .on_click(cx.listener(|this, _, _, cx| open_panel(this, Panel::Talk, cx))),
    )
    .child(icon(AppIcon::NavThread, ICON_SMALL))
    .child(tr("ui.thread.agents.task"));
    let task = if on_task {
        task.bg(c(theme::SURFACE)).border_color(c(theme::TEXT))
    } else {
        task.border_color(gpui_kit::transparent_black())
            .hover(|s| s.bg(c(theme::SURFACE_MUTED)))
    };
    let mut list = div()
        .id("agents-list")
        .flex()
        .flex_col()
        .flex_1()
        .min_h_0()
        .gap_0p5()
        .pb_4()
        .overflow_y_scroll();
    if inbox {
        for row in model::agent_inbox(&groups) {
            list = list.child(agent_item(shell, &row, true, cx));
        }
    } else {
        // Nothing in a worktree: a heading over the only group says nothing.
        let bare = groups.len() == 1 && groups[0].place == Place::Shared;
        for group in &groups {
            let open = bare || group.starts_folded() == st.toggled.contains(&group.place);
            if !bare {
                list = list.child(agent_heading(group, open, cx));
            }
            if open {
                for row in &group.rows {
                    list = list.child(agent_item(shell, row, group.place == Place::Finished, cx));
                }
            }
        }
    }
    div()
        .flex()
        .flex_col()
        .flex_none()
        .w(px(width))
        .h_full()
        .gap_1p5()
        .px(px(10.))
        .pt_4()
        .bg(c(theme::SURFACE_SOFT))
        .border_r_1()
        .border_color(c(theme::BORDER))
        .child(head)
        .child(task)
        .child(list)
}

fn agent_heading(group: &AgentGroup, open: bool, cx: &mut Context<Shell>) -> Stateful<Div> {
    let title = group.title();
    let place = group.place.clone();
    let worktree = matches!(place, Place::Worktree(_));
    let label = div().flex_1().min_w_0().truncate().child(title.clone());
    let label = if worktree {
        label
            .font_family(theme::MONO)
            .text_size(px(theme::TEXT_META))
    } else {
        label
    };
    focusable(
        div()
            .id(SharedString::from(format!("group-{title}")))
            .flex()
            .flex_none()
            .items_center()
            .gap_1p5()
            .h(px(36.))
            .px(px(8.))
            .rounded(theme::radius_small())
            .text_size(px(theme::TEXT_SECONDARY))
            .text_color(c(theme::TEXT_STRONG_MUTED))
            .cursor_pointer()
            .role(Role::Button)
            .aria_label(title.clone())
            .aria_expanded(open)
            .hover(|s| s.bg(c(theme::SURFACE_MUTED)))
            .on_click(cx.listener(move |this, _, _, cx| {
                let toggled = &mut this.thread.toggled;
                if !toggled.remove(&place) {
                    toggled.insert(place.clone());
                }
                cx.notify();
            })),
    )
    .child(icon(
        if open {
            AppIcon::ChevronDown
        } else {
            AppIcon::ChevronRight
        },
        ICON_SMALL,
    ))
    .children(
        (worktree || group.place == Place::Finished).then(|| icon(AppIcon::Branch, ICON_SMALL)),
    )
    .child(label)
    .child(
        div()
            .flex_none()
            .text_color(c(theme::TEXT_SUBTLE))
            .child(group.count.to_string()),
    )
}

/// The state of an agent, as a small sign.
fn state_icon(row: &AgentRow) -> AnyElement {
    let sign = |name: AppIcon, color: u32| icon_colored(name, ICON, color).into_any_element();
    match row.state {
        AgentState::Asks => sign(AppIcon::Asking, theme::ACCENT_TEXT_ON_SOFT),
        AgentState::Working | AgentState::Asleep => div()
            .text_color(c(theme::RUNNING))
            .child(spinner(SharedString::from(format!(
                "agent-spin-{}-{}",
                row.agent.execution, row.agent.agent
            ))))
            .into_any_element(),
        AgentState::Queued => sign(AppIcon::CircleTodo, theme::TEXT_SUBTLE),
        AgentState::Done => sign(AppIcon::Check, theme::SUCCESS),
        AgentState::Failed => sign(AppIcon::CircleAlert, theme::DANGER),
    }
}

/// `place`: say in which worktree it works.
fn agent_item(
    shell: &Shell,
    row: &AgentRow,
    place: bool,
    cx: &mut Context<Shell>,
) -> Stateful<Div> {
    let selected = shell.thread.panel == Panel::Agent(row.agent.clone());
    let asks = row.state == AgentState::Asks;
    let agent = row.agent.clone();
    let worktree = row.worktree.clone().filter(|_| place);
    // The mailbox shows the last words of an agent; the tree, what it does.
    let line = match &row.last {
        Some(last) if prefs::agents_inbox() && !asks => last.clone(),
        _ => row.line.clone(),
    };
    let mut item = focusable(
        div()
            .id(SharedString::from(format!(
                "agent-{}-{}",
                agent.execution, agent.agent
            )))
            .flex()
            .flex_none()
            .items_start()
            .gap_2()
            .pl(px(26.))
            .pr(px(8.))
            .py(px(8.))
            .rounded(theme::radius_small())
            .border_1()
            .border_color(gpui_kit::transparent_black())
            .cursor_pointer()
            .role(Role::Button)
            .aria_label(row.title.clone())
            .on_click(cx.listener(move |this, _, _, cx| {
                open_panel(this, Panel::Agent(agent.clone()), cx);
            })),
    )
    .child(div().flex_none().mt(px(2.)).child(state_icon(row)))
    .child(
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .gap_0p5()
            .child(
                div()
                    .flex()
                    .items_baseline()
                    .gap_2()
                    .child({
                        let title = div().flex_1().min_w_0().truncate().child(row.title.clone());
                        if row.is_live() {
                            title.font_weight(FontWeight::SEMIBOLD)
                        } else {
                            title
                        }
                    })
                    .child(
                        div()
                            .flex_none()
                            .text_size(px(theme::TEXT_META))
                            .text_color(c(theme::TEXT_SUBTLE))
                            .child(row.age.clone()),
                    ),
            )
            .children((!line.is_empty()).then(|| {
                div()
                    .truncate()
                    .text_size(px(theme::TEXT_SECONDARY))
                    .text_color(c(match row.state {
                        AgentState::Failed => theme::DANGER,
                        _ => theme::TEXT_STRONG_MUTED,
                    }))
                    .child(line)
            }))
            .children(worktree.map(mono_label)),
    );
    if prefs::agents_inbox() {
        item = item.pl(px(8.));
    }
    if asks {
        item = item.bg(c(theme::YOUR_TURN_BG));
    } else if !selected {
        item = item.hover(|s| s.bg(c(theme::SURFACE_MUTED)));
    }
    if selected {
        item = item.border_color(c(theme::TEXT));
        if !asks {
            item = item.bg(c(theme::SURFACE));
        }
    }
    item
}

// ---------------------------------------------------------------- shared by the panels

/// The title of the task, where it stands, what the human can do on its run, and the two tabs.
fn task_header(shell: &Shell, row: &Row, agents_hidden: bool, cx: &mut Context<Shell>) -> Div {
    let task = &row.task;
    let title = div()
        .flex()
        .items_center()
        .gap_3()
        .children(agents_hidden.then(|| {
            square_button(
                "agents-show",
                AppIcon::PanelShow,
                vec![tr("ui.thread.agents.show")],
                SquareKind::Ghost,
            )
            .on_click(cx.listener(|this, _, _, cx| {
                this.thread.agents_shown = Some(true);
                cx.notify();
            }))
        }))
        .child(
            div()
                .flex()
                .flex_1()
                .min_w_0()
                .items_baseline()
                .gap_3()
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_size(px(22.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(task.title.clone()),
                )
                .child(mono_label(projects_text(task)).flex_shrink_0()),
        )
        .children(actions(shell, row, cx));
    let segments = model::task_segments(row);
    let bar = if segments.is_empty() {
        div()
            .w(px(200.))
            .child(progress_bar(row.done, theme::SUCCESS))
    } else {
        segment_line(&segments, 34., false)
    };
    let progress = div()
        .flex()
        .items_center()
        .gap(px(18.))
        .child(
            div()
                .flex_none()
                .text_size(px(17.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(row.progress.clone()),
        )
        .children(task.progress.is_some().then_some(bar))
        .child(
            div()
                .min_w_0()
                .truncate()
                .text_color(c(theme::TEXT_STRONG_MUTED))
                .child(model::task_summary(row)),
        );
    let description = shell.thread.panel == Panel::Description;
    div()
        .flex()
        .flex_none()
        .flex_col()
        .gap(px(10.))
        .pt_5()
        .px(px(SIDE))
        .border_b_1()
        .border_color(c(theme::BORDER))
        .child(title)
        .child(progress)
        .child(
            div()
                .flex()
                .gap_3()
                .mb(px(-1.))
                .child(
                    panel_tab("tab-talk", tr("ui.thread.tab.talk"), !description)
                        .on_click(cx.listener(|this, _, _, cx| open_panel(this, Panel::Talk, cx))),
                )
                .child(
                    panel_tab(
                        "tab-description",
                        tr("ui.thread.tab.description"),
                        description,
                    )
                    .on_click(
                        cx.listener(|this, _, _, cx| open_panel(this, Panel::Description, cx)),
                    ),
                ),
        )
}

/// Space on both sides of the main area.
const SIDE: f32 = 32.;
/// Where the text of an agent or of a document starts: right of the back button.
const INDENT: f32 = 80.;

fn panel_tab(id: &'static str, label: SharedString, selected: bool) -> Stateful<Div> {
    tab(id, label, selected)
        .px(px(2.))
        .mr_3()
        .text_size(px(15.))
}

/// What the human can do on the run, then "the technical details".
fn actions(shell: &Shell, row: &Row, cx: &mut Context<Shell>) -> Option<Div> {
    let mut bar = div().flex().flex_none().items_center().gap_2();
    if row.task.closed_at.is_some() {
        let (project, task) = (
            row.task
                .project()
                .cloned()
                .unwrap_or_else(|| crate::client::api::NO_PROJECT.into()),
            row.task.id.clone(),
        );
        return Some(
            bar.child(
                button_with_icon(
                    "reopen-task",
                    AppIcon::Reopen,
                    tr("ui.icons.reopen"),
                    BtnKind::Secondary,
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    crate::screens::close_task::reopen(
                        this,
                        project.clone(),
                        task.clone(),
                        window,
                        cx,
                    );
                })),
            ),
        );
    }
    let card = shell.store.task(&row.task.id)?;
    if let Some(exec) = &shell.cockpit.exec {
        bar = bar.child(lifecycle::action_bar(shell, card, exec, true, cx));
    }
    Some(
        bar.child(
            square_button(
                "open-details",
                AppIcon::PanelDetails,
                vec![tr("ui.thread.details")],
                SquareKind::Outline,
            )
            .on_click(cx.listener(|this, _, window, cx| this.go(Route::Cockpit, window, cx))),
        ),
    )
}

/// The back button and "Task > page", over what is under the task.
fn breadcrumb(row: &Row, back: Panel, page: String, cx: &mut Context<Shell>) -> Div {
    let to_task = back.clone();
    div()
        .flex()
        .items_center()
        .gap_4()
        .child(
            square_button(
                "panel-back",
                AppIcon::Back,
                vec![tr("ui.thread.back")],
                SquareKind::Outline,
            )
            .on_click(cx.listener(move |this, _, _, cx| open_panel(this, back.clone(), cx))),
        )
        .child(
            div()
                .flex()
                .flex_1()
                .min_w_0()
                .items_center()
                .gap_2()
                .child(
                    focusable(
                        div()
                            .id("crumb-task")
                            .min_w_0()
                            .max_w(relative(0.45))
                            .truncate()
                            .text_size(px(15.))
                            .text_color(c(theme::ACCENT_TEXT_ON_SOFT))
                            .cursor_pointer()
                            .role(Role::Link)
                            .hover(|s| s.underline()),
                    )
                    .on_click(
                        cx.listener(move |this, _, _, cx| open_panel(this, to_task.clone(), cx)),
                    )
                    .child(row.task.title.clone()),
                )
                .child(icon_colored(
                    AppIcon::ChevronRight,
                    ICON_SMALL,
                    theme::TEXT_SUBTLE,
                ))
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_size(px(18.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(page),
                ),
        )
}

/// The pieces of a progress, side by side. `soft`: what is done but not verified is lighter.
fn segment_line(segments: &[Segment], width: f32, soft: bool) -> Div {
    let mut line = div().flex().flex_none().gap_1();
    for segment in segments {
        let color = match segment {
            Segment::Verified => c(theme::SUCCESS),
            Segment::Done if soft => c(theme::SUCCESS).opacity(0.55),
            Segment::Done => c(theme::SUCCESS),
            Segment::Asking => c(theme::ACCENT),
            Segment::Doing => c(theme::RUNNING),
            Segment::Todo => c(theme::BORDER_STRONG),
            Segment::Dropped => c(theme::TEXT_SUBTLE).opacity(0.7),
        };
        line = line.child(div().w(px(width)).h(px(8.)).rounded_full().bg(color));
    }
    line
}

/// The name of an agent; a click opens its work.
fn agent_chip(
    id: impl Into<ElementId>,
    shell: &Shell,
    agent: &AgentRef,
    cx: &mut Context<Shell>,
) -> Stateful<Div> {
    let title = model::agent_title(&shell.thread.runs, agent);
    let agent = agent.clone();
    focusable(
        div()
            .id(id)
            .flex()
            .flex_none()
            .items_center()
            .gap_1p5()
            .max_w_full()
            .h(px(30.))
            .px(px(10.))
            .rounded(theme::radius_small())
            .border_1()
            .border_color(c(theme::BORDER))
            .bg(c(theme::SURFACE))
            .text_size(px(theme::TEXT_SECONDARY))
            .text_color(c(theme::TEXT_STRONG_MUTED))
            .cursor_pointer()
            .role(Role::Button)
            .aria_label(title.clone())
            .hover(|s| s.bg(c(theme::SURFACE_MUTED)))
            .on_click(cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                open_panel(this, Panel::Agent(agent.clone()), cx);
            })),
    )
    .child(icon(AppIcon::Agent, ICON_SMALL))
    .child(div().min_w_0().truncate().child(title))
}

/// Follows the end of a conversation, unless the human scrolled up to read.
fn follow(scroll: &ScrollHandle) {
    let left = f32::from(scroll.max_offset().y) + f32::from(scroll.offset().y);
    if left < 60. {
        scroll.scroll_to_bottom();
    }
}

/// Blocks drawn at once; the older ones come with "Show what came before".
const SHOWN_BLOCKS: usize = 120;

/// How many blocks to skip, and the button that brings them back.
fn older(shell: &Shell, total: usize, cx: &mut Context<Shell>) -> (usize, Option<Div>) {
    let hidden = total.saturating_sub(SHOWN_BLOCKS);
    if hidden == 0 || shell.thread.show_all {
        return (0, None);
    }
    let more = div().flex().justify_center().child(
        button(
            "show-older",
            trn("ui.thread.older", hidden),
            BtnKind::Secondary,
        )
        .on_click(cx.listener(|this, _, _, cx| {
            this.thread.show_all = true;
            cx.notify();
        })),
    );
    (hidden, Some(more))
}
