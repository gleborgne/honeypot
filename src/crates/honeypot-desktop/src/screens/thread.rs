//! The page of a task ("Fil"): the tasks on the left, the column of the open one (agents), then
//! its tabs: the task itself, and each agent or document the human opened, side by side if they
//! want. What the blocks say comes from `honeypot_view::thread`, what the tabs do from
//! `honeypot_view::tabs`.
//!
//! The open task is `shell.cockpit.selected`: the technical details of its run (`cockpit`) and
//! this screen always show the same one.

use gpui_kit::*;
use honeypot_core::{AgentRef, TaskId};

use crate::app::Shell;
use crate::prefs;
use crate::screens::agent_review;
use crate::screens::conversation::{self, WriteTo};
use crate::screens::pickers::Menu;
use crate::screens::points;
use crate::screens::side_edge;
use crate::screens::task_filter::{scene, scoped};
use honeypot_client::OutgoingMessage;
use honeypot_ui::components::*;
use honeypot_ui::i18n::tr;
use honeypot_ui::layout::viewport_width;
use honeypot_ui::theme::{self, c};
use honeypot_view::board::{Group, Row};
use honeypot_view::branches::Step;
use honeypot_view::tabs::Tab;
use honeypot_view::thread::{Fold, Side, fit, summary_document};

mod agent;
pub(in crate::screens) mod agent_controls;
mod agent_list;
mod agent_map;
mod agent_name;
mod agent_search;
mod agent_talk;
mod agent_tools;
mod agent_waiting;
mod agent_width;
mod ask_card;
mod circles_card;
mod document_answers;
mod document_compare;
mod document_demo;
mod document_items;
mod document_links;
mod document_notes;
mod document_page;
mod history;
pub(crate) use document_page::open_at as open_source;
mod document_passage;
mod document_popup;
mod document_question;
mod document_remarks;
mod document_remarks_view;
mod document_state;
mod document_text;
mod document_top;
mod documents;
mod drawers;
mod file_editor;
mod file_page;
mod files_drawer;
mod git_actions;
mod git_drawer;
mod git_pulls;
mod head_bar;
mod home;
mod home_demo;
mod home_documents;
mod home_points;
mod home_request;
mod home_state;
mod home_status;
mod live_summary;
mod logbook;
mod logbook_edit;
mod logbook_map;
mod new_agent;
pub(super) use new_agent::investigate;
mod page_parts;
mod panes;
mod points_places;
mod reading;
mod report_card;
mod report_delivery;
mod request_card;
mod review_page;
mod search_bar;
mod side_rows;
mod spoken;
mod standing_band;
mod state;
mod step_squares;
mod tab_bar;
mod talk;
mod task_item;
mod task_list;
mod task_rail;
mod task_ring;
mod team_cards;
mod team_compare;
mod team_offer;
mod team_page;
mod team_state;
mod team_timeline;
mod terminal;
mod terminal_mouse;
mod terminal_screen;
mod terminal_search;
pub(crate) mod waiting;
mod waits;

pub use document_notes::{close as close_notes, dialog as notes_dialog};
pub use document_passage::close as close_passage;
use drawers::Drawer;
pub use file_editor::{leave_dialog, may_drop_files};
pub use points_places::{
    Passage, document_place, leave_passage, open_document_at, open_file, open_message,
    terminal_selection,
};
pub use state::{ThreadState, reach, send, suggestion};
pub use task_list::next_to;
pub(crate) use team_state::go_compare;
#[cfg(test)]
pub use terminal::pretend_command;
pub use terminal::{
    Leave, let_go, may_leave, quit_dialog, runs_in, set_demo as set_demo_terminals, stop_all,
    terminal_has_keyboard,
};

/// The keys of the task page.
pub fn key_bindings() -> Vec<KeyBinding> {
    let mut keys = task_list::key_bindings();
    keys.extend(panes::key_bindings());
    keys.extend(file_editor::key_bindings());
    keys
}

/// A conversation with an agent is on screen.
pub(crate) fn shows_talk(shell: &Shell) -> bool {
    let mut tabs = shell.thread.tabs().visible();
    tabs.any(|tab| matches!(tab, Tab::Agent(_)))
}

