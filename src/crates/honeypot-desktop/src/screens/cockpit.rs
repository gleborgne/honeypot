//! Task cockpit (Main.dc.html): task list, step timeline, agent lanes, tabs Log / Diff /
//! Artifacts, message bar, checkpoints, artifacts and the "next decision" callout.

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::*;
use honeypot_core::{AgentRef, ExecutionId, ExecutionStatus, RequestId, TaskId};

use crate::app::{Route, Shell};
use crate::code_colors::CodeColors;
use crate::screens::conversation::{Composer, WriteTo, post};
use crate::screens::decisions;
use crate::screens::lifecycle::LifecycleState;
use crate::store::Store;
use honeypot_client::board::BoardTask;
use honeypot_client::*;
use honeypot_ui::components::*;
use honeypot_ui::i18n::tr;
use honeypot_ui::theme::{self, c};
use honeypot_view::own_commands::Reach;
use honeypot_view::viewmodel::{self, LogRow};

mod activity_tab;
mod agent_lanes;
mod artifacts_tab;
mod diff_tab;
mod header;
mod log_tab;
mod main_area;
mod message_bar;
mod side_panel;
mod steps;
mod tabs;
mod technical;

use main_area::main_area;
pub use technical::technical;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    /// The description of the task, in Markdown, with its pasted images.
    Description,
    /// The activity summary: a few facts per step (the default tab).
    Activity,
    /// The raw log, filtered.
    Log,
    Diff,
    Artifacts,
    /// The conversation of one agent (`CockpitState::chat_agent`).
    Chat,
}

/// A run, as far as the actions on it need to know.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShownRun {
    pub id: ExecutionId,
    pub status: ExecutionStatus,
    /// The first folder its agents work in.
    pub workdir: Option<String>,
}

impl ShownRun {
    pub fn of(exec: &ExecutionView) -> Self {
        Self {
            id: exec.id.clone(),
            status: exec.status,
            workdir: exec.workdirs.first().cloned(),
        }
    }
}

pub struct CockpitState {
    pub selected: Option<TaskId>,
    pub exec: Option<ExecutionView>,
    pub tab: Tab,
    entries: Vec<LogEntry>,
    rows: Vec<LogRow>,
    /// What the raw log shows, and the indexes of the lines it keeps.
    pub(crate) log_filter: viewmodel::LogFilter,
    log_search: Entity<InputState>,
    visible: Vec<usize>,
    follow: bool,
    log_scroll: UniformListScrollHandle,
    log_focus: FocusHandle,
    diff_lines: Vec<DiffLine>,
    /// Closing the task removed what the changes are compared with.
    diff_gone: bool,
    diff_colors: CodeColors,
    diff_scroll: UniformListScrollHandle,
    /// Name and text of the artifact being read.
    artifact: Option<(String, String)>,
    message: Composer,
    /// The agents of the execution that hold (or held) a conversation.
    sessions: Vec<AgentSession>,
    /// Index of the session that receives the message.
    target: usize,
    /// The recipient menu of the message bar is open.
    target_menu: bool,
    /// The agent whose conversation the Chat tab shows, and that conversation.
    chat_agent: Option<String>,
    transcript: Option<std::sync::Arc<AgentTranscript>>,
    copied: bool,
    /// History, confirmations and the "why" of the execution (`screens/lifecycle.rs`).
    pub life: LifecycleState,
    pub focus: FocusHandle,
    /// The page: decisions, steps, tabs, one under the other.
    page_scroll: ScrollHandle,
    /// Bring the tabs to the top of the page at the next render (one was opened from elsewhere).
    pub(crate) reveal_tabs: bool,
    /// Compact windows: the horizontal strip of steps.
    steps_scroll: ScrollHandle,
    /// Scroll the current step into view at the next render (a task was opened).
    reveal_step: bool,
    /// Compact windows: the side panel shows over the work area.
    side_open: bool,
}

