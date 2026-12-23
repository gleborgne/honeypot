//! What the human can write after a `/`: two actions of Codex, and the skills of the user.
//!
//! Codex knows no `/` itself: its own screens turn it into requests, and so does this file.

use honeypot_core::SlashCommand;
use serde_json::{Value, json};

use super::session::CodexSession;
use super::turns::Action;
use crate::commands::read_list;
use crate::{HarnessError, UserMessage};

/// Described by the screens, in the language of the person.
const COMPACT: &str = "compact";
const REVIEW: &str = "review";

impl CodexSession {
    /// The skills in use in the folder of the session.
    async fn skills(&mut self) -> Result<Vec<Value>, HarnessError> {
        let folder = &self.workdir;
        let folders = if folder.as_os_str().is_empty() {
            json!([])
        } else {
            json!([folder])
        };
        let answer = self
            .request("skills/list", json!({"cwds": folders}))
            .await?;
        let groups = answer["data"].as_array().into_iter().flatten();
        Ok(groups
            .flat_map(|group| group["skills"].as_array().into_iter().flatten())
            .filter(|skill| skill["enabled"] != false)
            .cloned()
            .collect())
    }

    pub(super) async fn offered_commands(&mut self) -> Result<Vec<SlashCommand>, HarnessError> {
        let own = [COMPACT, REVIEW].map(|name| SlashCommand {
            name: name.to_owned(),
            description: String::new(),
            hint: None,
        });
        let skills = json!(self.skills().await?);
        let skills = read_list(&skills, |_| None).into_iter();
        Ok(own
            .into_iter()
            .chain(skills.filter(|skill| ![COMPACT, REVIEW].contains(&skill.name.as_str())))
            .collect())
    }

    /// What `message` asks for.
    pub(super) async fn action(&mut self, message: UserMessage) -> Result<Action, HarnessError> {
        let UserMessage { text, images } = message;
        let images = images.iter().map(|image| {
            json!({"type": "image",
                "url": format!("data:{};base64,{}", image.media_type, image.base64())})
        });
        let Some((name, rest)) = command(&text) else {
            return Ok(Action::Say(said(&text).chain(images).collect()));
        };
        match name {
            COMPACT => return Ok(Action::Compact),
            REVIEW => return Ok(Action::Review((!rest.is_empty()).then(|| rest.to_owned()))),
            _ => {}
        }
        let skills = self.skills().await?;
        let Some(skill) = skills.iter().find(|skill| skill["name"] == name) else {
            return Ok(Action::Say(said(&text).chain(images).collect()));
        };
        // The way the screens of Codex call a skill.
        let call = json!({"type": "skill", "name": name, "path": skill["path"]});
        let text = format!("${name} {rest}");
        Ok(Action::Say(
            said(text.trim()).chain([call]).chain(images).collect(),
        ))
    }
}

/// The text of a message, unless it is empty.
fn said(text: &str) -> impl Iterator<Item = Value> {
    let item =
        (!text.is_empty()).then(|| json!({"type": "text", "text": text, "text_elements": []}));
    item.into_iter()
}

/// `/name rest`. A path (`/home/me`) is not a command.
fn command(text: &str) -> Option<(&str, &str)> {
    let text = text.trim().strip_prefix('/')?;
    let (name, rest) = text.split_once(char::is_whitespace).unwrap_or((text, ""));
    (!name.is_empty() && !name.contains('/')).then(|| (name, rest.trim()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_command_starts_the_message() {
        assert_eq!(command("/review"), Some(("review", "")));
        assert_eq!(command(" /ask me\nnow "), Some(("ask", "me\nnow")));
        for text in ["", "/", "/home/me", "see /review", "/ review"] {
            assert_eq!(command(text), None, "{text}");
        }
    }
}