/// Reads only the conversations on screen again. Says whether one has something new.
pub(crate) fn reload_talks(shell: &mut Shell) -> bool {
    if shell.thread.task.is_none() || shell.thread.task != shell.cockpit.selected {
        return false;
    }
    let tabs: Vec<Tab> = shell.thread.tabs().visible().cloned().collect();
    tabs.iter()
        .fold(false, |news, tab| history::fetch(shell, tab) | news)
}

/// Reads what the open task shows. Through the cache: it never waits.
pub fn reload(shell: &mut Shell) {
    let Some(task) = shell.cockpit.selected.clone() else {
        return;
    };
    let st = &mut shell.thread;
    if st.task.as_ref() != Some(&task) {
        st.enter(&task);
    }
    let active = st.tabs().active().clone();
    history::fetch(shell, &active);
    let st = &mut shell.thread;
    let client = shell.store.at(&task).client.clone();
    if let Some(thread) = shell.store.keep(client.thread(&task)) {
        st.thread = thread;
        st.heard.0 = true;
    }
    if let Some(runs) = shell.store.keep(client.task_agents(&task)) {
        st.runs = runs;
        new_agent::arrived(st);
    }
    if let Some(documents) = shell.store.keep(client.documents(&task)) {
        st.documents = documents;
        st.heard.1 = true;
    }
    team_state::read(shell, client.as_ref(), &task);
    home_state::read(shell, client.as_ref(), &task);
    let visible: Vec<Tab> = shell.thread.tabs().visible().cloned().collect();
    for tab in visible {
        match &tab {
            Tab::Home => {
                if let Some(notes) = shell.store.keep(client.notes(&task)) {
                    shell.thread.notes = notes;
                }

                let summary = summary_document(&shell.thread.documents).map(|d| d.name.clone());
                if let Some(name) = summary
                    && let Some(document) = shell.store.keep(client.document(&task, &name))
                {
                    shell.thread.page_mut(&tab).document = Some(document);
                }
            }
            Tab::Agent(_) if tab != active => {
                history::fetch(shell, &tab);
            }
            Tab::Agent(_) => {}
            Tab::Document(name) => document_state::read(shell, &task, &tab, name),
            Tab::File { place, path } => file_page::read(shell, &task, &tab, place, path),
            // The team is read whatever is on screen: its tab comes when it is over.
            Tab::Team | Tab::NewAgent | Tab::Terminal { .. } => {}
        }
    }
    waiting::settle(shell);
    if let Some(places) = shell.store.keep(client.places(&task)) {
        shell.thread.places = places;
        shell.thread.places_read = true;
    }
    git_pulls::read(shell, client.as_ref(), &task);
    if Drawer::Files.is_open() {
        files_drawer::read(shell, &task);
    }
    if Drawer::Points.is_open() {
        points::read(shell, client.as_ref(), &task);
    }
    document_links::resume(shell);
    document_notes::read(shell, &task);
}

/// Opens a part of the task: its tab when it has one, else a new tab.
pub(in crate::screens) use document_remarks::unsent as unsent_remarks;
pub(in crate::screens) use logbook::open_changes;

/// The document that sums up the open task.
pub(in crate::screens) fn summary_name(shell: &Shell) -> Option<String> {
    summary_document(&shell.thread.documents).map(|document| document.name.clone())
}

pub fn open_tab(shell: &mut Shell, tab: Tab, cx: &mut Context<Shell>) {
    // Select before scheduling any reads for the new task.
    if let Some(task) = &shell.cockpit.selected
        && shell.thread.task.as_ref() != Some(task)
    {
        shell.thread.enter(task);
    }
    shell.thread.change_tabs(|tabs| tabs.show(tab));
    reload(shell);
    cx.notify();
}

/// Unfolds the column of the task on its points.
pub fn open_points(shell: &mut Shell, cx: &mut Context<Shell>) {
    prefs::set_column_folded(false);
    Drawer::Points.open();
    reload(shell);
    cx.notify();
}