impl CockpitState {
    pub fn new(window: &mut Window, cx: &mut Context<Shell>) -> Self {
        let message = Composer::new(
            tr("ui.cockpit.message.placeholder"),
            WriteTo::Run,
            window,
            cx,
        );
        let log_search =
            cx.new(|cx| InputState::new(window, cx).placeholder(tr("ui.calm.log.search")));
        cx.subscribe_in(
            &log_search,
            window,
            |_: &mut Shell, _, event: &InputEvent, _, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            },
        )
        .detach();
        Self {
            selected: None,
            exec: None,
            tab: Tab::Activity,
            entries: vec![],
            rows: vec![],
            log_filter: viewmodel::LogFilter::default(),
            log_search,
            visible: vec![],
            follow: true,
            log_scroll: UniformListScrollHandle::new(),
            log_focus: cx.focus_handle(),
            diff_lines: vec![],
            diff_gone: false,
            diff_colors: CodeColors::default(),
            diff_scroll: UniformListScrollHandle::new(),
            artifact: None,
            message,
            sessions: vec![],
            target: 0,
            target_menu: false,
            chat_agent: None,
            transcript: None,
            copied: false,
            life: LifecycleState::default(),
            focus: cx.focus_handle(),
            page_scroll: ScrollHandle::new(),
            reveal_tabs: false,
            steps_scroll: ScrollHandle::new(),
            reveal_step: true,
            side_open: false,
        }
    }

    /// Same selection, fresh inputs and translated rows (after a language switch).
    pub fn rebuilt(&self, store: &mut Store, window: &mut Window, cx: &mut Context<Shell>) -> Self {
        let mut fresh = Self::new(window, cx);
        fresh.tab = self.tab;
        fresh.log_filter = viewmodel::LogFilter {
            search: String::new(),
            ..self.log_filter.clone()
        };
        fresh.side_open = self.side_open;
        if let Some(task) = self.selected.clone() {
            fresh.select(&task, store, window, cx);
        }
        fresh.target = self.target;
        fresh.chat_agent = self.chat_agent.clone();
        fresh.life.viewing = self.life.viewing.clone();
        fresh.reload(store);
        fresh
    }

    pub fn select(
        &mut self,
        task: &TaskId,
        store: &mut Store,
        _window: &mut Window,
        _cx: &mut Context<Shell>,
    ) {
        if self.selected.as_ref() != Some(task) {
            self.life.reset();
            self.exec = None;
            self.entries.clear();
            self.rows.clear();
            self.diff_lines.clear();
            self.sessions.clear();
            self.transcript = None;
            self.target = 0;
            self.target_menu = false;
            self.page_scroll.set_offset(Point::default());
            self.chat_agent = None;
            if self.tab == Tab::Chat {
                self.tab = Tab::Activity;
            }
        }
        self.selected = Some(task.clone());
        self.reveal_step = true;
        self.artifact = None;
        self.follow = true;
        // The page of the technical details reads the rest when it opens.
        self.refresh(store, false);
    }

    /// The run the actions of `task` are about, and where it stands. The Board already knows the
    /// latest one: nothing to wait for. `None`: an older one is asked for, and still on its way.
    pub fn shown_run(&self, task: &BoardTask) -> Option<ShownRun> {
        let read = self.exec.as_ref().filter(|exec| exec.task == task.id);
        if let Some(older) = &self.life.viewing {
            let exec = read.filter(|exec| exec.id == *older)?;
            return Some(ShownRun::of(exec));
        }
        match (&task.latest_execution, task.status) {
            (Some(id), Some(status)) => Some(ShownRun {
                id: id.clone(),
                status,
                workdir: None,
            }),
            _ => read.map(ShownRun::of),
        }
    }

    /// Reloads the execution of the selected task and its heavy parts (log, diff).
    pub fn reload(&mut self, store: &mut Store) {
        self.refresh(store, true);
    }

    /// The thread needs execution status, but only technical details use the log and diff.
    pub fn refresh(&mut self, store: &mut Store, details: bool) {
        let Some(task) = self.selected.clone() else {
            return;
        };
        self.exec = match self.life.viewing.clone() {
            Some(older) => {
                let exec = store.at(&task).client.execution_by_id(&task, &older);
                // While the cache loads, keep the older execution on screen.
                store
                    .keep(exec)
                    .or_else(|| self.exec.take().filter(|e| e.id == older))
            }
            None => {
                let client = &store.at(&task).client;
                // Its diff and its lanes take long, and only the details show them.
                let exec = match details {
                    true => client.execution(&task),
                    false => client.execution_record(&task),
                };
                match exec {
                    // On its way: what is known of this task stays on screen.
                    Err(ClientError::Loading) => self.exec.take().filter(|e| e.task == task),
                    read => store.keep(read).flatten(),
                }
            }
        };
        self.life.reload(&task, store);
        if !details {
            return;
        }
        self.entries.clear();
        self.rows.clear();
        let old_lines = std::mem::take(&mut self.diff_lines);
        let Some(id) = self.exec.as_ref().map(|e| e.id.clone()) else {
            return;
        };
        let log = store.at(&task).client.log(&id);
        self.entries = store.keep(log).unwrap_or_default();
        self.rows = self.entries.iter().map(viewmodel::log_row).collect();
        let diff = store.at(&task).client.diff(&id);
        self.diff_gone = matches!(&diff, Err(ClientError::Api { code, .. }) if code == "diff_gone");
        let diff = if self.diff_gone {
            Default::default()
        } else {
            store.keep(diff).unwrap_or_default()
        };
        self.diff_lines = viewmodel::flatten_diff(&diff);
        if self.diff_lines != old_lines {
            self.diff_colors = CodeColors::of_diff(&diff);
        }
        let sessions = store.at(&task).client.sessions(&id);
        if let Some(sessions) = store.keep(sessions) {
            self.sessions = sessions;
        }
        self.transcript = match &self.chat_agent {
            Some(agent) => {
                let transcript = store.at(&task).client.shared_transcript(&id, agent);
                // While the cache loads, keep the conversation on screen.
                store
                    .keep(transcript)
                    .or_else(|| self.transcript.take().filter(|t| &t.agent == agent))
            }
            None => None,
        };
    }

    /// The session that receives the message.
    fn target_session(&self) -> Option<&AgentSession> {
        self.sessions
            .get(self.target)
            .or_else(|| self.sessions.first())
    }

    /// Shows the conversation of `agent` in the Chat tab; messages go to it.
    pub(crate) fn open_chat(&mut self, agent: &str, store: &mut Store) {
        if let Some(n) = self.sessions.iter().position(|s| s.agent == agent) {
            self.target = n;
        }
        self.chat_agent = Some(agent.to_owned());
        self.tab = Tab::Chat;
        self.reveal_tabs = true;
        self.reload(store);
    }

    /// A live journal line. Returns `true` if it belongs to the open execution.
    pub fn push_log(&mut self, execution: &ExecutionId, entry: LogEntry) -> bool {
        if self.exec.as_ref().map(|e| &e.id) != Some(execution) {
            return false;
        }
        self.rows.push(viewmodel::log_row(&entry));
        self.entries.push(entry);
        true
    }
}

