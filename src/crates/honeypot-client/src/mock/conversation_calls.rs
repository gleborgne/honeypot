//! The commands on the demo's conversations, and its sign-in.

use std::collections::HashMap;

use honeypot_core::{
    AgentRef, ContextUse, SessionControls, SessionSettings, SettingsChange, SlashCommand,
};

use super::sample::{converse, say};
use super::{MockClient, State};
use crate::*;

/// What the human did with the conversations of the demo.
#[derive(Default)]
pub(super) struct Demo {
    settings: HashMap<String, SessionSettings>,
    /// Agents whose turn the human stopped.
    stopped: Vec<String>,
    sign_in: SignInFlow,
}

impl Demo {
    pub(super) fn is_stopped(&self, agent: &str) -> bool {
        self.stopped.iter().any(|a| a == agent)
    }

    /// The agent has something to do again.
    pub(super) fn woken(&mut self, agent: &str) {
        self.stopped.retain(|a| a != agent);
    }

    pub(super) fn state_of(
        &self,
        agent: &str,
        harness: &str,
        model: Option<&str>,
    ) -> ConversationState {
        let settings = self.settings.get(agent).cloned().unwrap_or_default();
        conversation(harness, model, settings)
    }
}

/// A conversation of the demo: Claude Code lets the human do everything, Codex a little less.
pub(super) fn conversation(
    harness: &str,
    model: Option<&str>,
    settings: SessionSettings,
) -> ConversationState {
    let claude = harness == "claude";
    ConversationState {
        controls: match harness {
            "claude" => SessionControls::ALL,
            "codex" => SessionControls {
                access_mode: false,
                context_use: false,
                ..SessionControls::ALL
            },
            _ => SessionControls::default(),
        },
        model: settings.model.clone().or_else(|| model.map(str::to_owned)),
        effort: settings.effort.clone(),
        settings,
        full_access: false,
        context: if claude {
            ContextUse {
                tokens: Some(84_000),
                window: Some(200_000),
            }
        } else {
            ContextUse::default()
        },
    }
}

fn refused(code: &str) -> ClientError {
    ClientError::Api {
        code: code.into(),
        message: code.replace('_', " "),
    }
}

/// Where a waiting message is.
fn waiting(entries: &[TranscriptEntry], message: &str) -> ClientResult<usize> {
    let found = entries
        .iter()
        .position(|e| matches!(&e.item, TranscriptItem::HumanMessage { id, .. } if id == message));
    let at = found.ok_or_else(|| ClientError::NotFound(message.to_owned()))?;
    match &entries[at].item {
        TranscriptItem::HumanMessage {
            delivered: false, ..
        } => Ok(at),
        _ => Err(refused("message_delivered")),
    }
}

impl State {
    fn talk(&mut self, conversation: &ConversationRef) -> ClientResult<&mut Vec<TranscriptEntry>> {
        match conversation {
            ConversationRef::Agent(AgentRef { agent, .. }) => {
                let chats = &mut self.agent_chats;
                let at = chats.iter().position(|(id, _)| id == agent);
                // An agent which said nothing yet has no sample.
                let at = at.unwrap_or_else(|| {
                    chats.push((agent.clone(), Vec::new()));
                    chats.len() - 1
                });
                Ok(&mut chats[at].1)
            }
            ConversationRef::Chat(_) => Ok(&mut self.chat_mut(conversation)?.entries),
        }
    }

    fn chat_mut(&mut self, conversation: &ConversationRef) -> ClientResult<&mut ChatDetail> {
        let ConversationRef::Chat(chat) = conversation else {
            return Err(ClientError::NotFound("chat".into()));
        };
        self.chats
            .iter_mut()
            .find(|c| &c.summary.id == chat)
            .ok_or_else(|| ClientError::NotFound(chat.to_string()))
    }