/// Opens an agent with the keyboard in its message box.
/// Opens a task on the conversation of one of its agents, the keyboard in the message.
pub fn open_to_write(
    shell: &mut Shell,
    task: &TaskId,
    agent: &AgentRef,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    shell.open_task(task, window, cx);
    write_to(shell, agent, window, cx);
}

fn write_to(shell: &mut Shell, agent: &AgentRef, window: &mut Window, cx: &mut Context<Shell>) {
    let tab = Tab::Agent(agent.clone());
    open_tab(shell, tab.clone(), cx);
    state::message_box(shell, &tab, window, cx);
    if let Some(message) = &shell.thread.page(&tab).message {
        message.input.focus_handle(cx).focus(window, cx);
    }
}

/// The conversation of the open task, when its review took its place.
fn show_talk(shell: &mut Shell, cx: &mut Context<Shell>) {
    if let Some(task) = shell.thread.task.clone() {
        agent_review::show_talk(shell, &task, true, cx);
    }
}

/// The review of the open task: its agent has no conversation to open.
fn show_review(shell: &mut Shell, cx: &mut Context<Shell>) {
    open_tab(shell, Tab::Home, cx);
    if let Some(task) = shell.thread.task.clone() {
        agent_review::show_talk(shell, &task, false, cx);
    }
}

/// Opens the first page of the task on what was asked.
pub fn open_description(shell: &mut Shell, cx: &mut Context<Shell>) {
    open_tab(shell, Tab::Home, cx);
    let page = shell.thread.page_mut(&Tab::Home);
    page.show_request = true;
    page.summary_scroll.set_offset(Point::default());
    let top = point(px(0.), px(0.));
    page.request_scroll.set_offset(top);
    // In the band of one column, or under "where it stands": the column with fewer parts stops at
    // its end, which is the request too.
    page.side_scroll
        .scroll_to_top_of_item(home_status::Place::REQUEST);
    show_talk(shell, cx);
    reload(shell);
}

