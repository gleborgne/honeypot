//! The commands HoneyPot adds to the "/" menu: `/model`, `/effort` and `/clear`.
//!
//! HoneyPot does them itself: they are never sent to the agent as a message, and they take the
//! place of the commands of the harness with the same names.

use honeypot_client::{ChatSummary, ConversationState, NewChat, SlashCommand};
use honeypot_core::models::HarnessModels;
use honeypot_core::{AccessMode, SessionSettings, SettingsChange};
use honeypot_i18n::{tr, trf};

use crate::engine_choice;
use crate::viewmodel::CHAT_AGENT;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OwnCommand {
    Model,
    Effort,
    Clear,
}

/// The conversation a message box writes in, as far as these commands need it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Reach {
    /// As the agent file spells it.
    pub harness: String,
    pub state: ConversationState,
    /// Its settings can be changed now.
    pub adjustable: bool,
    /// A free chat: another one can take its place. An agent of a task would lose its orders.
    pub free_chat: bool,
}

impl Reach {
    pub fn can(&self, command: OwnCommand) -> bool {
        match command {
            OwnCommand::Model => self.adjustable && self.state.controls.model,
            OwnCommand::Effort => self.adjustable && self.state.controls.effort,
            OwnCommand::Clear => self.free_chat,
        }
    }
}

impl OwnCommand {
    const ALL: [Self; 3] = [Self::Model, Self::Effort, Self::Clear];

    pub fn name(self) -> &'static str {
        match self {
            Self::Model => "model",
            Self::Effort => "effort",
            Self::Clear => "clear",
        }
    }

    pub fn of(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|own| own.name() == name)
    }

    fn listed(self) -> SlashCommand {
        SlashCommand {
            name: self.name().to_owned(),
            description: tr(&format!("ui.commands.own.{}", self.name())),
            hint: None,
        }
    }

    /// Why it does nothing here.
    pub fn refusal(self) -> String {
        match self {
            Self::Clear => tr("ui.commands.own.clear_refused"),
            Self::Model | Self::Effort => trf(
                "ui.commands.own.refused",
                &[("command", self.name().to_owned())],
            ),
        }
    }
}

/// The commands of the menu: those of HoneyPot that do something here, then those of the harness.
pub fn with_own(harness: &[SlashCommand], reach: &Reach) -> Vec<SlashCommand> {
    let own = OwnCommand::ALL.into_iter().filter(|own| reach.can(*own));
    let theirs = harness.iter().filter(|c| OwnCommand::of(&c.name).is_none());
    own.map(OwnCommand::listed)
        .chain(theirs.cloned().map(described))
        .collect()
}

/// A command its harness does without saying what it is, in our words when we know it.
fn described(mut command: SlashCommand) -> SlashCommand {
    if command.description.is_empty() && matches!(command.name.as_str(), "compact" | "review") {
        command.description = tr(&format!("ui.commands.harness.{}", command.name));
    }
    command
}

/// The command of HoneyPot this message is, with what is written after its name.
pub fn written(text: &str) -> Option<(OwnCommand, &str)> {
    let text = text.trim().strip_prefix('/')?;
    let (name, rest) = text.split_once(char::is_whitespace).unwrap_or((text, ""));
    Some((OwnCommand::of(name)?, rest.trim()))
}

/// The command whose value is being chosen: its name is over.
pub fn choosing(text: &str) -> Option<(OwnCommand, &str)> {
    let named = text.trim_start().contains(char::is_whitespace);
    written(text).filter(|(command, _)| named && *command != OwnCommand::Clear)
}

/// A value offered after `/model` or `/effort`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Value {
    pub id: String,
    pub name: String,
    /// In use now.
    pub on: bool,
    pub change: SettingsChange,
}

