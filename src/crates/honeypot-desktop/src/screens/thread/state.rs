//! What the task page keeps: the data of the open task, and the tabs of each task with what the
//! human unfolded, wrote and scrolled in them.

use std::collections::{HashMap, HashSet};
use std::time::Instant;

use gpui_kit::*;
use honeypot_core::pull_request::ProjectPulls;
use honeypot_core::{AgentRef, TaskId};

use super::agent_name::Naming;
use super::agent_waiting::Editing;
use super::document_links::Opening;
use super::document_notes::MyNotes;
use super::document_state::Paper;
use super::file_editor::{Draft, Leaving};
use super::file_page::Source;
use super::files_drawer::Explorer;
use super::git_actions::GitWork;
use super::home_state::{self, HomeData};
use super::new_agent::{self, NewAgent};
use super::reading::Reading;
use super::team_state::TeamData;
use super::terminal::Leave;
use super::terminal_screen::TerminalScreen;
use crate::app::Shell;
use crate::harness_check;
use crate::screens::conversation::{self, Composer, WriteTo};
use crate::screens::task_tip::TaskTip;
use honeypot_client::board::{DocumentDetail, DocumentSummary, RunAgents, TaskNote, TaskThread};
use honeypot_client::{AgentTranscript, TaskPlace};
use honeypot_ui::i18n::tr;
use honeypot_view::own_commands::{Reach, harness_alone};
use honeypot_view::tabs::{MAX_PANES, Tab, Tabs};
use honeypot_view::thread::{ItemFilter, Place, find_agent, suggested_reply};

/// One tab: what it read, and how the human left it.
#[derive(Default)]
pub struct Page {
    pub(super) transcript: Option<std::sync::Arc<AgentTranscript>>,
    /// Document tab; on the home tab, the summary the agents left.
    pub(super) document: Option<DocumentDetail>,
    pub(super) source: Source,
    /// The file of the tab is being written.
    pub(super) draft: Option<Draft>,
    /// Terminal tab: its shell stops when the page goes away.
    pub(super) terminal: Option<Entity<TerminalScreen>>,
    /// Agent tab: how the human reads the conversation.
    pub(super) reading: Reading,
    /// The whole conversation, not its last part only.
    pub(super) show_all: bool,
    pub(super) show_steps: bool,
    /// Home tab in one column: the band "Where it stands" is unfolded.
    pub(super) show_request: bool,
    pub(super) show_notes: bool,
    /// Document tab: its versions, its passages, what is written about it.
    pub(super) paper: Paper,
    pub(super) filter: ItemFilter,
    /// The point of a document whose history shows.
    pub(super) open_item: Option<String>,
    /// Created the first time the page shows its message box.
    pub(super) message: Option<Composer>,
    pub(super) focus_on_arrival: bool,
    /// Agent tab: the waiting message being changed.
    pub(super) editing: Option<Editing>,
    pub(super) scroll: ScrollHandle,
    /// The tab of an agent not started yet: who, and on what.
    pub(super) new_agent: NewAgent,
    /// Home tab: the column of the request when it has its own, and the one at the right.
    pub(super) request_scroll: ScrollHandle,
    pub(super) side_scroll: ScrollHandle,
    pub(super) summary_scroll: ScrollHandle,
    /// Home tab: the technical details, in a very wide window.
    pub(super) details_scroll: ScrollHandle,
    /// Home tab: what waits for the human, above what scrolls.
    pub(super) waiting_scroll: ScrollHandle,
    /// Home tab: the report and the review, in place of the conversation.
    pub(super) review_scroll: ScrollHandle,
    /// Home tab: the blocks of the last draw, to notice the new ones.
    pub(super) seen: usize,
}

/// The tabs of one task and their pages, and how the human left the sections of the column.
#[derive(Default)]
struct Work {
    tabs: Tabs,
    pages: HashMap<Tab, Page>,
    explorer: Explorer,
    git: GitWork,
    home: HomeData,
    team: TeamData,
}