/// The list of the agents to write to is open.
pub fn picks_reader(shell: &Shell) -> bool {
    shell.cockpit.target_menu
}

pub fn composer(shell: &mut Shell) -> &mut Composer {
    &mut shell.cockpit.message
}

/// The agent that reads what the message box sends.
/// The conversation shown, when it is that of this agent.
pub(super) fn transcript<'a>(shell: &'a Shell, agent: &AgentRef) -> Option<&'a AgentTranscript> {
    let state = &shell.cockpit;
    let run = state.exec.as_ref().is_some_and(|e| e.id == agent.execution);
    let read = state.transcript.as_deref().filter(|_| run);
    read.filter(|transcript| transcript.agent == agent.agent)
}

pub fn message_reader(shell: &Shell) -> Option<AgentRef> {
    let state = &shell.cockpit;
    Some(AgentRef {
        execution: state.exec.as_ref()?.id.clone(),
        agent: state.target_session()?.agent.clone(),
    })
}

/// What the commands of HoneyPot can do in its conversation.
pub fn message_reach(shell: &Shell) -> Reach {
    let Some(session) = shell.cockpit.target_session() else {
        return Reach::default();
    };
    Reach {
        harness: crate::harness_check::normalize(&session.harness),
        state: session.conversation.clone(),
        adjustable: true,
        free_chat: false,
    }
}

pub fn send_message(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let state = &shell.cockpit;
    let Some(exec) = state.exec.as_ref() else {
        return;
    };
    let Some(session) = state.target_session() else {
        return;
    };
    let Some(message) = state.message.message(cx) else {
        return;
    };
    let (id, agent) = (exec.id.clone(), session.agent.clone());
    let (to, machine) = (WriteTo::Run, shell.open_machine());
    post(
        shell,
        to,
        machine,
        message,
        window,
        cx,
        move |client, message| client.send_message(&id, &agent, message),
    );
}

/// Answers a permission asked in an agent's conversation (the same request as in the inbox).
fn answer_permission(
    shell: &mut Shell,
    request: RequestId,
    allow: bool,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    let answer = if allow {
        Answer::Allow(PermissionScope::Once)
    } else {
        Answer::Deny
    };
    decisions::answer(shell, &request, answer, window, cx);
}

pub fn render(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) -> AnyElement {
    crate::focus::claim_focus(shell, &shell.cockpit.focus, window, cx);
    div()
        .size_full()
        .flex()
        .flex_col()
        .track_focus(&shell.cockpit.focus)
        .child(back_row(cx))
        .child(main_area(shell, window, cx))
        .into_any_element()
}

/// Back to the thread of the task: this page is one level under it.
fn back_row(cx: &mut Context<Shell>) -> Div {
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap_3()
        .px_4()
        .py_2()
        .bg(c(theme::SURFACE))
        .border_b_1()
        .border_color(c(theme::BORDER))
        .child(
            square_button(
                "details-back",
                AppIcon::Back,
                vec![tr("ui.thread.back")],
                SquareKind::Outline,
            )
            .on_click(cx.listener(|this, _, window, cx| this.go(Route::Thread, window, cx))),
        )
        .child(
            div()
                .font_weight(FontWeight::SEMIBOLD)
                .child(tr("ui.thread.details")),
        )
}
