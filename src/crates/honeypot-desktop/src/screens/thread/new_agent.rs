//! The tab of one more agent: an empty conversation. The human says who answers and writes; their
//! first message starts the agent, and its conversation takes the place of this tab.

use gpui_kit::*;
use honeypot_client::beside::with_pictures;
use honeypot_client::{LaunchOptions, OutgoingMessage};
use honeypot_core::{ExecutionId, ProjectId, TaskId};

use super::open_tab;
use super::state::message_box;
use crate::app::Shell;
use crate::prefs;
use crate::screens::conversation::{self, WriteTo};
use crate::screens::cut_notice;
use crate::screens::engine_picker::{Look, Pick};
use crate::screens::launch::LaunchDialog;
use crate::screens::launch_engine::{self, Fields};
use crate::screens::pickers::{self, Menu, Place};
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
    /// Applied once the agent profile has been loaded.
    initial_model: Option<Pick>,
    // Keep the first message visible until the matching conversation arrives.
    pending: Option<(ExecutionId, String)>,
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

/// Leave the choice of agent and the final wording to the human.
pub(in crate::screens) fn investigate(
    shell: &mut Shell,
    task: &TaskId,
    prompt: String,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    shell.open_task(task, window, cx);
    if projects(shell, task).is_empty() {
        let mut dialog = LaunchDialog::for_agent(task, &shell.store);
        dialog.options.chat = Some(prompt);
        shell.launch = Some(dialog);
        return cx.notify();
    }
    open(shell, task, window, cx);
    if let Some(message) = &shell.thread.page(&Tab::NewAgent).message {
        let draft = message.input.read(cx).value().to_string();
        if !message.is_sending() && !draft.contains(&prompt) {
            let text = if draft.is_empty() {
                prompt
            } else {
                format!("{draft}\n\n{prompt}")
            };
            message
                .input
                .update(cx, |input, cx| input.set_value(text, window, cx));
        }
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

/// A different harness needs its own session. Keep the original conversation and its draft.
pub(super) fn with_model(
    shell: &mut Shell,
    pick: Pick,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    let Some(task) = shell.thread.task.clone() else {
        return;
    };
    open(shell, &task, window, cx);
    if let Some(dialog) = &mut shell.launch {
        dialog.initial_model = Some(pick);
    } else {
        choice(shell).initial_model = Some(pick);
    }
}

pub(super) fn render(
    shell: &mut Shell,
    row: &Row,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> AnyElement {
    let page = shell.thread.page(&Tab::NewAgent);
    let sending = page.message.as_ref().is_some_and(|m| m.is_sending());
    if sending || page.new_agent.pending.is_some() {
        let pending = page.new_agent.pending.as_ref();
        let status = if pending.is_some() {
            "ui.thread.new_agent.waiting"
        } else {
            "ui.prepare.starting"
        };
        let text = pending
            .map(|(_, text)| text.clone())
            .or_else(|| page.message.as_ref()?.sending_text());
        return div()
            .size_full()
            .flex()
            .flex_col()
            .justify_center()
            .child(
                div()
                    .w_full()
                    .max_w(px(WIDTH))
                    .mx_auto()
                    .px_6()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .children(text.map(|text| card().p_4().line_clamp(5).child(text)))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(spinner("starting-agent"))
                            .child(muted(tr(status))),
                    ),
            )
            .into_any_element();
    }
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
    let agent = choice(shell);
    if let Some(fields) = &mut agent.engine
        && let Some(pick) = agent.initial_model.take()
    {
        fields.pick(pick, window, cx);
    }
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
    let write = to.zip(page.message.as_ref()).map(|(to, message)| {
        let mut extras = conversation::Extras {
            kept: cut_notice::kept(shell).or_else(|| nobody.then(|| tr("ui.pick.empty"))),
            ..Default::default()
        };
        // At the same places as in the conversation of an agent. A folded box keeps the first.
        if let Some(fields) = &page.new_agent.engine {
            let field = message.input.entity_id();
            let (rights, model) = (Menu::Rights(field), Menu::Model(field));
            let safety = launch_engine::safety(shell, fields, rights, Look::Flat, access, cx);
            extras.left.push(safety.into_any_element());
            if !message.folded() {
                let engine = launch_engine::engine(shell, fields, model, Look::Flat, access, cx);
                extras.right.push(engine.into_any_element());
            }
        }
        conversation::write_box(message, "new-agent-message", &to, extras, cx)
    });
    div()
        .id("new-agent-page")
        .size_full()
        .overflow_y_scroll()
        .track_scroll(&page.scroll)
        .child(
            div()
                .flex()
                .flex_col()
                .min_h_full()
                .justify_center()
                .w_full()
                .max_w(px(WIDTH))
                .mx_auto()
                .p_6()
                .gap_3()
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .child(
                            div()
                                .text_size(theme::text_title())
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(tr("ui.thread.new_agent.title")),
                        )
                        .child(picker),
                )
                .child(muted(tr("ui.thread.new_agent.hint")))
                .children(write),
        )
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
    let Some(composer) = page.message.as_ref() else {
        return;
    };
    let Some(message) = composer.message(cx) else {
        return;
    };
    if page.new_agent.pending.is_some() {
        return;
    }
    let input = composer.input.entity_id();
    let preview = message.text.clone();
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
            client.start_execution(&of, options)
        },
        move |shell, run, _, cx| {
            // The tab may have been closed and another one opened during the upload.
            if let Some(page) = shell.thread.page_of(&open, &Tab::NewAgent)
                && page
                    .message
                    .as_ref()
                    .is_some_and(|m| m.input.entity_id() == input)
            {
                page.new_agent.pending = Some((run, preview));
            }
            cx.notify();
        },
    );
}

/// Use the ordinary live refresh. Polling a cached list in the launch job delays
/// the refresh itself and can close the tab before an agent appears.
pub(super) fn arrived(state: &mut super::state::ThreadState) {
    let Some((id, _)) = &state.page(&Tab::NewAgent).new_agent.pending else {
        return;
    };
    let Some(run) = state.runs.iter().find(|r| r.execution == *id) else {
        return;
    };
    if let Some(agent) = run.agents.first() {
        let tab = Tab::Agent(honeypot_core::AgentRef {
            execution: id.clone(),
            agent: agent.id.clone(),
        });
        let focus = state.tabs().active() == &Tab::NewAgent;
        state.change_tabs(|tabs| tabs.replace(&Tab::NewAgent, tab.clone()));
        state.page_mut(&tab).focus_on_arrival = focus;
    } else if !run.live {
        state.change_tabs(|tabs| tabs.close(&Tab::NewAgent));
    }
}
