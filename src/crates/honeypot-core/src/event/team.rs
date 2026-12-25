//! What happens to the agents of a team, beside their work: a file two of them write, the short
//! hand-back of one that finished, one that failed and what the human chose, and two versions of
//! a file nobody could unite.

use serde::{Deserialize, Serialize};

use crate::RequestId;
use crate::projection::TestResult;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "what", rename_all = "snake_case")]
pub enum TeamEvent {
    /// Several agents write one file: `told` are told now, once.
    SameFile(SameFile),
    /// What an agent said when it finished, with what HoneyPot saw. The last one counts.
    HandedBack {
        agent: String,
        #[serde(flatten)]
        hand_back: HandBack,
    },
    /// An agent failed and waits for what the human decides.
    Down {
        agent: String,
        reason: String,
    },
    Chosen {
        agent: String,
        choice: TeamChoice,
    },
    VersionsFound(Versions),
    VersionChosen {
        request: RequestId,
        choice: VersionChoice,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SameFile {
    /// Name of the repository; empty when the run has no known workspace.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub repo: String,
    /// From the root of the repository.
    pub path: String,
    /// Everybody who writes it.
    pub agents: Vec<String>,
    /// Those who did not know yet.
    pub told: Vec<String>,
    /// They work in the same folder: nothing will unite their versions, the last one stays.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub same_copy: bool,
}

/// What a finished agent gives to the one that created it: three lines at most each.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct HandBack {
    /// Said by the agent.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub done: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub left: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub risks: Vec<String>,
    /// The files HoneyPot saw it write, from the root of their repository.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<String>,
    /// How many more than `files`.
    #[serde(skip_serializing_if = "is_zero")]
    pub more_files: u32,
    /// The last tests HoneyPot saw it run.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tests: Option<TestResult>,
}

fn is_zero(count: &u32) -> bool {
    *count == 0
}

impl HandBack {
    /// Most lines of `done`, `left` and `risks`.
    pub const MAX_LINES: usize = 3;
    /// Longest line, in characters.
    pub const MAX_CHARS: usize = 240;

    /// The agent said something itself.
    pub fn is_told(&self) -> bool {
        !(self.done.is_empty() && self.left.is_empty() && self.risks.is_empty())
    }

    /// Trims its lines and drops the empty ones; says what is wrong with them.
    pub fn checked(mut self) -> Result<Self, String> {
        let lists = [
            ("done", &mut self.done),
            ("left", &mut self.left),
            ("risks", &mut self.risks),
        ];
        for (name, lines) in lists {
            *lines = lines
                .iter()
                .flat_map(|l| l.lines())
                .map(|l| l.trim().to_owned())
                .filter(|l| !l.is_empty())
                .collect();
            if lines.len() > Self::MAX_LINES {
                return Err(format!("`{name}` holds {} lines at most", Self::MAX_LINES));
            }
            if lines.iter().any(|l| l.chars().count() > Self::MAX_CHARS) {
                return Err(format!(
                    "a line of `{name}` is longer than {} characters: say it shorter",
                    Self::MAX_CHARS
                ));
            }
        }
        Ok(self)
    }
}

/// What the human does of a failed agent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TeamChoice {
    /// It goes on where it stopped.
    Restart,
    /// Its supervisor takes care of it. Never for the supervisor itself.
    LetSupervisor,
    /// What it had left will not be done. For the supervisor: HoneyPot unites the work.
    WithoutIt,
}

/// One version of a file, and who wrote it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileVersion {
    /// Running id of the agent; `None`: the code of the run, whoever wrote it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
    /// Commit that holds it. The file may be absent from it: this side deleted it.
    pub rev: String,
}

/// Two versions of one file that Git cannot unite.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Versions {
    /// The request the human answers.
    pub request: RequestId,
    pub repo: String,
    pub path: String,
    /// The worktree that is being merged.
    pub worktree: String,
    /// What the run already has.
    pub left: FileVersion,
    /// What the worktree brings.
    pub right: FileVersion,
    /// The commit both come from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base: Option<String>,
    /// No supervisor can unite them: the human does, or keeps one.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub alone: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "keep", rename_all = "snake_case")]
pub enum VersionChoice {
    Left,
    Right,
    /// The human united them in this blob.
    United {
        blob: String,
    },
    /// What the supervisor must keep, in the words of the human.
    Say {
        text: String,
    },
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::event::ExecutionEvent;

    #[test]
    fn it_reads_back_what_it_writes() {
        let event = ExecutionEvent::Team(TeamEvent::HandedBack {
            agent: "dev-2".into(),
            hand_back: HandBack {
                done: vec!["42 texts".into()],
                ..HandBack::default()
            },
        });
        let raw = serde_json::to_value(&event).unwrap();
        let expected = json!({
            "type": "team", "what": "handed_back", "agent": "dev-2", "done": ["42 texts"]
        });
        assert_eq!(raw, expected);
        assert_eq!(
            serde_json::from_value::<ExecutionEvent>(raw).unwrap(),
            event
        );
    }

    #[test]
    fn a_hand_back_stays_short() {
        let of = |done: &[&str]| {
            let done = done.iter().map(|s| (*s).to_owned()).collect();
            let given = HandBack {
                done,
                ..HandBack::default()
            };
            given.checked().map(|h| h.done)
        };
        assert_eq!(of(&["  a ", "", "b\nc"]).unwrap(), ["a", "b", "c"]);
        assert!(of(&["a", "b", "c\nd"]).unwrap_err().contains("3 lines"));
        assert!(of(&[&"x".repeat(241)]).is_err());
    }
}