    /// Ends the running turn, if any.
    fn end_turn(&mut self, conversation: &ConversationRef, busy: bool) -> ClientResult<()> {
        if !busy {
            return Ok(());
        }
        match conversation {
            ConversationRef::Agent(AgentRef { agent, .. }) => {
                self.conversations.stopped.push(agent.clone());
            }
            ConversationRef::Chat(_) => {
                let chat = self.chat_mut(conversation)?;
                chat.writing = None;
                if let Some(live) = &mut chat.live {
                    live.busy = false;
                }
            }
        }
        say(self.talk(conversation)?, TranscriptItem::TurnStopped);
        Ok(())
    }
}

impl MockClient {
    fn is_busy(&self, conversation: &ConversationRef) -> ClientResult<bool> {
        let live = match conversation {
            ConversationRef::Agent(AgentRef { execution, agent }) => {
                self.sessions(execution)?
                    .into_iter()
                    .find(|s| &s.agent == agent)
                    .ok_or_else(|| ClientError::NotFound(agent.clone()))?
                    .live
            }
            ConversationRef::Chat(chat) => self.chat(chat)?.live,
        };
        Ok(live.is_some_and(|l| l.busy))
    }

    /// Keeps a message for the end of the turn when the human asked for it. False: nothing runs,
    /// it is to be read now.
    pub(super) fn hold(
        &self,
        conversation: &ConversationRef,
        message: &OutgoingMessage,
    ) -> ClientResult<bool> {
        if !message.hold || !self.is_busy(conversation)? {
            return Ok(false);
        }
        let mut s = self.lock();
        let entries = s.talk(conversation)?;
        let start = entries.len();
        converse(entries, message, "");
        entries.truncate(start + 1);
        if let Some(TranscriptItem::HumanMessage {
            delivery,
            delivered,
            ..
        }) = entries.last_mut().map(|e| &mut e.item)
        {
            *delivery = MessageDelivery::NextTurn;
            *delivered = false;
        }
        s.changed();
        Ok(true)
    }
}

impl ConversationClient for MockClient {
    fn commands(&self, _: &ConversationRef) -> ClientResult<Vec<SlashCommand>> {
        let command = |name: &str, description: &str, hint: Option<&str>| SlashCommand {
            name: name.into(),
            description: description.into(),
            hint: hint.map(str::to_owned),
        };
        Ok(vec![
            command(
                "compact",
                "Free up context by summarizing the conversation so far",
                None,
            ),
            command("context", "Show current context usage", None),
            command(
                "init",
                "Initialize a new CLAUDE.md file with codebase documentation",
                None,
            ),
            command("review", "Review a pull request", Some("<pr number>")),
            command(
                "security-review",
                "Review the pending changes for security issues",
                None,
            ),
            command(
                "simplify",
                "Clean up the changed code: reuse, simplification, efficiency",
                None,
            ),
            command(
                "frontend-design:frontend-design",
                "Guidance for distinctive visual design",
                None,
            ),
            command(
                "release-notes",
                "Écrit les notes de version du projet",
                Some("<version>"),
            ),
        ])
    }

    fn stop_turn(&self, conversation: &ConversationRef) -> ClientResult<()> {
        if !self.is_busy(conversation)? {
            return Err(refused("no_turn"));
        }
        let mut s = self.lock();
        s.end_turn(conversation, true)?;
        s.changed();
        Ok(())
    }

    fn edit_message(
        &self,
        conversation: &ConversationRef,
        message: &str,
        new: &str,
    ) -> ClientResult<()> {
        let mut s = self.lock();
        let entries = s.talk(conversation)?;
        let at = waiting(entries, message)?;
        if let TranscriptItem::HumanMessage { text, .. } = &mut entries[at].item {
            *text = new.to_owned();
        }
        s.changed();
        Ok(())
    }

    fn remove_message(&self, conversation: &ConversationRef, message: &str) -> ClientResult<()> {
        let mut s = self.lock();
        let entries = s.talk(conversation)?;
        let at = waiting(entries, message)?;
        entries.remove(at);
        s.changed();
        Ok(())
    }