pub struct ThreadState {
    /// The task the fields below belong to.
    pub(in crate::screens) task: Option<TaskId>,
    /// The thread arrived at least once.
    pub(super) ready: bool,
    /// Since when its page is on screen: see [`waiting::settle`](super::waiting::settle).
    pub(super) entered: Instant,
    /// Its conversation and its documents were read.
    pub(super) heard: (bool, bool),
    pub(crate) summary_visible: bool,
    pub(super) summary_choice: Option<bool>,
    pub(super) summary_docked: bool,
    pub(super) prefer_talk: bool,
    pub(super) summary_compact: bool,
    pub(super) can_dock: bool,
    pub(super) thread: TaskThread,
    pub(in crate::screens) runs: Vec<RunAgents>,
    pub(super) documents: Vec<DocumentSummary>,
    pub(super) notes: Vec<TaskNote>,
    /// The folders where the task works, with the state of their branch.
    pub(in crate::screens) places: Vec<TaskPlace>,
    pub(super) places_read: bool,
    /// The pull requests of the projects of the task.
    pub(super) pulls: Vec<ProjectPulls>,

    work: Work,
    /// The tabs of the other tasks.
    kept: HashMap<TaskId, Work>,
    /// A page never opened: the default of each choice.
    blank: Page,

    /// Groups of agents whose fold is not the default one.
    pub(super) toggled: HashSet<Place>,
    pub(super) list_scroll: ScrollHandle,
    /// The drawer "For later" under the list.
    pub(super) later_scroll: ScrollHandle,
    /// The list has yet to show the open task (once: the human may then fold or scroll).
    pub(super) reveal: bool,
    /// The card of the task under the pointer, here and on the Board.
    pub tip: TaskTip,
    /// The row of tabs of each pane.
    pub(super) bars: [ScrollHandle; MAX_PANES],
    /// Asked before losing what is written in a file.
    pub leaving: Option<Leaving>,
    /// The file a document asked for, until the service says which folder has it.
    pub(super) opening: Option<Opening>,
    /// The private notes of the task, while they are open.
    pub(super) my_notes: Option<MyNotes>,
    /// Asked before leaving the app while a command runs in a terminal.
    pub quitting: Option<Leave>,
    /// The agent whose name is being changed.
    pub(super) naming: Option<Naming>,
    /// The tab the keyboard was given to.
    pub(super) shown: Option<Tab>,
    pub focus: FocusHandle,
}

impl ThreadState {
    /// The folders where the open task works, as last read.
    pub fn places(&self) -> &[TaskPlace] {
        &self.places
    }

    pub fn new(cx: &mut Context<Shell>) -> Self {
        Self {
            task: None,
            ready: false,
            entered: Instant::now(),
            heard: (false, false),
            summary_visible: false,
            summary_choice: None,
            summary_docked: false,
            prefer_talk: false,
            summary_compact: false,
            can_dock: false,
            thread: TaskThread::default(),
            runs: Vec::new(),
            documents: Vec::new(),
            notes: Vec::new(),
            places: Vec::new(),
            places_read: false,
            pulls: Vec::new(),
            work: Work::default(),
            kept: HashMap::new(),
            blank: Page::default(),
            toggled: HashSet::new(),
            list_scroll: ScrollHandle::new(),
            later_scroll: ScrollHandle::new(),
            reveal: false,
            tip: TaskTip::default(),
            bars: std::array::from_fn(|_| ScrollHandle::new()),
            leaving: None,
            opening: None,
            my_notes: None,
            quitting: None,
            naming: None,
            shown: None,
            focus: cx.focus_handle(),
        }
    }

    /// Another task: its own tabs come back, nothing else of the last one stays.
    pub(super) fn enter(&mut self, task: &TaskId) {
        let work = self.kept.remove(task).unwrap_or_default();
        let mut left = std::mem::replace(&mut self.work, work);
        if let Some(last) = self.task.replace(task.clone()) {
            // Read again when the human comes back.
            for page in left.pages.values_mut() {
                page.transcript = None;
                page.reading.forget_talk();
                page.reading.leave();
                page.document = None;
                page.paper.leave();
                page.source.forget();
            }
            left.team.leave();
            left.explorer.leave();
            // The logbook and the lists are fetched again. Keep edits, folds and navigation.
            left.home.book = Default::default();
            left.home.questions.clear();
            left.home.private.clear();
            left.home.orphans.clear();
            self.kept.insert(last, left);
        }
        self.ready = false;
        self.entered = Instant::now();
        self.heard = (false, false);
        self.reveal = true;
        self.tip.hide();
        self.thread = TaskThread::default();
        self.runs.clear();
        self.documents.clear();
        self.notes.clear();
        self.places.clear();
        self.places_read = false;
        self.pulls.clear();
        self.toggled.clear();
        self.leaving = None;
        self.opening = None;
        self.my_notes = None;
        self.naming = None;
        self.shown = None;
    }

