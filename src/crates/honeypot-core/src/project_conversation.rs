//! The conversation of a project (spec §9): the user says what they want, the agent answers with
//! cards. A card creates a task or writes to one, and only when the user clicks on it.

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use crate::{ChatId, KanbanColumn, TaskId};

/// Cards kept in the file of a conversation. The oldest settled ones leave first.
pub const MAX_CARDS: usize = 100;

/// What a card does.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum CardAction {
    NewTask {
        title: String,
        #[serde(default)]
        description: String,
        #[serde(default)]
        success_criteria: Vec<String>,
    },
    /// Says something more to a task that exists.
    Message {
        task: TaskId,
        /// As it was called when the card was made.
        task_title: String,
        text: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum CardState {
    Waiting,
    /// The user said yes. `done_in`: the task created, or written to.
    Accepted {
        done_in: TaskId,
    },
    Dismissed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Card {
    pub id: String,
    pub at: Timestamp,
    #[serde(flatten)]
    pub action: CardAction,
    #[serde(flatten)]
    pub state: CardState,
}

/// Something that happened to a task since the conversation started.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskNews {
    pub task: TaskId,
    pub title: String,
    pub column: KanbanColumn,
    pub at: Timestamp,
}

/// The file of a conversation.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectConversation {
    /// `None`: nothing was said yet.
    #[serde(default)]
    pub chat: Option<ChatId>,
    #[serde(default)]
    pub started_at: Option<Timestamp>,
    #[serde(default)]
    pub cards: Vec<Card>,
}

impl ProjectConversation {
    /// Adds a card, and forgets the oldest settled ones beyond [`MAX_CARDS`].
    pub fn suggest(&mut self, card: Card) {
        self.cards.push(card);
        while self.cards.len() > MAX_CARDS {
            let settled = |c: &Card| c.state != CardState::Waiting;
            let Some(oldest) = self.cards.iter().position(settled) else {
                break;
            };
            self.cards.remove(oldest);
        }
    }

    /// The card that already waits with the same action.
    pub fn same(&self, action: &CardAction) -> Option<&Card> {
        let waits = |c: &&Card| c.state == CardState::Waiting && c.action == *action;
        self.cards.iter().find(waits)
    }
}

/// A conversation, as the user reads it. Its words are those of its chat.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConversationView {
    #[serde(flatten)]
    pub conversation: ProjectConversation,
    /// The oldest first.
    #[serde(default)]
    pub news: Vec<TaskNews>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn card(n: usize, state: CardState) -> Card {
        Card {
            id: n.to_string(),
            at: Timestamp::UNIX_EPOCH,
            action: CardAction::NewTask {
                title: format!("Task {n}"),
                description: String::new(),
                success_criteria: Vec::new(),
            },
            state,
        }
    }

    #[test]
    fn a_card_that_waits_is_never_forgotten() {
        let mut talk = ProjectConversation::default();
        talk.suggest(card(0, CardState::Waiting));
        for n in 1..=MAX_CARDS {
            talk.suggest(card(n, CardState::Dismissed));
        }
        assert_eq!(talk.cards.len(), MAX_CARDS);
        assert_eq!(talk.cards[0].id, "0");
        assert_eq!(talk.cards[1].id, "2");
    }

    #[test]
    fn it_reads_as_it_is_written() {
        let mut talk = ProjectConversation::default();
        let done_in = TaskId::new();
        let mut said = card(1, CardState::Accepted { done_in });
        // Both name a task: the same key twice would not read.
        said.action = CardAction::Message {
            task: TaskId::new(),
            task_title: "Guide".into(),
            text: "More.".into(),
        };
        talk.suggest(said);
        let text = serde_json::to_string(&talk).unwrap();
        assert_eq!(
            serde_json::from_str::<ProjectConversation>(&text).unwrap(),
            talk
        );
    }
}