    fn send_message_now(&self, conversation: &ConversationRef, message: &str) -> ClientResult<()> {
        let busy = self.is_busy(conversation)?;
        let mut s = self.lock();
        let entries = s.talk(conversation)?;
        let mut entry = entries.remove(waiting(entries, message)?);
        if let TranscriptItem::HumanMessage { delivered, .. } = &mut entry.item {
            *delivered = true;
        }
        s.end_turn(conversation, busy)?;
        let entries = s.talk(conversation)?;
        entries.push(entry);
        say(
            entries,
            TranscriptItem::AgentMessage {
                text: "(réponse simulée de l'agent)".into(),
            },
        );
        say(entries, TranscriptItem::TurnCompleted);
        s.changed();
        Ok(())
    }

    fn change_settings(
        &self,
        conversation: &ConversationRef,
        change: &SettingsChange,
    ) -> ClientResult<SessionSettings> {
        let mut s = self.lock();
        let settings = match conversation {
            ConversationRef::Agent(AgentRef { agent, .. }) => {
                let kept = s.conversations.settings.entry(agent.clone()).or_default();
                *kept = kept.with(change);
                kept.clone()
            }
            ConversationRef::Chat(_) => {
                let chat = s.chat_mut(conversation)?;
                if let Some(model) = &change.model {
                    let harness = chat.summary.agent.split(" · ").next().unwrap_or_default();
                    chat.summary.agent = api::harness_label(harness, Some(model));
                }
                let state = &mut chat.conversation;
                state.settings = state.settings.with(change);
                state.model = change.model.clone().or(state.model.take());
                state.effort = change.effort.clone().or(state.effort.take());
                state.settings.clone()
            }
        };
        say(
            s.talk(conversation)?,
            TranscriptItem::SettingsChanged {
                settings: settings.clone(),
            },
        );
        s.changed();
        Ok(settings)
    }
}

/// The demo never opens a browser: its sign-in asks for a code, and any code will do.
impl SignInClient for MockClient {
    fn sign_in(&self, harness: &str) -> ClientResult<SignInStatus> {
        if harness != "claude" {
            return Err(refused("sign_in_unsupported"));
        }
        let flow = self.lock().conversations.sign_in.clone();
        // Signed in until a sign-in is asked, and again once it is done.
        let signed_in = matches!(flow.state, SignInState::Idle | SignInState::Succeeded);
        Ok(SignInStatus {
            signed_in: Some(signed_in),
            can_sign_in: true,
            waiting_agents: if signed_in { 0 } else { 2 },
            flow,
            ..SignInStatus::default()
        })
    }

    fn start_sign_in(&self, harness: &str) -> ClientResult<SignInStatus> {
        if self.sign_in(harness)?.flow.state == SignInState::Running {
            return Err(refused("sign_in_running"));
        }
        self.end_sign_in(SignInFlow {
            state: SignInState::Running,
            url: Some("https://example.com/sign-in".into()),
            needs_code: true,
        });
        self.sign_in(harness)
    }

    fn submit_sign_in_code(&self, harness: &str, code: &str) -> ClientResult<()> {
        if self.sign_in(harness)?.flow.state != SignInState::Running {
            return Err(refused("no_sign_in"));
        }
        if code.trim().is_empty() {
            return Err(refused("invalid_code"));
        }
        self.end_sign_in(SignInFlow {
            state: SignInState::Succeeded,
            ..SignInFlow::default()
        });
        Ok(())
    }

    fn cancel_sign_in(&self, harness: &str) -> ClientResult<()> {
        if self.sign_in(harness)?.flow.state == SignInState::Running {
            self.end_sign_in(SignInFlow {
                state: SignInState::Cancelled,
                ..SignInFlow::default()
            });
        }
        Ok(())
    }
}

