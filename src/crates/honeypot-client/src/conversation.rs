//! What the human does with a conversation besides writing to it: stop the turn, change or take
//! back a message that waits, set the session up.
//!
//! An agent of an execution and a free chat take the same calls: [`ConversationRef`] says which
//! one. [`ConversationClient`] is a supertrait of [`super::ServiceClient`]; the HTTP and cached
//! implementations live here, the demo one in `mock/conversation_calls.rs`.

use honeypot_api::changes::{Change, Topic};
use honeypot_core::{
    AgentRef, ChatId, ContextUse, SessionControls, SessionSettings, SettingsChange, SlashCommand,
};
use reqwest::Method;
use serde_json::{Value as Json, json};

use super::cache::CachedClient;
use super::http::{HttpClient, segment};
use super::{ClientError, ClientResult};

/// A conversation with an agent.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum ConversationRef {
    /// An agent of an execution.
    Agent(AgentRef),
    /// A free chat.
    Chat(ChatId),
}

/// What is known of a conversation, whether its session runs or not.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ConversationState {
    /// What its harness lets the human do: what is false is to be hidden.
    pub controls: SessionControls,
    /// What the human chose for it, over the agent definition.
    pub settings: SessionSettings,
    /// The rules of the agent already let it do everything without asking.
    pub full_access: bool,
    /// The model of the next turn; `None`: the default of the harness, or not known.
    pub model: Option<String>,
    /// The effort of the next turn; `None`: the default of the harness, or not known.
    pub effort: Option<String>,
    /// What its context held last; a `None` field is not known.
    pub context: ContextUse,
    /// The account it works under (`claude/work`); `None`: not known.
    pub quota: Option<String>,
    /// What the human may answer to its last turn, as its harness guesses it.
    pub suggestion: Option<String>,
}

/// The commands on a conversation. A race is normal: the agent may read a message while the
/// human edits it, and the service then answers `message_delivered`. Defaults answer "not found"
/// (clients that do not know them).
pub trait ConversationClient {
    /// Stops the running turn; the conversation and the waiting messages stay. `no_turn` when
    /// nothing runs.
    fn stop_turn(&self, conversation: &ConversationRef) -> ClientResult<()> {
        let _ = conversation;
        Err(ClientError::NotFound("turn".into()))
    }
    /// Gives a waiting message another text.
    fn edit_message(
        &self,
        conversation: &ConversationRef,
        message: &str,
        text: &str,
    ) -> ClientResult<()> {
        let _ = (conversation, text);
        Err(ClientError::NotFound(message.into()))
    }
    /// Takes back a waiting message.
    fn remove_message(&self, conversation: &ConversationRef, message: &str) -> ClientResult<()> {
        let _ = conversation;
        Err(ClientError::NotFound(message.into()))
    }
    /// Stops the running turn and delivers this waiting message at once; the others still wait.
    fn send_message_now(&self, conversation: &ConversationRef, message: &str) -> ClientResult<()> {
        let _ = conversation;
        Err(ClientError::NotFound(message.into()))
    }
    /// Changes the access mode, the model or the effort; an absent field stays as it is. Answers
    /// all the settings the human chose.
    fn change_settings(
        &self,
        conversation: &ConversationRef,
        change: &SettingsChange,
    ) -> ClientResult<SessionSettings> {
        let _ = (conversation, change);
        Err(ClientError::NotFound("settings".into()))
    }
    /// Gives an agent of an execution another name, whether it works or not.
    fn rename_agent(&self, agent: &AgentRef, name: &str) -> ClientResult<()> {
        let _ = name;
        Err(ClientError::NotFound(agent.agent.clone()))
    }
    /// What its harness offers after a `/`. Takes a few seconds: the harness is started for it.
    fn commands(&self, conversation: &ConversationRef) -> ClientResult<Vec<SlashCommand>> {
        let _ = conversation;
        Err(ClientError::NotFound("commands".into()))
    }
}

// ---------------------------------------------------------------- HTTP

fn conversation_path(conversation: &ConversationRef) -> String {
    match conversation {
        ConversationRef::Agent(AgentRef { execution, agent }) => format!(
            "/executions/{}/sessions/{}",
            segment(execution.as_str()),
            segment(agent)
        ),
        ConversationRef::Chat(chat) => format!("/chats/{}", segment(chat.as_str())),
    }
}

impl HttpClient {
    fn converse(
        &self,
        method: Method,
        conversation: &ConversationRef,
        what: &str,
        body: Option<&Json>,
    ) -> ClientResult<String> {
        self.send(
            method,
            &format!("{}/{what}", conversation_path(conversation)),
            body,
        )
    }
}

impl ConversationClient for HttpClient {
    fn stop_turn(&self, conversation: &ConversationRef) -> ClientResult<()> {
        self.converse(Method::POST, conversation, "turn/stop", Some(&json!({})))?;
        Ok(())
    }