/// The values that fit what is written, best first. `models`: those of the harness, once known.
pub fn values(
    command: OwnCommand,
    reach: &Reach,
    models: Option<&HarnessModels>,
    query: &str,
) -> Vec<Value> {
    let model = reach.state.model.as_deref().unwrap_or("");
    let effort = reach.state.effort.as_deref();
    let all: Vec<Value> = match command {
        OwnCommand::Clear => Vec::new(),
        OwnCommand::Model => {
            let current = models.and_then(|list| list.find(model)).map(|m| &m.id);
            let value = |id: &str, name: &str, on: bool| Value {
                id: id.to_owned(),
                name: name.to_owned(),
                on,
                change: SettingsChange {
                    model: Some(id.to_owned()),
                    ..SettingsChange::default()
                },
            };
            // One typed by hand in the agent file: the list still says which model is in use.
            let other = models.is_some() && current.is_none() && !model.is_empty();
            let list = models.into_iter().flat_map(|list| &list.models);
            other
                .then(|| value(model, model, true))
                .into_iter()
                .chain(list.map(|m| value(&m.id, &m.name, current == Some(&m.id))))
                .collect()
        }
        OwnCommand::Effort => engine_choice::effort_choices(models, model, effort)
            .levels
            .into_iter()
            .map(|level| Value {
                name: engine_choice::effort_key(&level).map_or_else(|| level.clone(), tr),
                on: effort == Some(level.as_str()),
                change: SettingsChange {
                    effort: Some(level.clone()),
                    ..SettingsChange::default()
                },
                id: level,
            })
            .collect(),
    };
    let query = query.to_lowercase();
    let rank = |value: &Value| {
        let words = [value.id.to_lowercase(), value.name.to_lowercase()];
        let any = |fits: &dyn Fn(&str) -> bool| words.iter().any(|word| fits(word));
        if any(&|word| word == query) {
            Some(0)
        } else if any(&|word| word.starts_with(&query)) {
            Some(1)
        } else {
            any(&|word| word.contains(&query)).then_some(2)
        }
    };
    let mut found: Vec<(u8, Value)> = all
        .into_iter()
        .filter_map(|value| Some((rank(&value)?, value)))
        .collect();
    found.sort_by_key(|(rank, _)| *rank);
    found.into_iter().map(|(_, value)| value).collect()
}

/// The harness alone, from `claude · sonnet` or `claude`.
pub fn harness_alone(label: &str) -> &str {
    label.split(" · ").next().unwrap_or_default()
}

/// The harness of a chat, from its `claude · sonnet`.
pub fn chat_harness(chat: &ChatSummary) -> &str {
    harness_alone(&chat.agent)
}

/// A new chat that runs as `chat` does. What the human changed since its creation is applied
/// after ([`kept_settings`]).
pub fn same_chat(chat: &ChatSummary) -> NewChat {
    NewChat {
        // By default, and some projects do not define it: asking for it by name would fail.
        agent: (chat.agent_def != CHAT_AGENT).then(|| chat.agent_def.clone()),
        harness: Some(chat_harness(chat).to_owned()),
        model: chat.agent.split_once(" · ").map(|(_, m)| m.to_owned()),
    }
}

/// What the human chose in a chat, to choose again in the one that follows. `None`: nothing.
pub fn kept_settings(settings: &SessionSettings) -> Option<SettingsChange> {
    let change = SettingsChange {
        mode: (settings.mode != AccessMode::default()).then_some(settings.mode),
        model: settings.model.clone(),
        effort: settings.effort.clone(),
    };
    (change != SettingsChange::default()).then_some(change)
}

#[cfg(test)]
mod tests {
    use super::*;
    use honeypot_core::ChatId;
    use honeypot_core::SessionControls;
    use honeypot_core::models::ModelInfo;

    fn command(name: &str) -> SlashCommand {
        SlashCommand {
            name: name.into(),
            description: "of the harness".into(),
            hint: None,
        }
    }

    fn reach(controls: SessionControls) -> Reach {
        Reach {
            harness: "claude".into(),
            state: ConversationState {
                controls,
                model: Some("full-sonnet".into()),
                effort: Some("high".into()),
                ..ConversationState::default()
            },
            adjustable: true,
            free_chat: true,
        }
    }

    fn models() -> HarnessModels {
        let model = |id: &str, efforts: &[&str]| ModelInfo {
            id: id.into(),
            name: format!("Claude {id}"),
            full_id: Some(format!("full-{id}")),
            efforts: Some(efforts.iter().map(|e| (*e).to_owned()).collect()),
        };
        HarnessModels {
            default: None,
            models: vec![
                model("opus", &["low"]),
                model("sonnet", &["low", "xhigh", "high"]),
            ],
        }
    }

    fn names(commands: &[SlashCommand]) -> Vec<&str> {
        commands.iter().map(|c| c.name.as_str()).collect()
    }

    #[test]
    fn our_commands_come_first_and_replace_the_same_names() {
        let theirs = [command("review"), command("clear"), command("model")];
        let all = with_own(&theirs, &reach(SessionControls::ALL));
        assert_eq!(names(&all), ["model", "effort", "clear", "review"]);
        assert!(all[..3].iter().all(|c| c.description != "of the harness"));
    }

