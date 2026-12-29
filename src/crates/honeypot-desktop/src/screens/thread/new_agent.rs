//! The tab of one more agent: an empty conversation. The human says who answers and writes; their
//! first message starts the agent, and its conversation takes the place of this tab.

use gpui_kit::*;
use honeypot_client::beside::{first_agent, with_pictures};
use honeypot_client::{LaunchOptions, OutgoingMessage};
use honeypot_core::{ProjectId, TaskId};

use super::state::message_box;
use super::{open_tab, reload};
use crate::app::Shell;
use crate::prefs;
use crate::screens::conversation::{self, WriteTo};
use crate::screens::cut_notice;
use crate::screens::engine_fields::ModelPlace;
use crate::screens::launch::LaunchDialog;
use crate::screens::launch_engine::{self, Fields};
use crate::screens::pickers::{self, Place};
use honeypot_ui::components::*;
use honeypot_ui::i18n::tr;
use honeypot_ui::theme;
use honeypot_view::board::Row;
use honeypot_view::tabs::Tab;

const WIDTH: f32 = 760.;

/// What the human chose for the agent.
#[derive(Default)]
pub(super) struct NewAgent {
    /// `agent:<name>`.
    who: Option<String>,
    engine: Option<Fields>,
}

/// Opens the tab, the keyboard in the message.
pub(super) fn open(shell: &mut Shell, task: &TaskId, window: &mut Window, cx: &mut Context<Shell>) {
    // An agent works in a project: without one, the launch asks for it.
    if projects(shell, task).is_empty() {
        shell.launch = Some(LaunchDialog::for_agent(task, &shell.store));
        return cx.notify();
    }
    open_tab(shell, Tab::NewAgent, cx);
    message_box(shell, &Tab::NewAgent, window, cx);
    if let Some(message) = &shell.thread.page(&Tab::NewAgent).message {
        message.input.focus_handle(cx).focus(window, cx);
    }
}

fn projects(shell: &Shell, task: &TaskId) -> Vec<ProjectId> {
    let links = shell.store.board_task(task).map(|task| task.links());
    links.unwrap_or_default().scope(&shell.store.at(task).tree)
}

fn choice(shell: &mut Shell) -> &mut NewAgent {
    &mut shell.thread.page_mut(&Tab::NewAgent).new_agent
}

/// The agent picked, else the last one launched, else the first.
fn who(shell: &Shell, projects: &[ProjectId]) -> Option<String> {
    let (agents, _) = pickers::launchers(Place::NewAgent.side(shell), projects.first());
    let picked = shell.thread.page(&Tab::NewAgent).new_agent.who.as_deref();
    let last = prefs::last_recipe();
    pickers::default_launcher(&(agents, Vec::new()), picked, last.as_deref())
}

fn access(shell: &mut Shell) -> Option<&mut Option<Fields>> {
    Some(&mut choice(shell).engine)
}

pub(super) fn render(
    shell: &mut Shell,
    row: &Row,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> AnyElement {
    let projects = projects(shell, &row.task.id);
    let who = who(shell, &projects);
    launch_engine::sync(
        shell,
        Place::NewAgent,
        &projects,
        who.as_deref(),
        access,
        window,
        cx,
    );
    let to = message_box(shell, &Tab::NewAgent, window, cx);
    let picker = pickers::launcher_picker(
        shell,
        Place::NewAgent,
        &projects,
        who.as_deref(),
        |shell, id, _, _| choice(shell).who = Some(id),
        cx,
    );
    let page = shell.thread.page(&Tab::NewAgent);
    let nobody = who.is_none();
    let fields =
        page.new_agent.engine.as_ref().map(|fields| {
            launch_engine::render(shell, Some(fields), ModelPlace::NewAgent, access, cx)
        });
    let write = to.zip(page.message.as_ref()).map(|(to, message)| {
        let kept = cut_notice::kept(shell).or_else(|| nobody.then(|| tr("ui.pick.empty")));
        let extras = conversation::Extras {
            kept,
            ..Default::default()
        };
        conversation::write_box(message, "new-agent-message", &to, extras, cx)
    });
    let column = || div().w_full().max_w(px(WIDTH)).mx_auto().px_6();
    div()
        .flex()
        .flex_col()
        .size_full()
        .child(
            div()
                .id("new-agent-page")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .track_scroll(&page.scroll)
                .child(
                    column()
                        .py_6()
                        .flex()
                        .flex_col()
                        .gap_4()
                        .child(
                            div()
                                .text_size(theme::text_title())
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(tr("ui.thread.new_agent.title")),
                        )
                        .child(muted(tr("ui.thread.new_agent.hint")))
                        .child(div().flex().child(picker))
                        .children(fields),
                ),
        )
        .child(column().flex_none().pt_2().pb_5().children(write))
        .into_any_element()
}

/// The first message: starts the agent with it.
pub(super) fn start(
    shell: &mut Shell,
    task: &TaskId,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    let projects = projects(shell, task);
    let (Some(who), Some(project)) = (who(shell, &projects), projects.first().cloned()) else {
        return;
    };
    let page = shell.thread.page(&Tab::NewAgent);
    let Some(message) = page.message.as_ref().and_then(|m| m.message(cx)) else {
        return;
    };
    let engine = page.new_agent.engine.as_ref().and_then(|e| e.choice(cx));
    let machine = shell.machine_of(task);
    let (of, open) = (task.clone(), task.clone());
    conversation::deliver_then(
        shell,
        WriteTo::Task(task.clone(), Tab::NewAgent),
        machine,
        message,
        window,
        cx,
        move |client, OutgoingMessage { text, images, .. }| {
            let words = with_pictures(&text, images, |name, kind, bytes| {
                client.upload_task_attachment(&project, &of, name, kind, bytes)
            })?;
            let options = LaunchOptions {
                orchestration: who,
                engine,
                chat: Some(words),
                ..Default::default()
            };
            let run = client.start_execution(&of, options)?;
            Ok(first_agent(&run, || client.task_agents(&of)))
        },
        move |shell, agent, window, cx| {
            let tab = agent.clone().map(Tab::Agent);
            shell.thread.started(&open, agent);
            reload(shell);
            // They go on writing where they were.
            let shown = tab.filter(|tab| {
                shell.thread.task.as_ref() == Some(&open) && shell.thread.tabs().active() == tab
            });
            if let Some(tab) = shown {
                message_box(shell, &tab, window, cx);
                if let Some(message) = &shell.thread.page(&tab).message {
                    message.input.focus_handle(cx).focus(window, cx);
                }
            }
            cx.notify();
        },
    );
}