/// `--screen thread-…` (mock): a part of the large task.
pub fn demo(shell: &mut Shell, name: &str, window: &mut Window, cx: &mut Context<Shell>) {
    shell.open_task(
        &TaskId::from(honeypot_client::mock::board::BIG_TASK),
        window,
        cx,
    );
    let agent = |shell: &Shell, part: &str| {
        shell.thread.runs.iter().find_map(|run| {
            let agent = run.agents.iter().find(|a| a.id.ends_with(part))?;
            Some(Tab::Agent(AgentRef {
                execution: run.execution.clone(),
                agent: agent.id.clone(),
            }))
        })
    };
    let document = Tab::Document("audit-performance".into());
    match name {
        "thread-agent" => {
            if let Some(tab) = agent(shell, "lot-6") {
                open_tab(shell, tab, cx);
            }
        }
        // Its conversation: at work, searched, unfolded, its pictures, its map, what is new.
        "thread-agent-working" => {
            if let Some(tab) = agent(shell, "lot-5") {
                open_tab(shell, tab, cx);
            }
        }
        "thread-agent-search"
        | "thread-agent-open"
        | "thread-agent-pictures"
        | "thread-agent-map"
        | "thread-agent-new" => {
            if let Some(tab) = agent(shell, "lot-6") {
                open_tab(shell, tab.clone(), cx);
                agent_demo(shell, &tab, name, window, cx);
            }
        }
        // What the human wants of an agent at work, and Claude signed out.
        "thread-agent-waiting"
        | "thread-agent-sending"
        | "thread-agent-rights"
        | "thread-agent-model"
        | "thread-agent-sign-in" => {
            if let Some(tab) = agent(shell, "lot-5") {
                open_tab(shell, tab.clone(), cx);
                control_demo(shell, &tab, name, window, cx);
            }
        }
        // Three agents and a document side by side.
        "thread-panes" => {
            prefs::set_tasks_folded(true);
            prefs::set_column_folded(true);
            let agents: Vec<Tab> = shell
                .thread
                .runs
                .iter()
                .flat_map(|run| {
                    run.agents.iter().map(|agent| {
                        Tab::Agent(AgentRef {
                            execution: run.execution.clone(),
                            agent: agent.id.clone(),
                        })
                    })
                })
                .take(3)
                .collect();
            shell.thread.change_tabs(|tabs| {
                for tab in std::iter::once(document).chain(agents) {
                    tabs.show(tab);
                }
                for _ in 0..3 {
                    tabs.set_focus(0);
                    tabs.split(0);
                }
            });
            reload(shell);
        }
        "thread-tabs" => {
            for tab in [agent(shell, "lot-6"), Some(document)]
                .into_iter()
                .flatten()
            {
                open_tab(shell, tab, cx);
            }
            open_tab(shell, Tab::Home, cx);
        }
        "thread-new-agent" => {
            if let Some(task) = shell.thread.task.clone() {
                new_agent::open(shell, &task, window, cx);
            }
        }
        "thread-folded" => prefs::set_tasks_folded(true),
        "thread-files" | "thread-files-search" | "thread-file" | "thread-file-whole" => {
            demo_drawer(shell, Drawer::Files);
            for folder in ["", "src", "src/sessions"] {
                shell.thread.explorer_mut().unfold("w-lot-6", folder);
            }
            reload(shell);
            if name == "thread-files-search" {
                files_drawer::look_for(shell, "loader".into(), cx);
            } else if name != "thread-files" {
                let file = Tab::File {
                    place: "w-lot-6".into(),
                    path: "src/sessions/loader.ts".into(),
                };
                open_tab(shell, file.clone(), cx);
                if name == "thread-file-whole" {
                    shell.thread.page_mut(&file).source.show_whole();
                }
            }
        }
        "thread-file-markdown"
        | "thread-file-edit"
        | "thread-file-conflict"
        | "thread-file-leave" => {
            let file = Tab::File {
                place: "w-lot-6".into(),
                path: "docs/perf/audit.md".into(),
            };
            open_tab(shell, file.clone(), cx);
            shell.thread.page_mut(&file).source.show_whole();
            if name != "thread-file-markdown" {
                file_editor::demo_write(shell, &file, window, cx);
            }
            if name == "thread-file-conflict" {
                file_editor::demo_conflict(shell, &file, window, cx);
            }
            if name == "thread-file-leave" {
                file_editor::close_tab(shell, &file, cx);
            }
        }
        "thread-terminal"
        | "thread-terminal-menu"
        | "thread-terminal-close"
        | "thread-terminal-quit" => {
            demo_drawer(shell, Drawer::Files);
            terminal::demo(shell, name, cx);
        }
        name if home_demo::NAMES.contains(&name) => home_demo::open(shell, name, window, cx),
        "thread-git" => demo_drawer(shell, Drawer::Git),
        "thread-git-commit" | "thread-git-push" => {
            demo_drawer(shell, Drawer::Git);
            let step = if name == "thread-git-push" {
                Step::Push
            } else {
                Step::Commit
            };
            git_actions::ask(shell, "w-lot-5", step, window, cx);
        }
        // The steps before the conflict, as a human would do them.
        "thread-git-conflict" => {
            demo_drawer(shell, Drawer::Git);
            let (task, client) = (
                TaskId::from(honeypot_client::mock::board::BIG_TASK),
                shell.store.client.clone(),
            );
            let _ = client.commit_place(&task, "w-lot-5", "Wip");
            let _ = client.push_place(&task, "w-lot-5");
            reload(shell);
            git_actions::ask(shell, "w-lot-5", Step::Merge, window, cx);
            git_actions::run(shell, window, cx);
        }
        "thread-agents-inbox" => prefs::set_agents_inbox(true),
        "thread-description" => open_description(shell, cx),
        "thread-document" => open_tab(shell, document, cx),
        "thread-report" => {
            open_tab(shell, document.clone(), cx);
            let paper = &mut shell.thread.page_mut(&document).paper;
            paper.go_to(document_text::title_place(0));
        }
        "thread-item" => {
            open_tab(shell, document.clone(), cx);
            let read = shell.thread.page(&document).document.as_ref();
            let item = read.and_then(|d| d.items.first()).map(|i| i.id.clone());
            if let Some(item) = item {
                document_items::show(shell, &document, &item, window, cx);
            }
        }
        name if name.starts_with("document") => document_demo::demo(shell, name, window, cx),
        name if name.starts_with("thread-points") || name.starts_with("points-note") => {
            points::demo(shell, name, window, cx);
        }
        _ => {}
    }
}

