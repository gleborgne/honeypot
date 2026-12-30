//! The demo's agent sessions and chats.

use super::*;
use crate::mock::board;
use crate::mock::conversation_calls::conversation;
use honeypot_core::{AgentRef, ChatId, ExecutionId, ProjectId, RequestId, SessionSettings};
use jiff::Timestamp;

/// The chat whose account has nothing left.
const EMPTY_CHAT: &str = "chat-mobile";

impl MockClient {
    pub(super) fn demo_send_message(
        &self,
        execution: &ExecutionId,
        agent: &str,
        message: OutgoingMessage,
    ) -> ClientResult<MessageDelivery> {
        let conversation = ConversationRef::Agent(AgentRef {
            execution: execution.clone(),
            agent: agent.to_owned(),
        });
        if self.hold(&conversation, &message)? {
            return Ok(MessageDelivery::NextTurn);
        }
        // Some agents of the demo have said nothing yet; the others do not exist.
        let spoke = self.lock().agent_chats.iter().any(|(id, _)| id == agent);
        if !spoke
            && !self
                .demo_sessions(execution)?
                .iter()
                .any(|s| s.agent == agent)
        {
            return Err(ClientError::NotFound(agent.to_owned()));
        }
        let mut s = self.lock();
        s.conversations.woken(agent);
        let entries = s.talk(&conversation)?;
        converse(entries, &message, "(réponse simulée de l'agent)");
        let entry = LogEntry {
            time: clock(s.log.len()),
            kind: LogKind::You,
            text: format!("« {} » ({agent})", message.text),
            fact: LogFact::Instruction,
            ..Default::default()
        };
        s.log.push(entry.clone());
        let event = ServiceEvent::Log {
            execution: execution.clone(),
            entry,
        };
        s.subscribers.retain(|tx| tx.send(event.clone()).is_ok());
        s.changed();
        Ok(MessageDelivery::Immediate)
    }

    pub(super) fn demo_sessions(&self, execution: &ExecutionId) -> ClientResult<Vec<AgentSession>> {
        let task = task_of_exec(execution);
        let s = self.lock();
        if let Some(sessions) = s.sessions_beside(execution) {
            return Ok(sessions);
        }
        let team = s.team_run(execution);
        if task.as_str() == board::BIG_TASK || team.is_some() {
            let mut sessions = match team {
                Some(agents) => board::sessions_of(&s, agents),
                None => board::sessions(&s),
            };
            for session in &mut sessions {
                let quota = s.quota_of(execution.as_str(), &session.harness);
                session.conversation.quota = Some(quota);
            }
            return Ok(sessions);
        }
        if task.as_str() != LIVE_TASK {
            return Ok(Vec::new());
        }
        Ok(azure_lanes()
            .into_iter()
            .map(|lane| {
                let entries = s
                    .agent_chats
                    .iter()
                    .find(|(id, _)| id == &lane.name)
                    .map_or(0, |(_, e)| e.len());
                let (harness, model) = lane
                    .harness
                    .split_once(" · ")
                    .map_or((lane.harness.clone(), None), |(h, m)| {
                        (h.to_owned(), Some(m.to_owned()))
                    });
                AgentSession {
                    live: (lane.status != LaneStatus::Finished).then_some(LiveSession {
                        busy: lane.status == LaneStatus::Writing
                            && !s.conversations.is_stopped(&lane.name),
                        accepts_images: true,
                        ..LiveSession::default()
                    }),
                    conversation: ConversationState {
                        quota: Some(s.quota_of(execution.as_str(), &harness)),
                        ..s.conversations
                            .state_of(&lane.name, &harness, model.as_deref())
                    },
                    name: lane
                        .name
                        .trim_end_matches(|c: char| c.is_ascii_digit() || c == '-')
                        .into(),
                    agent: lane.name,
                    step: "implementation".into(),
                    harness,
                    model,
                    messages: entries,
                }
            })
            .collect())
    }

    pub(super) fn demo_transcript(
        &self,
        execution: &ExecutionId,
        agent: &str,
    ) -> ClientResult<AgentTranscript> {
        let session = self
            .sessions(execution)?
            .into_iter()
            .find(|s| s.agent == agent);
        let Some(session) = session else {
            // Some demo tasks have only a logbook. Its quotations are their transcript.
            let state = self.lock();
            let entries: Vec<_> = state
                .logbooks
                .get(&task_of_exec(execution))
                .into_iter()
                .flat_map(|book| &book.entries)
                .filter_map(|entry| entry.last_words.as_ref())
                .filter(|said| said.execution == *execution && said.agent == agent)
                .enumerate()
                .map(|(index, said)| TranscriptEntry {
                    seq: index as u64 + 1,
                    ts: said.at,
                    item: TranscriptItem::AgentMessage {
                        text: said.text.clone(),
                    },
                })
                .collect();
            if entries.is_empty() {
                return Err(ClientError::NotFound(agent.to_owned()));
            }
            return Ok(AgentTranscript {
                has_older: false,
                agent: agent.to_owned(),
                live: None,
                conversation: Default::default(),
                entries,
            });
        };
        let entries = self
            .lock()
            .agent_chats
            .iter()
            .find(|(id, _)| id == agent)
            .map(|(_, e)| e.clone())
            .unwrap_or_default();
        Ok(AgentTranscript {
            has_older: false,
            agent: agent.to_owned(),
            live: session.live,
            conversation: session.conversation,
            entries,
        })
    }