    /// The terminals of every task.
    pub(super) fn terminals(&self) -> impl Iterator<Item = &Entity<TerminalScreen>> {
        let works = self.kept.values().chain([&self.work]);
        works.flat_map(|work| work.pages.values().filter_map(|p| p.terminal.as_ref()))
    }

    pub(super) fn terminals_of(
        &self,
        task: &TaskId,
    ) -> impl Iterator<Item = (&Tab, &Entity<TerminalScreen>)> {
        let work = if self.task.as_ref() == Some(task) {
            Some(&self.work)
        } else {
            self.kept.get(task)
        };
        let pages = work.into_iter().flat_map(|work| &work.pages);
        pages.filter_map(|(tab, page)| Some((tab, page.terminal.as_ref()?)))
    }

    /// Closes a tab of any task.
    pub(super) fn close_in(&mut self, task: &TaskId, tab: &Tab) {
        if let Some(work) = self.work_of(task) {
            work.tabs.close(tab);
            work.pages.remove(tab);
        }
    }

    /// Another language: the text fields keep their hint from their creation, so each one gets the
    /// new one. What is written in them stays, in every task.
    pub fn say_hints(&mut self, window: &mut Window, cx: &mut App) {
        for work in self.kept.values_mut().chain([&mut self.work]) {
            work.explorer.say_hint(window, cx);
            work.git.say_hint(window, cx);
            work.team.forget_example(cx);
            for (tab, page) in &mut work.pages {
                if let Some(message) = &mut page.message {
                    message.say_hint(tr(write_hint(tab)), window, cx);
                }
                if let Some(search) = &page.reading.search {
                    home_state::say_hint(&search.input, "ui.talk.search", window, cx);
                }
            }
        }
    }

    pub(super) fn home(&self) -> &HomeData {
        &self.work.home
    }

    pub(super) fn home_mut(&mut self) -> &mut HomeData {
        &mut self.work.home
    }

    pub(super) fn home_of(&mut self, task: &TaskId) -> Option<&mut HomeData> {
        Some(&mut self.work_of(task)?.home)
    }

    pub(super) fn team(&self) -> &TeamData {
        &self.work.team
    }

    pub(super) fn team_mut(&mut self) -> &mut TeamData {
        &mut self.work.team
    }

    pub(super) fn team_of(&mut self, task: &TaskId) -> Option<&mut TeamData> {
        Some(&mut self.work_of(task)?.team)
    }

    pub(super) fn git(&self) -> &GitWork {
        &self.work.git
    }

    pub(super) fn git_mut(&mut self) -> &mut GitWork {
        &mut self.work.git
    }

    pub(super) fn git_of(&mut self, task: &TaskId) -> Option<&mut GitWork> {
        Some(&mut self.work_of(task)?.git)
    }

    pub(super) fn explorer(&self) -> &Explorer {
        &self.work.explorer
    }

    pub(super) fn explorer_mut(&mut self) -> &mut Explorer {
        &mut self.work.explorer
    }

    pub(in crate::screens) fn tabs(&self) -> &Tabs {
        &self.work.tabs
    }

    /// Changes the tabs, and forgets the pages of the closed ones.
    pub(super) fn change_tabs(&mut self, change: impl FnOnce(&mut Tabs)) {
        // A terminal it leaves on screen gets the keyboard.
        self.shown = None;
        change(&mut self.work.tabs);
        let tabs = &self.work.tabs;
        for (tab, page) in &mut self.work.pages {
            if !tabs.visible().any(|shown| shown == tab) {
                page.reading.leave();
            }
        }
        // The words written about a document wait for its tab to open again.
        self.work.pages.retain(|tab, page| {
            *tab == Tab::Home || page.paper.written || tabs.open().any(|open| open == tab)
        });
        let pane = tabs.focus();
        if let Some(ix) = tabs.panes()[pane].active_index() {
            self.bars[pane].scroll_to_item(ix);
        }
    }

    pub(super) fn page(&self, tab: &Tab) -> &Page {
        self.work.pages.get(tab).unwrap_or(&self.blank)
    }

    pub(super) fn page_mut(&mut self, tab: &Tab) -> &mut Page {
        self.work.pages.entry(tab.clone()).or_default()
    }

    fn work_of(&mut self, task: &TaskId) -> Option<&mut Work> {
        if self.task.as_ref() == Some(task) {
            Some(&mut self.work)
        } else {
            self.kept.get_mut(task)
        }
    }

    pub(super) fn page_of(&mut self, task: &TaskId, tab: &Tab) -> Option<&mut Page> {
        self.work_of(task)?.pages.get_mut(tab)
    }