    #[test]
    fn a_known_command_without_description_gets_ours() {
        let silent = |name: &str| SlashCommand {
            description: String::new(),
            ..command(name)
        };
        let theirs = [silent("compact"), command("review"), silent("other")];
        let all = with_own(&theirs, &Reach::default());
        assert_eq!(all[0].description, tr("ui.commands.harness.compact"));
        assert!(!all[0].description.starts_with("ui."));
        assert_eq!(all[1].description, "of the harness");
        assert_eq!(all[2].description, "");
    }

    #[test]
    fn only_what_does_something_here_is_offered() {
        let theirs = [command("clear"), command("review")];
        let agent_at_work = Reach {
            free_chat: false,
            ..reach(SessionControls::ALL)
        };
        assert_eq!(
            names(&with_own(&theirs, &agent_at_work)),
            ["model", "effort", "review"]
        );
        let finished = Reach {
            adjustable: false,
            ..agent_at_work
        };
        assert_eq!(names(&with_own(&theirs, &finished)), ["review"]);
        let fixed = reach(SessionControls::default());
        assert_eq!(names(&with_own(&theirs, &fixed)), ["clear", "review"]);
    }

    #[test]
    fn our_commands_are_known_in_a_message() {
        assert_eq!(written("/clear"), Some((OwnCommand::Clear, "")));
        assert_eq!(written(" /model  opus "), Some((OwnCommand::Model, "opus")));
        assert_eq!(
            written("/clear\nnow the tests"),
            Some((OwnCommand::Clear, "now the tests"))
        );
        assert_eq!(written("/models"), None);
        assert_eq!(written("see /model"), None);
        assert_eq!(written("/review"), None);
    }

    #[test]
    fn the_values_show_once_the_name_is_over() {
        assert_eq!(choosing("/model"), None);
        assert_eq!(choosing("/model "), Some((OwnCommand::Model, "")));
        assert_eq!(choosing("/effort hi"), Some((OwnCommand::Effort, "hi")));
        assert_eq!(choosing("/clear "), None);
    }

    #[test]
    fn the_models_are_those_of_the_harness() {
        let (reach, list) = (reach(SessionControls::ALL), models());
        let all = values(OwnCommand::Model, &reach, Some(&list), "");
        let shown: Vec<_> = all.iter().map(|v| (v.id.as_str(), v.on)).collect();
        assert_eq!(shown, [("opus", false), ("sonnet", true)]);
        let one = values(OwnCommand::Model, &reach, Some(&list), "OPU");
        assert_eq!(one.len(), 1);
        assert_eq!(one[0].change.model.as_deref(), Some("opus"));
        assert!(values(OwnCommand::Model, &reach, Some(&list), "gpt").is_empty());
        assert!(values(OwnCommand::Model, &reach, None, "").is_empty());
    }

    #[test]
    fn a_model_the_harness_does_not_list_is_still_shown_in_use() {
        let mut reach = reach(SessionControls::ALL);
        reach.state.model = Some("own-model".into());
        let all = values(OwnCommand::Model, &reach, Some(&models()), "");
        let shown: Vec<_> = all.iter().map(|v| (v.id.as_str(), v.on)).collect();
        assert_eq!(
            shown,
            [("own-model", true), ("opus", false), ("sonnet", false)]
        );
    }

    #[test]
    fn the_efforts_are_those_of_the_model_the_exact_word_first() {
        let (reach, list) = (reach(SessionControls::ALL), models());
        let found = values(OwnCommand::Effort, &reach, Some(&list), "high");
        let ids: Vec<_> = found.iter().map(|v| v.id.as_str()).collect();
        assert_eq!(ids, ["high", "xhigh"]);
        assert!(found[0].on);
        assert_eq!(found[1].change.effort.as_deref(), Some("xhigh"));
    }

    #[test]
    fn a_fresh_chat_keeps_the_agent_and_the_settings() {
        let mut chat = ChatSummary {
            id: ChatId::from("c1"),
            title: String::new(),
            agent: "codex · gpt-5".into(),
            agent_def: "chat".into(),
            minutes_ago: 0,
        };
        let new = same_chat(&chat);
        assert_eq!(new.agent, None);
        assert_eq!(new.harness.as_deref(), Some("codex"));
        assert_eq!(new.model.as_deref(), Some("gpt-5"));
        chat.agent = "claude".into();
        chat.agent_def = "reviewer".into();
        let new = same_chat(&chat);
        assert_eq!(new.agent.as_deref(), Some("reviewer"));
        assert_eq!(new.model, None);

        assert_eq!(kept_settings(&SessionSettings::default()), None);
        let settings = SessionSettings {
            effort: Some("low".into()),
            ..SessionSettings::default()
        };
        let kept = kept_settings(&settings).unwrap();
        assert_eq!((kept.mode, kept.effort.as_deref()), (None, Some("low")));
    }
}