    pub(super) fn demo_chats(&self, _project: &ProjectId) -> ClientResult<Vec<ChatSummary>> {
        Ok(self
            .lock()
            .chats
            .iter()
            .filter(|c| !super::project_sheet::is_talk(&c.summary.id))
            .map(|c| c.summary.clone())
            .collect())
    }

    pub(super) fn demo_chat(&self, chat: &ChatId) -> ClientResult<ChatDetail> {
        let s = self.lock();
        let found = s.chats.iter().find(|c| &c.summary.id == chat);
        let mut detail = found
            .cloned()
            .ok_or_else(|| ClientError::NotFound(chat.to_string()))?;
        let harness = detail.summary.agent.split(" · ").next();
        let quota = s.quota_of(chat.as_str(), harness.unwrap_or_default());
        // One chat of the demo met the limit of the account.
        if chat.as_str() == EMPTY_CHAT && s.claude_paused && quota == "claude" {
            detail.live = Some(LiveSession {
                accepts_images: true,
                out_of_credit: true,
                ..LiveSession::default()
            });
        }
        detail.conversation.quota = Some(quota);
        Ok(detail)
    }

    pub(super) fn demo_create_chat(
        &self,
        _project: &ProjectId,
        options: NewChat,
    ) -> ClientResult<ChatId> {
        let mut s = self.lock();
        let id = ChatId::from(format!("chat-new-{}", s.next_id));
        s.next_id += 1;
        // The demo project has a `chat` agent on claude · sonnet.
        let harness = options.harness.as_deref().unwrap_or("claude");
        let model = options
            .model
            .as_deref()
            .or(options.harness.is_none().then_some("sonnet"));
        s.chats.insert(
            0,
            ChatDetail {
                summary: ChatSummary {
                    id: id.clone(),
                    title: String::new(),
                    agent: api::harness_label(harness, model),
                    agent_def: "chat".into(),
                    minutes_ago: 0,
                },
                entries: Vec::new(),
                live: None,
                waiting: Vec::new(),
                conversation: conversation(harness, model, SessionSettings::default()),
                writing: None,
                home: "~/HoneyPot/projects/honeypot".into(),
                changed: Vec::new(),
            },
        );
        s.changed();
        Ok(id)
    }

    pub(super) fn demo_send_chat(
        &self,
        chat: &ChatId,
        message: OutgoingMessage,
    ) -> ClientResult<MessageDelivery> {
        if self.hold(&ConversationRef::Chat(chat.clone()), &message)? {
            return Ok(MessageDelivery::NextTurn);
        }
        let mut s = self.lock();
        let detail = s
            .chats
            .iter_mut()
            .find(|c| &c.summary.id == chat)
            .ok_or_else(|| ClientError::NotFound(chat.to_string()))?;
        if detail.summary.title.is_empty() {
            detail.summary.title = message.text.chars().take(48).collect();
        }
        converse(
            &mut detail.entries,
            &message,
            "(réponse simulée du faux agent)",
        );
        detail.live = Some(LiveSession {
            busy: false,
            accepts_images: true,
            ..LiveSession::default()
        });
        detail.summary.minutes_ago = 0;
        s.changed();
        Ok(MessageDelivery::Immediate)
    }

    pub(super) fn demo_answer_chat(
        &self,
        chat: &ChatId,
        request: &RequestId,
        allow: bool,
    ) -> ClientResult<()> {
        let mut s = self.lock();
        let detail = s
            .chats
            .iter_mut()
            .find(|c| &c.summary.id == chat)
            .ok_or_else(|| ClientError::NotFound(chat.to_string()))?;
        detail.waiting.retain(|waiting| waiting != request);
        for entry in &mut detail.entries {
            if let TranscriptItem::Permission {
                request: r,
                decision,
                answered_at,
                ..
            } = &mut entry.item
                && r == request
            {
                *answered_at = Some(Timestamp::now());
                *decision = Some(if allow {
                    honeypot_core::PermissionDecision::AllowOnce
                } else {
                    honeypot_core::PermissionDecision::Deny
                });
            }
        }
        s.changed();
        Ok(())
    }

    pub(super) fn demo_delete_chat(&self, chat: &ChatId) -> ClientResult<()> {
        let mut s = self.lock();
        s.chats.retain(|c| &c.summary.id != chat);
        s.changed();
        Ok(())
    }

    pub(super) fn demo_stop_chat(&self, chat: &ChatId) -> ClientResult<()> {
        let mut s = self.lock();
        let detail = s
            .chats
            .iter_mut()
            .find(|c| &c.summary.id == chat)
            .ok_or_else(|| ClientError::NotFound(chat.to_string()))?;
        detail.live = None;
        detail.waiting.clear();
        detail.writing = None;
        s.changed();
        Ok(())
    }
}
