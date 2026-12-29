//! What a project remembers (spec §11): the facts the user keeps, those the agents propose, and
//! the files every agent of the project may read.

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use crate::TaskId;

/// Longest fact: one idea, that every agent reads when it starts.
pub const MAX_FACT_CHARS: usize = 500;
/// Most proposals that wait at the same time: beyond, nobody checks them any more.
pub const MAX_WAITING_FACTS: usize = 30;
/// How much of the memory a new agent gets. The rest is found with `search_memory`.
const MAX_INDEX_CHARS: usize = 6_000;

/// A fact the user keeps.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Fact {
    /// Name of its file, without the extension.
    pub id: String,
    pub text: String,
    /// The agent that learned it. `None`: the user wrote it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub author: Option<String>,
    /// `None`: the file was written by hand, without saying when.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<Timestamp>,
}

/// A fact an agent proposes: nothing is remembered before the user says so.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FactProposal {
    pub id: String,
    pub text: String,
    pub author: String,
    pub at: Timestamp,
    /// Where it was learned. `None`: in a conversation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task: Option<TaskId>,
    /// Title of that task when it was proposed: the task may be deleted since.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub task_title: String,
    /// The user does not want it. Kept, so that no agent proposes it again.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub refused: bool,
}

/// A file given to every agent of the project.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SharedFile {
    pub name: String,
    /// In bytes.
    pub size: u64,
}

/// Everything a project remembers, as the user reads it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectMemory {
    /// The oldest first.
    pub facts: Vec<Fact>,
    /// Those that wait for the user, the oldest first.
    pub proposals: Vec<FactProposal>,
    pub files: Vec<SharedFile>,
}

/// Two texts that say the same with other spaces, capitals or final dots.
pub fn is_same_fact(a: &str, b: &str) -> bool {
    normal(a) == normal(b)
}

fn normal(text: &str) -> String {
    let words: Vec<String> = text.split_whitespace().map(str::to_lowercase).collect();
    words.join(" ").trim_end_matches('.').to_owned()
}

/// What a new agent reads of the memory of its project. Empty: there is nothing to say.
///
/// `files_dir` is where the shared files are; `topics` are those of the notes of the project.
pub fn memory_index(memory: &ProjectMemory, files_dir: &str, topics: &[String]) -> String {
    let mut out = String::new();
    if !memory.facts.is_empty() {
        out.push_str(
            "## Memory of the project\n\nFacts the user checked. They were true when they were \
             written: if the code says otherwise, trust the code and say so.\n\n",
        );
        // The last ones matter the most when there is no room for all.
        let mut room = MAX_INDEX_CHARS;
        let mut lines = Vec::new();
        for fact in memory.facts.iter().rev() {
            let line = format!("- {}\n", one_line(&fact.text));
            let size = line.chars().count();
            if size > room {
                break;
            }
            room -= size;
            lines.push(line);
        }
        let left = memory.facts.len() - lines.len();
        out.extend(lines.into_iter().rev());
        if left > 0 {
            out.push_str(&format!(
                "\n{left} older facts are not shown: find them with `search_memory`.\n"
            ));
        }
        out.push('\n');
    }
    if !memory.files.is_empty() {
        let names: Vec<String> = memory
            .files
            .iter()
            .map(|f| format!("`{}`", f.name))
            .collect();
        out.push_str(&format!(
            "Files the user shares with every agent of the project, in `{files_dir}`: {}. Read \
             them when the work needs them.\n\n",
            names.join(", ")
        ));
    }
    if !topics.is_empty() {
        let names: Vec<String> = topics.iter().map(|t| format!("`{t}`")).collect();
        out.push_str(&format!(
            "Notes of the agents of the project (`read_notes`, scope `project`): {}\n\n",
            names.join(", ")
        ));
    }
    out
}

fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The facts that hold every word of `query`, or all of them when it is empty.
pub fn search_facts<'a>(facts: &'a [Fact], query: &str) -> Vec<&'a Fact> {
    let words: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
    facts
        .iter()
        .filter(|f| {
            let text = f.text.to_lowercase();
            words.iter().all(|w| text.contains(w))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fact(id: &str, text: &str) -> Fact {
        Fact {
            id: id.into(),
            text: text.into(),
            author: None,
            at: None,
        }
    }

    #[test]
    fn nothing_to_remember_says_nothing() {
        assert_eq!(memory_index(&ProjectMemory::default(), "d", &[]), "");
    }

    #[test]
    fn the_index_says_the_facts_the_files_and_the_notes() {
        let memory = ProjectMemory {
            facts: vec![fact("a", "No database:\nfiles only."), fact("b", "Second.")],
            files: vec![SharedFile {
                name: "charter.md".into(),
                size: 3,
            }],
            ..ProjectMemory::default()
        };
        let text = memory_index(&memory, "C:/files", &["build".into()]);
        let first = text.find("- No database: files only.").unwrap();
        assert!(first < text.find("- Second.").unwrap());
        assert!(text.contains("in `C:/files`: `charter.md`"));
        assert!(text.contains("scope `project`): `build`"));
        assert!(!text.contains("older facts"));
    }

    #[test]
    fn the_oldest_facts_go_when_there_is_no_room() {
        let facts = (0..40)
            .map(|n| fact(&n.to_string(), &format!("{n:03} {}", "x".repeat(400))))
            .collect();
        let memory = ProjectMemory {
            facts,
            ..ProjectMemory::default()
        };
        let text = memory_index(&memory, "", &[]);
        assert!(text.contains("- 039") && !text.contains("- 000"));
        assert!(text.contains("26 older facts are not shown"), "{text}");
    }

    #[test]
    fn a_search_wants_every_word() {
        let facts = [
            fact("a", "The build uses its own folder."),
            fact("b", "The folder is hidden."),
        ];
        assert_eq!(search_facts(&facts, "FOLDER build").len(), 1);
        assert_eq!(search_facts(&facts, " ").len(), 2);
        assert!(is_same_fact("The  build is Slow.", "the build is slow"));
    }
}