    fn edit_message(
        &self,
        conversation: &ConversationRef,
        message: &str,
        text: &str,
    ) -> ClientResult<()> {
        self.converse(
            Method::PATCH,
            conversation,
            &format!("messages/{}", segment(message)),
            Some(&json!({ "text": text })),
        )?;
        Ok(())
    }

    fn remove_message(&self, conversation: &ConversationRef, message: &str) -> ClientResult<()> {
        self.converse(
            Method::DELETE,
            conversation,
            &format!("messages/{}", segment(message)),
            None,
        )?;
        Ok(())
    }

    fn send_message_now(&self, conversation: &ConversationRef, message: &str) -> ClientResult<()> {
        self.converse(
            Method::POST,
            conversation,
            &format!("messages/{}/now", segment(message)),
            Some(&json!({})),
        )?;
        Ok(())
    }

    fn change_settings(
        &self,
        conversation: &ConversationRef,
        change: &SettingsChange,
    ) -> ClientResult<SessionSettings> {
        let text = self.converse(
            Method::PATCH,
            conversation,
            "settings",
            Some(&json!(change)),
        )?;
        serde_json::from_str(&text).map_err(|e| ClientError::BadResponse(e.to_string()))
    }

    fn rename_agent(&self, agent: &AgentRef, name: &str) -> ClientResult<()> {
        self.converse(
            Method::PUT,
            &ConversationRef::Agent(agent.clone()),
            "name",
            Some(&json!({ "name": name })),
        )?;
        Ok(())
    }

    fn commands(&self, conversation: &ConversationRef) -> ClientResult<Vec<SlashCommand>> {
        let text = self.converse(Method::GET, conversation, "commands", None)?;
        serde_json::from_str(&text).map_err(|e| ClientError::BadResponse(e.to_string()))
    }
}

// ---------------------------------------------------------------- cache

impl CachedClient {
    /// The message left before the command arrived, or the turn ended: what the screen shows is
    /// out of date, so it is read again like after a write.
    pub(crate) fn commanded<T>(
        &self,
        conversation: &ConversationRef,
        result: ClientResult<T>,
    ) -> ClientResult<T> {
        let change = match conversation {
            ConversationRef::Agent(agent) => Change {
                execution: Some(agent.execution.clone()),
                ..Change::of(&[Topic::Talk, Topic::Work])
            },
            ConversationRef::Chat(_) => Change::of(&[Topic::Chats]),
        };
        if matches!(&result, Err(ClientError::Api { code, .. })
            if matches!(code.as_str(), "message_delivered" | "no_turn" | "agent_not_running"))
        {
            let _ = self.wrote_in(change.clone(), Ok(()));
        }
        self.wrote_in(change, result)
    }
}

impl ConversationClient for CachedClient {
    fn stop_turn(&self, conversation: &ConversationRef) -> ClientResult<()> {
        self.commanded(conversation, self.inner().stop_turn(conversation))
    }

    fn edit_message(
        &self,
        conversation: &ConversationRef,
        message: &str,
        text: &str,
    ) -> ClientResult<()> {
        self.commanded(
            conversation,
            self.inner().edit_message(conversation, message, text),
        )
    }

    fn remove_message(&self, conversation: &ConversationRef, message: &str) -> ClientResult<()> {
        self.commanded(
            conversation,
            self.inner().remove_message(conversation, message),
        )
    }

    fn send_message_now(&self, conversation: &ConversationRef, message: &str) -> ClientResult<()> {
        self.commanded(
            conversation,
            self.inner().send_message_now(conversation, message),
        )
    }

    fn change_settings(
        &self,
        conversation: &ConversationRef,
        change: &SettingsChange,
    ) -> ClientResult<SessionSettings> {
        self.commanded(
            conversation,
            self.inner().change_settings(conversation, change),
        )
    }

    fn rename_agent(&self, agent: &AgentRef, name: &str) -> ClientResult<()> {
        self.commanded(
            &ConversationRef::Agent(agent.clone()),
            self.inner().rename_agent(agent, name),
        )
    }

    fn commands(&self, conversation: &ConversationRef) -> ClientResult<Vec<SlashCommand>> {
        self.inner().commands(conversation)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use honeypot_core::ExecutionId;

    #[test]
    fn agents_and_chats_have_their_own_address() {
        let agent = ConversationRef::Agent(AgentRef {
            execution: ExecutionId::from("e1"),
            agent: "dev 1".into(),
        });
        assert_eq!(conversation_path(&agent), "/executions/e1/sessions/dev%201");
        let chat = ConversationRef::Chat(ChatId::from("c1"));
        assert_eq!(conversation_path(&chat), "/chats/c1");
    }
}