    /// The message box of a tab; `None` when the tab was closed.
    pub fn composer(&mut self, task: &TaskId, tab: &Tab) -> Option<&mut Composer> {
        self.page_of(task, tab)?.message.as_mut()
    }

    pub fn has_composer(&self, task: &TaskId, tab: &Tab) -> bool {
        self.task.as_ref() == Some(task)
            && self
                .work
                .pages
                .get(tab)
                .is_some_and(|page| page.message.is_some())
    }

    /// The conversation of the open task, as last read.
    pub fn said(&self) -> &TaskThread {
        &self.thread
    }

    /// What the page of this agent shows.
    pub fn transcript(&self, agent: &AgentRef) -> Option<&AgentTranscript> {
        self.page(&Tab::Agent(agent.clone())).transcript.as_deref()
    }

    pub(super) fn agent_count(&self) -> usize {
        self.runs.iter().map(|r| r.agents.len()).sum()
    }
}

fn write_hint(tab: &Tab) -> &'static str {
    match tab {
        Tab::Agent(_) => "ui.thread.write_agent",
        Tab::NewAgent => "ui.thread.new_agent.write",
        _ => "ui.thread.write",
    }
}

/// Makes the message box of a page the first time it shows, and folds or opens it; returns whom it
/// writes to.
pub(super) fn message_box(
    shell: &mut Shell,
    tab: &Tab,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> Option<WriteTo> {
    let to = WriteTo::Task(shell.thread.task.clone()?, tab.clone());
    if shell.thread.page(tab).message.is_none() {
        let composer = Composer::new(tr(write_hint(tab)), to.clone(), window, cx);
        shell.thread.page_mut(tab).message = Some(composer);
    }
    // The page of an agent follows the end of its conversation at each draw.
    let scroll = (*tab == Tab::Home).then(|| shell.thread.page(tab).scroll.clone());
    conversation::settle(shell, &to, scroll.as_ref(), window, cx);
    Some(to)
}

/// What the human may answer in a tab: to its agent, or to the one that reads what is written to
/// the task.
pub fn suggestion(shell: &Shell, task: &TaskId, tab: &Tab) -> Option<String> {
    let st = &shell.thread;
    let agent = match tab {
        Tab::Agent(agent) => agent,
        Tab::NewAgent => return None,
        _ => st.thread.recipient.as_ref()?,
    };
    let open = st.task.as_ref() == Some(task);
    open.then(|| suggested_reply(&st.runs, agent)).flatten()
}

/// What the commands of HoneyPot can do in the conversation of a tab: nothing when it is not the
/// one of an agent.
pub fn reach(shell: &Shell, task: &TaskId, tab: &Tab) -> Reach {
    let st = &shell.thread;
    let Tab::Agent(id) = tab else {
        return Reach::default();
    };
    let agent = find_agent(&st.runs, id).filter(|_| st.task.as_ref() == Some(task));
    match (agent, &st.page(tab).transcript) {
        (Some(agent), Some(transcript)) => Reach {
            harness: harness_check::normalize(harness_alone(
                agent.harness.as_deref().unwrap_or_default(),
            )),
            state: transcript.conversation.clone(),
            adjustable: true,
            free_chat: false,
        },
        _ => Reach::default(),
    }
}

/// Writes to the task (HoneyPot chooses who reads it), or to the agent of the tab: the message
/// then shows in the thread of the task too. An agent at work reads it at once when its harness can
/// take it; else the engine keeps it until the end of the turn.
pub fn send(
    shell: &mut Shell,
    task: &TaskId,
    tab: &Tab,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    let agent = match tab {
        Tab::NewAgent => return new_agent::start(shell, task, window, cx),
        Tab::Agent(agent) => Some(agent.clone()),
        _ if shell.thread.thread.can_write() => None,
        _ => return,
    };
    let Some(page) = shell.thread.page_of(task, tab) else {
        return;
    };
    let Some(message) = page.message.as_ref().and_then(|m| m.message(cx)) else {
        return;
    };
    page.scroll.scroll_to_bottom();
    page.reading.since = None;
    page.reading.only_pictures = false;
    let (to, machine) = (
        WriteTo::Task(task.clone(), tab.clone()),
        shell.machine_of(task),
    );
    let task = task.clone();
    conversation::post(
        shell,
        to,
        machine,
        message,
        window,
        cx,
        move |client, message| client.write_to_task(&task, message, agent),
    );
}
