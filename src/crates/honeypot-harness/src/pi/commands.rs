//! What the human can write after a `/`: `compact`, and the skills, templates and extension
//! commands of Pi, which reads those itself in a message.

use honeypot_core::SlashCommand;
use serde_json::json;

use super::session::PiSession;
use super::turns::Action;
use crate::commands::read_list;
use crate::{HarnessError, UserMessage};

/// A command of Pi's screens that its RPC mode does not read. Described by our screens, in the
/// language of the person.
const COMPACT: &str = "compact";

impl PiSession {
    pub(super) async fn offered_commands(&mut self) -> Result<Vec<SlashCommand>, HarnessError> {
        let answer = self.request(json!({"type": "get_commands"})).await?;
        let own = SlashCommand {
            name: COMPACT.to_owned(),
            description: String::new(),
            hint: None,
        };
        let listed = read_list(&answer["commands"], |_| None).into_iter();
        Ok(std::iter::once(own)
            .chain(listed.filter(|c| c.name != COMPACT))
            .collect())
    }
}

/// What a message asks for.
pub(super) fn action(message: UserMessage) -> Action {
    let text = message.text.trim();
    match text.strip_prefix('/').and_then(|t| t.strip_prefix(COMPACT)) {
        Some("") => Action::Compact(None),
        Some(rest) if rest.starts_with(char::is_whitespace) => {
            Action::Compact(Some(rest.trim().to_owned()))
        }
        _ => Action::Say(message),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compact_is_the_only_command_read_here() {
        assert_eq!(action("/compact".into()), Action::Compact(None));
        assert_eq!(
            action("/compact the code ".into()),
            Action::Compact(Some("the code".into()))
        );
        for text in ["/compactor", "compact", "/skill:greet"] {
            assert_eq!(action(text.into()), Action::Say(text.into()));
        }
    }
}