fn agent_demo(
    shell: &mut Shell,
    tab: &Tab,
    name: &str,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    let entries = |shell: &Shell| {
        let transcript = shell.thread.page(tab).transcript.as_ref();
        transcript.map(|t| t.entries.clone()).unwrap_or_default()
    };
    match name {
        "thread-agent-search" => agent_search::open(shell, tab, window, cx),
        "thread-agent-open" => {
            let opened = &entries(shell);
            let talk = honeypot_view::thread::talk(opened, &[], false);
            let reading = &mut shell.thread.page_mut(tab).reading;
            for turn in &talk.turns {
                reading.toggle(Fold::Turn(turn.seq));
                for step in &turn.steps {
                    reading.toggle(Fold::Tools(step.seq()));
                }
                turn.tools().for_each(|l| reading.toggle(Fold::Line(l.seq)));
            }
        }
        "thread-agent-pictures" => shell.thread.page_mut(tab).reading.only_pictures = true,
        "thread-agent-map" => shell.thread.page_mut(tab).reading.peek.show(),
        _ => {
            let entries = entries(shell);
            let middle = entries.get(entries.len() / 2).map(|e| e.seq);
            shell.thread.page_mut(tab).reading.demo_since(middle);
        }
    }
}

fn control_demo(
    shell: &mut Shell,
    tab: &Tab,
    name: &str,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    let (Tab::Agent(agent), Some(task)) = (tab, shell.thread.task.clone()) else {
        return;
    };
    let client = shell.store.at(&task).client.clone();
    match name {
        "thread-agent-waiting" => {
            for text in [
                "Ajoute aussi un test pour la page des intervenants.",
                "Quand c'est fini, fais un résumé en trois lignes.",
            ] {
                let message = OutgoingMessage {
                    text: text.into(),
                    images: Vec::new(),
                    hold: true,
                    id: None,
                };
                let _ = client.write_to_task(&task, message, Some(agent.clone()));
            }
        }
        "thread-agent-sending" => {
            state::message_box(shell, tab, window, cx);
            let to = WriteTo::Task(task, tab.clone());
            conversation::show_going(shell, to, "Ajoute aussi un test pour les intervenants.");
        }
        "thread-agent-sign-in" => {
            let _ = client.start_sign_in("claude");
        }
        _ => {
            state::message_box(shell, tab, window, cx);
            let composer = shell.thread.composer(&task, tab);
            shell.open_menu = composer.map(|composer| {
                let id = composer.input.entity_id();
                if name == "thread-agent-rights" {
                    Menu::Rights(id)
                } else {
                    Menu::Model(id)
                }
            });
        }
    }
    reload(shell);
}

/// Only this section of the column is open.
fn demo_drawer(shell: &mut Shell, drawer: Drawer) {
    prefs::set_column_folded(false);
    drawer.open();
    reload(shell);
}

/// The task to open when none is: the first of the list, whatever words filter it.
pub fn default_task(shell: &Shell) -> Option<TaskId> {
    let board = scoped(shell);
    [
        Group::YourTurn,
        Group::Pinned,
        Group::Moving,
        Group::Waiting,
        Group::Later,
        Group::Finished,
        Group::Snoozed,
        Group::Closed,
    ]
    .into_iter()
    .find_map(|group| board.rows(group).first().map(|row| row.task.id.clone()))
}

/// What the human folded, or what the width of the window calls for.
struct Folds {
    tasks: bool,
    column: bool,
}

/// The list of the tasks is folded into its rail.
fn tasks_folded(window: &Window) -> bool {
    prefs::tasks_folded().unwrap_or(viewport_width(window) < 1300.)
}