impl MockClient {
    fn end_sign_in(&self, flow: SignInFlow) {
        let mut s = self.lock();
        s.conversations.sign_in = flow;
        s.changed();
    }
}

#[cfg(test)]
mod tests {
    use super::super::{LIVE_TASK, exec_id};
    use super::*;
    use honeypot_core::{AccessMode, ChatId};

    fn held(text: &str) -> OutgoingMessage {
        OutgoingMessage {
            text: text.into(),
            hold: true,
            ..OutgoingMessage::default()
        }
    }

    fn waiting_ids(entries: &[TranscriptEntry]) -> Vec<String> {
        entries
            .iter()
            .filter_map(|e| match &e.item {
                TranscriptItem::HumanMessage {
                    id,
                    delivered: false,
                    ..
                } => Some(id.clone()),
                _ => None,
            })
            .collect()
    }

    fn code<T: std::fmt::Debug>(result: ClientResult<T>) -> String {
        match result {
            Err(ClientError::Api { code, .. }) => code,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_held_message_is_edited_removed_or_sent_now() {
        let client = MockClient::new();
        let chat = ChatId::from("chat-quotas");
        let talk = ConversationRef::Chat(chat.clone());
        for text in ["one", "two"] {
            let delivery = client.send_chat(&chat, held(text)).unwrap();
            assert_eq!(delivery, MessageDelivery::NextTurn);
        }
        let ids = waiting_ids(&client.chat(&chat).unwrap().entries);
        assert_eq!(ids.len(), 2);

        client.remove_message(&talk, &ids[0]).unwrap();
        client.edit_message(&talk, &ids[1], "TWO").unwrap();
        client.send_message_now(&talk, &ids[1]).unwrap();
        let detail = client.chat(&chat).unwrap();
        assert!(waiting_ids(&detail.entries).is_empty());
        assert!(!detail.live.unwrap().busy);
        assert!(detail.entries.iter().any(
            |e| matches!(&e.item, TranscriptItem::HumanMessage { text, .. } if text == "TWO")
        ));
        assert_eq!(
            code(client.edit_message(&talk, &ids[1], "late")),
            "message_delivered"
        );
        assert_eq!(code(client.stop_turn(&talk)), "no_turn");
    }

    #[test]
    fn the_turn_of_an_agent_stops_and_its_settings_change() {
        let client = MockClient::new();
        let execution = exec_id(LIVE_TASK);
        let busy = client
            .sessions(&execution)
            .unwrap()
            .into_iter()
            .find(|s| s.live.is_some_and(|l| l.busy))
            .expect("an agent at work");
        let talk = ConversationRef::Agent(AgentRef {
            execution: execution.clone(),
            agent: busy.agent.clone(),
        });
        client.stop_turn(&talk).unwrap();
        let after = client.transcript(&execution, &busy.agent).unwrap();
        assert!(!after.live.unwrap().busy);
        assert_eq!(
            after.entries.last().map(|e| &e.item),
            Some(&TranscriptItem::TurnStopped)
        );

        let settings = client
            .change_settings(
                &talk,
                &SettingsChange {
                    mode: Some(AccessMode::EditFreely),
                    model: Some("opus".into()),
                    effort: None,
                },
            )
            .unwrap();
        let after = client.transcript(&execution, &busy.agent).unwrap();
        assert_eq!(after.conversation.settings, settings);
        assert_eq!(after.conversation.model.as_deref(), Some("opus"));
    }

    #[test]
    fn the_demo_signs_in_with_any_code() {
        let client = MockClient::new();
        client.start_sign_in("claude").unwrap();
        assert_eq!(code(client.start_sign_in("claude")), "sign_in_running");
        client.submit_sign_in_code("claude", "abc").unwrap();
        assert_eq!(
            client.sign_in("claude").unwrap().flow.state,
            SignInState::Succeeded
        );
        assert_eq!(code(client.sign_in("codex")), "sign_in_unsupported");
    }
}
