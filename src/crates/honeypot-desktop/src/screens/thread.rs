//! The thread of a task ("Fil"): the tasks on the left, the agents of the open one next to them,
//! then what the human reads: the conversation of the task, its description and documents, or the
//! work of one agent. What the blocks say comes from `honeypot_view::thread`.
//!
//! The open task is `shell.cockpit.selected`: the technical details of its run (`cockpit`) and
//! this screen always show the same one.

use std::collections::HashSet;

use gpui_kit::*;
use honeypot_core::{AgentRef, TaskId};
use jiff::Timestamp;

use crate::app::Shell;
use crate::prefs;
use crate::screens::conversation::Composer;
use crate::screens::prepare;
use honeypot_client::AgentTranscript;
use honeypot_client::board::{DocumentDetail, DocumentSummary, RunAgents, TaskNote, TaskThread};
use honeypot_ui::components::*;
use honeypot_ui::i18n::tr;
use honeypot_ui::layout::viewport_width;
use honeypot_ui::theme::{self, c};
use honeypot_view::board::{Board, Group};
use honeypot_view::thread::{ItemFilter, Place};

mod agent;
mod agent_list;
mod documents;
mod panel_parts;
mod talk;
mod task_header;
mod task_list;

use agent_list::agents_column;
use panel_parts::{INDENT, SIDE, agent_chip, breadcrumb, follow, older, segment_line};
use task_header::{panel_tab, task_header};
pub use task_list::key_bindings;
use task_list::task_list;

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
        &TaskId::from(honeypot_client::mock::board::BIG_TASK),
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
    honeypot_view::board::board(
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
    crate::focus::claim_focus(shell, &shell.thread.focus, window, cx);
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
        // Never started: the page to prepare it, with "Launch".
        Some(row) if row.task.latest_execution.is_none() && row.task.closed_at.is_none() => {
            prepare::render(shell, &row.task, window, cx)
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
