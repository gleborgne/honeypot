//! What may be written of a name that comes from elsewhere. Some harnesses name a tool by a
//! sentence, and a model may be given by its address: a path or a secret could be in them.

use std::collections::BTreeMap;

use crate::line::{Line, ToolUse, What};

/// Longest name that is kept.
const LONGEST: usize = 100;
/// In the place of a name that is not plain.
pub const OTHER: &str = "other";

impl Line {
    /// The same line, without what could be more than a name.
    #[must_use]
    pub(crate) fn plain(mut self) -> Self {
        match &mut self.what {
            What::Turn(work) => {
                let mut tools: BTreeMap<String, ToolUse> = BTreeMap::new();
                for (mut name, used) in std::mem::take(&mut work.tools) {
                    keep(&mut name, is_word);
                    tools.entry(name).or_default().add(used);
                }
                work.tools = tools;
                keep_some(&mut work.model, is_model);
            }
            What::Tool { tool, program, .. } => {
                keep(tool, is_word);
                keep_some(program, is_word);
            }
            What::Session(start) => {
                keep(&mut start.profile, is_label);
                keep_some(&mut start.model, is_model);
                keep_some(&mut start.effort, is_word);
            }
            What::Concierge { model, .. } => keep_some(model, is_model),
            What::Created { profile, .. } => keep(profile, is_label),
            What::Step { step, .. } => keep(step, is_label),
            What::Document { name, .. } => keep(name, is_label),
            _ => {}
        }
        self
    }
}

fn keep(name: &mut String, good: fn(&str) -> bool) {
    if name.len() > LONGEST || !good(name) {
        OTHER.clone_into(name);
    }
}

fn keep_some(name: &mut Option<String>, good: fn(&str) -> bool) {
    if let Some(name) = name {
        keep(name, good);
    }
}

fn is_word(name: &str) -> bool {
    !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

/// `model-1.5:tag[1m]`, or `vendor/model`. Never an address nor a path: no port, no folder, no
/// extension of a file.
fn is_model(name: &str) -> bool {
    let (vendor, model) = match name.split_once('/') {
        Some((vendor, model)) => (Some(vendor), model),
        None => (None, name),
    };
    let host = model.split(':').next().unwrap_or(model);
    let digits = |text: &str| text.chars().all(|c| c.is_ascii_digit());
    // `localhost:8080`, `10.0.0.1`.
    if model.split(':').skip(1).any(digits) || host.split('.').all(digits) {
        return false;
    }
    let mut after_dots = model.split('.').skip(1);
    vendor.is_none_or(is_word)
        && model.starts_with(|c: char| c.is_ascii_alphanumeric())
        && model
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "_-.:[]".contains(c))
        && after_dots.all(|rest| rest.starts_with(|c: char| c.is_ascii_digit()))
}

/// Chosen by the person, as the name of an agent or of a step.
fn is_label(name: &str) -> bool {
    !name.contains(['/', '\\', '\n', '@', '='])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::line::AgentWork;

    #[test]
    fn a_title_that_is_no_name_is_not_written() {
        let once = ToolUse {
            n: 1,
            ..ToolUse::default()
        };
        let names = ["ACP: Read /private/a", "notes.txt", "Bash", "mcp__git__log"];
        let work = AgentWork {
            tools: names.map(|name| (name.to_owned(), once)).into(),
            model: Some("https://me:secret@host/v1".to_owned()),
            ..AgentWork::default()
        };
        let line = Line::now(What::Turn(Box::new(work))).plain();
        let What::Turn(work) = line.what else {
            panic!()
        };
        let tools: Vec<_> = work.tools.iter().map(|(k, v)| (k.as_str(), v.n)).collect();
        assert_eq!(tools, [("Bash", 1), ("mcp__git__log", 1), ("other", 2)]);
        assert_eq!(work.model.as_deref(), Some(OTHER));
    }

    #[test]
    fn the_names_of_models_are_told_from_addresses_and_paths() {
        for good in [
            "opus",
            "claude-opus-5-6[1m]",
            "openai/gpt-6.3",
            "llama3.1:8b",
            "a/b:free",
        ] {
            assert!(is_model(good), "{good}");
        }
        for bad in [
            "127.0.0.1:8080/model",
            "127.0.0.1:8080",
            "localhost:8080",
            "10.0.0.1",
            "10.0.0.1:x",
            "models/private/file.gguf",
            "models/file.gguf",
            "http://h/m",
            "C:/me/m.gguf",
            "/home/me/m",
            r"C:\m",
            "a b",
            "",
        ] {
            assert!(!is_model(bad), "{bad}");
        }
    }
}
