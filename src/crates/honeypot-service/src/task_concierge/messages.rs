//! What became of each message of the human during a wake-up. Handling one says nothing of the
//! others: those left go to the agent in charge.

use honeypot_core::answered::DeviceRef;
use jiff::Timestamp;

/// A message of the human the concierge has to sort.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct HumanMessage {
    /// As the prompt names it (`M1`).
    label: String,
    /// Its id in the journal of the task.
    pub id: String,
    pub text: String,
    /// When the human wrote it.
    pub at: Timestamp,
    /// The paired phone it comes from.
    pub device: Option<DeviceRef>,
    outcome: Outcome,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Outcome {
    Open,
    /// An agent could not take it: words to the human do not settle it any more.
    Refused,
    Handled,
}

/// How the concierge handles messages.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum By {
    Reply,
    Forward,
}

/// The messages of one wake-up.
#[derive(Debug, Default)]
pub(super) struct Messages(Vec<HumanMessage>);

impl Messages {
    /// `messages`: their ids, texts, times and phones, oldest first.
    pub fn new(
        messages: impl IntoIterator<Item = (String, String, Timestamp, Option<DeviceRef>)>,
    ) -> Self {
        let named = messages.into_iter().enumerate();
        Self(
            named
                .map(|(n, (id, text, at, device))| HumanMessage {
                    label: format!("M{}", n + 1),
                    id,
                    text,
                    at,
                    device,
                    outcome: Outcome::Open,
                })
                .collect(),
        )
    }

    pub fn label_of(&self, id: &str) -> Option<&str> {
        self.0.iter().find(|m| m.id == id).map(|m| &*m.label)
    }

    fn labels(&self) -> String {
        let labels: Vec<&str> = self.0.iter().map(|m| &*m.label).collect();
        labels.join(", ")
    }

    /// The messages a tool call is about. Without names it is clear only when the wake-up has
    /// nothing else to handle (`alone`), or no message at all.
    pub fn named(&self, names: Option<&[String]>, alone: bool) -> Result<Vec<usize>, String> {
        let Some(names) = names else {
            return match self.0.len() {
                0 => Ok(Vec::new()),
                1 if alone => Ok(vec![0]),
                _ => Err(format!(
                    "say in `messages` which ones this handles ({}), or `[]` for none",
                    self.labels()
                )),
            };
        };
        let find = |name: &String| {
            let mut all = self.0.iter();
            all.position(|m| m.label.eq_ignore_ascii_case(name.trim()))
                .ok_or_else(|| {
                    format!(
                        "message {name:?}: use the names of the news ({})",
                        self.labels()
                    )
                })
        };
        names.iter().map(find).collect()
    }

    /// The words of the concierge about these went out. Returns the ids of those it settles.
    pub fn done(&mut self, which: &[usize], by: By) -> Vec<String> {
        let mut settled = Vec::new();
        for n in which {
            let message = &mut self.0[*n];
            let settles = match message.outcome {
                Outcome::Open => true,
                Outcome::Refused => by == By::Forward,
                Outcome::Handled => false,
            };
            if settles {
                message.outcome = Outcome::Handled;
                settled.push(message.id.clone());
            }
        }
        settled
    }

    /// The agent did not take these.
    pub fn refused(&mut self, which: &[usize]) {
        for n in which {
            let outcome = &mut self.0[*n].outcome;
            if *outcome == Outcome::Open {
                *outcome = Outcome::Refused;
            }
        }
    }

    /// What the concierge left, oldest first.
    pub fn left(self) -> impl Iterator<Item = HumanMessage> {
        self.0.into_iter().filter(|m| m.outcome != Outcome::Handled)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn messages(count: usize) -> Messages {
        Messages::new((1..=count).map(|n| {
            (
                format!("id-{n}"),
                format!("text {n}"),
                Timestamp::UNIX_EPOCH,
                None,
            )
        }))
    }

    fn left(messages: Messages) -> Vec<String> {
        messages.left().map(|m| m.id).collect()
    }

    #[test]
    fn each_message_has_its_own_outcome() {
        let mut m = messages(3);
        assert_eq!(m.label_of("id-2"), Some("M2"));
        let second = m.named(Some(&["m2".to_owned()]), false).unwrap();
        assert_eq!(m.done(&second, By::Reply), ["id-2"]);
        // Settled once.
        assert!(m.done(&second, By::Forward).is_empty());
        assert_eq!(left(m), ["id-1", "id-3"]);
    }

    #[test]
    fn only_a_lone_message_needs_no_name() {
        assert_eq!(messages(1).named(None, true), Ok(vec![0]));
        assert_eq!(messages(0).named(None, false), Ok(Vec::new()));
        assert!(messages(1).named(None, false).is_err());
        assert!(messages(2).named(None, true).is_err());
        assert_eq!(messages(2).named(Some(&[]), false), Ok(Vec::new()));
        assert!(messages(2).named(Some(&["M3".to_owned()]), false).is_err());
    }

    #[test]
    fn words_do_not_settle_a_message_the_agent_did_not_take() {
        let mut m = messages(1);
        m.refused(&[0]);
        m.done(&[0], By::Reply);
        assert_eq!(left(m), ["id-1"]);

        let mut m = messages(1);
        m.refused(&[0]);
        m.done(&[0], By::Forward);
        assert!(left(m).is_empty());

        // One of two agents took it: it arrived somewhere.
        let mut m = messages(1);
        m.done(&[0], By::Forward);
        m.refused(&[0]);
        assert!(left(m).is_empty());
    }
}