pub fn render(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) -> AnyElement {
    shell.thread.summary_visible = false;
    terminal::hold_keyboard(shell, window, cx);
    crate::focus::claim_focus(shell, &shell.thread.focus, window, cx);
    let width = viewport_width(window);
    let folds = Folds {
        tasks: tasks_folded(window),
        column: prefs::column_folded().unwrap_or(width < 1100.),
    };
    let row: Option<Row> = shell
        .cockpit
        .selected
        .as_ref()
        .and_then(|task| scene(shell).row(task));
    let side = |side, folded, narrow| {
        if folded {
            (narrow, false)
        } else {
            (prefs::side_width(side), true)
        }
    };
    // The window of a task has no list.
    let alone = shell.only.is_some();
    let (tasks_width, column_width) = fit(
        width,
        if alone {
            (0., false)
        } else {
            side(Side::Tasks, folds.tasks, task_rail::WIDTH)
        },
        side(Side::Task, folds.column, drawers::STRIP_WIDTH),
    );
    let tasks = (!alone).then(|| {
        if folds.tasks {
            return (Some(task_rail::task_rail(shell, cx)), None);
        }
        let list = task_list::task_list(shell, tasks_width, cx);
        let list = side_edge::with_edge(Side::Tasks, tasks_width, list, cx);
        (None, Some(list))
    });
    let (rail, tasks) = tasks.unwrap_or_default();
    let veils = shell.veils.clone();
    let tasks = veils.unfolding("tasks-unfold", theme::SURFACE_SOFT, tasks);
    let page = div().size_full().flex().key_context("Thread");
    // The unfolded list holds the keyboard itself.
    let page = if folds.tasks || alone {
        page.track_focus(&shell.thread.focus)
    } else {
        page
    };
    let page = page.children(rail).child(tasks);
    let Some(row) = row else {
        return page
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .bg(c(theme::SURFACE))
                    .child(empty_state_icon(
                        AppIcon::NavThread,
                        tr("ui.cockpit.no_task"),
                    )),
            )
            .into_any_element();
    };
    if !folds.column && Drawer::Files.is_open() {
        files_drawer::prepare(shell, window, cx);
    }
    let strip = (folds.column).then(|| drawers::strip(shell, &row, cx));
    let column = (!folds.column).then(|| {
        let points =
            (Drawer::Points.is_open()).then(|| points::page(shell, &row.task.id, column_width, cx));
        let column = drawers::column(shell, &row, column_width, points, cx);
        let column = side_edge::with_edge(Side::Task, column_width, column, cx);
        veils.turning("column-shows", &row.task.id, theme::SURFACE_SOFT, column)
    });
    let column = veils.unfolding("column-unfolds", theme::SURFACE_SOFT, column);
    let room = width - tasks_width - column_width;
    let columns = shell.thread.tabs().columns().len();
    let started = row.task.latest_execution.is_some();
    let summary = honeypot_view::thread::summary_width(
        room,
        columns,
        prefs::side_width(Side::Summary),
        shell.thread.summary_choice,
    )
    .filter(|_| started);
    shell.thread.can_dock =
        honeypot_view::thread::summary_width(room, columns, 520., Some(true)).is_some();
    shell.thread.summary_docked = summary.is_some();
    shell.thread.summary_compact = started
        && summary.is_none()
        && !shell.thread.prefer_talk
        && shell.thread.summary_choice != Some(false);
    let head = head_bar::head_bar(shell, &row, width - tasks_width, cx);
    let dock = summary.map(|width| {
        let panel = home::summary(shell, &row, width, window, cx);
        let panel = side_edge::with_edge(Side::Summary, width, panel, cx);
        veils.turning("summary-shows", &row.task.id, theme::SURFACE_SOFT, panel)
    });
    let room = room - summary.unwrap_or_default();
    let under = div()
        .flex()
        .flex_1()
        .min_h_0()
        .children(dock)
        .children(strip)
        .child(column)
        .child(panes::panes(shell, &row, room, window, cx));
    let task = div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w_0()
        .h_full()
        .child(head)
        .child(under);
    panes::on_keys(page, cx).child(task).into_any_element()
}
