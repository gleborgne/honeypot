//! What the human does with a conversation besides writing to it, for an agent of a task and for a
//! chat alike: its model and its effort, the turn that runs, a message that still waits.

use axum::http::StatusCode;
use honeypot_client::{ClientError, ConversationRef, ConversationState};
use honeypot_core::{AgentRef, ChatId, SettingsChange, TaskId};
use honeypot_i18n::tr;
use honeypot_view::own_commands::{OwnCommand, Reach, Value, chat_harness, harness_alone, values};
use honeypot_view::thread::{find_agent, session};

use crate::caller::Pc;
use crate::dto::{EngineBody, EngineChoice, EngineView, SessionView};
use crate::refusal::{Answer, Refusal};

/// It is shown on one line.
const NAME_CHARS: usize = 80;

/// The conversation a call is about.
pub(crate) enum Talk {
    Agent(TaskId, AgentRef),
    Chat(ChatId),
}

impl Talk {
    /// A phone names no agent of its own: only those of the task.
    fn known(&self, pc: &Pc<'_>) -> Answer<ConversationRef> {
        Ok(match self {
            Self::Agent(task, agent) => {
                find_agent(&pc.task_agents(task)?, agent).ok_or_else(Refusal::not_found)?;
                ConversationRef::Agent(agent.clone())
            }
            Self::Chat(chat) => ConversationRef::Chat(chat.clone()),
        })
    }

    fn reach(&self, pc: &Pc<'_>) -> Answer<Reach> {
        let (harness, state) = match self {
            Self::Agent(task, agent) => {
                let runs = pc.task_agents(task)?;
                let known = find_agent(&runs, agent).ok_or_else(Refusal::not_found)?;
                let harness = harness_alone(known.harness.as_deref().unwrap_or_default());
                let read = pc.transcript(&agent.execution, &agent.agent)?;
                (harness.to_owned(), read.conversation)
            }
            Self::Chat(chat) => {
                let chat = pc.chat(chat)?;
                (chat_harness(&chat.summary).to_owned(), chat.conversation)
            }
        };
        Ok(Reach {
            harness: harness.trim().to_lowercase(),
            state,
            adjustable: true,
            free_chat: matches!(self, Self::Chat(_)),
        })
    }
}

pub(super) fn session_view(state: &ConversationState, busy: bool) -> SessionView {
    let model = state.model.as_deref().filter(|model| !model.is_empty());
    SessionView {
        model: model.map_or_else(|| tr("ui.talk.model.default"), session::model_name),
        effort: state.effort.as_deref().map(session::effort_name),
        rights: (state.controls.access_mode).then(|| session::mode_name(session::mode_of(state))),
        can_change_model: state.controls.model,
        can_change_effort: state.controls.effort,
        can_stop: state.controls.stop_turn && busy,
    }
}

struct Offered {
    models: Vec<Value>,
    efforts: Vec<Value>,
    listed: bool,
}

fn offered(pc: &Pc<'_>, talk: &Talk) -> Answer<Offered> {
    let reach = talk.reach(pc)?;
    let models = match reach.can(OwnCommand::Model) || reach.can(OwnCommand::Effort) {
        true => match pc.harness_models(&reach.harness) {
            Ok(models) => Some(models),
            Err(error @ (ClientError::Unavailable(_) | ClientError::Unauthorized)) => {
                return Err(error.into());
            }
            // Not installed, or it does not say: what is in use stays.
            Err(_) => None,
        },
        false => None,
    };
    let of = |command| match reach.can(command) {
        true => values(command, &reach, models.as_ref(), ""),
        false => Vec::new(),
    };
    Ok(Offered {
        models: of(OwnCommand::Model),
        efforts: of(OwnCommand::Effort),
        listed: models.is_some() || !reach.can(OwnCommand::Model),
    })
}

pub(crate) fn engine(pc: &Pc<'_>, talk: &Talk) -> Answer<EngineView> {
    let offered = offered(pc, talk)?;
    let shown = |values: Vec<Value>| {
        let choices = values.into_iter().map(|value| EngineChoice {
            id: value.id,
            name: value.name,
            on: value.on,
        });
        choices.collect()
    };
    Ok(EngineView {
        models: shown(offered.models),
        efforts: shown(offered.efforts),
        note: (!offered.listed).then(|| tr("mobile_gateway.engine.no_list")),
    })
}

/// Only what [`engine`] offers now.
pub(crate) fn set_engine(pc: &Pc<'_>, talk: &Talk, body: &EngineBody) -> Answer<()> {
    if body.model.is_none() && body.effort.is_none() {
        return Err(Refusal::bad_request());
    }
    let conversation = talk.known(pc)?;
    let offered = offered(pc, talk)?;
    let is_in = |values: &[Value], wanted: &Option<String>| match wanted {
        Some(wanted) => values.iter().any(|value| value.id == *wanted),
        None => true,
    };
    if !is_in(&offered.models, &body.model) || !is_in(&offered.efforts, &body.effort) {
        return Err(Refusal::conflict("state_changed"));
    }
    let change = SettingsChange {
        mode: None,
        model: body.model.clone(),
        effort: body.effort.clone(),
    };
    pc.change_settings(&conversation, &change)?;
    Ok(())
}

pub(crate) fn rename(pc: &Pc<'_>, id: &TaskId, agent: &AgentRef, name: &str) -> Answer<()> {
    find_agent(&pc.task_agents(id)?, agent).ok_or_else(Refusal::not_found)?;
    let name = words(name)?;
    if name.chars().count() > NAME_CHARS {
        return Err(Refusal::bad_request());
    }
    pc.rename_agent(agent, name)?;
    Ok(())
}

/// Stops the running turn of an agent, which keeps what it knows.
pub(crate) fn stop(pc: &Pc<'_>, id: &TaskId, agent: &AgentRef) -> Answer<()> {
    let conversation = Talk::Agent(id.clone(), agent.clone()).known(pc)?;
    match pc.stop_turn(&conversation) {
        // Over already: what was asked is done.
        Err(ClientError::Api { code, .. }) if code == "no_turn" => Ok(()),
        other => Ok(other?),
    }
}

fn words(text: &str) -> Answer<&str> {
    let text = text.trim();
    match text.is_empty() {
        true => Err(Refusal::new(StatusCode::BAD_REQUEST, "words_needed")),
        false => Ok(text),
    }
}

pub(crate) fn edit(pc: &Pc<'_>, talk: &Talk, message: &str, text: &str) -> Answer<()> {
    let text = words(text)?;
    pc.edit_message(&talk.known(pc)?, message, text)?;
    Ok(())
}

pub(crate) fn remove(pc: &Pc<'_>, talk: &Talk, message: &str) -> Answer<()> {
    pc.remove_message(&talk.known(pc)?, message)?;
    Ok(())
}

pub(crate) fn send_now(pc: &Pc<'_>, talk: &Talk, message: &str) -> Answer<()> {
    pc.send_message_now(&talk.known(pc)?, message)?;
    Ok(())
}
