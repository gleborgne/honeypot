//! The memory of a project (spec §11).
//!
//! The facts the user keeps are Markdown files in the home folder of the project, one per fact:
//! they can be read, edited by hand and versioned. What the agents propose and the shared files
//! are live state: they stay in the data folder.

use std::io;
use std::path::{Path, PathBuf};

use honeypot_core::project_memory::{Fact, FactProposal, ProjectMemory, SharedFile};
use honeypot_core::{ProjectId, TaskId};
use jiff::Timestamp;

use crate::{DataLayout, read_json, write_json};

/// Longest name of a fact file made from its words.
const MAX_STEM: usize = 48;

/// Where the memory of one project is.
#[derive(Debug, Clone)]
pub struct MemoryStore {
    facts: PathBuf,
    proposals: PathBuf,
    files: PathBuf,
}

/// What an agent proposes to remember.
#[derive(Debug, Clone)]
pub struct NewProposal {
    pub text: String,
    pub author: String,
    pub task: Option<TaskId>,
    pub task_title: String,
}

impl MemoryStore {
    /// `home` is the folder of the project in the root folder.
    pub fn new(layout: &DataLayout, project: &ProjectId, home: &Path) -> Self {
        let live = layout.project_dir(project);
        Self {
            facts: home.join("memory"),
            proposals: live.join("memory-proposals.json"),
            files: layout.project_files(project),
        }
    }

    pub fn files_dir(&self) -> &Path {
        &self.files
    }

    pub fn read(&self) -> io::Result<ProjectMemory> {
        let mut proposals = self.proposals()?;
        proposals.retain(|p| !p.refused);
        Ok(ProjectMemory {
            facts: self.facts()?,
            proposals,
            files: self.files()?,
        })
    }

    /// The oldest first; those without a date go first.
    pub fn facts(&self) -> io::Result<Vec<Fact>> {
        let mut facts = Vec::new();
        for path in listed(&self.facts)? {
            let Some(id) = path.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            let Some(id) = id.strip_suffix(".md") else {
                continue;
            };
            let fact = parse(id, &std::fs::read_to_string(&path)?);
            if !fact.text.is_empty() {
                facts.push(fact);
            }
        }
        facts.sort_by(|a, b| (a.at, &a.id).cmp(&(b.at, &b.id)));
        Ok(facts)
    }

    /// Writes a new fact in a file named after its first words.
    pub fn add_fact(&self, text: &str, author: Option<String>, at: Timestamp) -> io::Result<Fact> {
        let base = stem(text);
        let mut id = base.clone();
        let mut number = 2;
        while self.fact_file(&id).exists() {
            id = format!("{base}-{number}");
            number += 1;
        }
        let fact = Fact {
            id,
            text: text.trim().to_owned(),
            author,
            at: Some(at),
        };
        self.write(&fact)?;
        Ok(fact)
    }

    /// `None`: there is no such fact. Its author and its date stay.
    pub fn edit_fact(&self, id: &str, text: &str) -> io::Result<Option<Fact>> {
        let Some(mut fact) = self.facts()?.into_iter().find(|f| f.id == id) else {
            return Ok(None);
        };
        fact.text = text.trim().to_owned();
        self.write(&fact)?;
        Ok(Some(fact))
    }

    /// `false`: there was no such fact.
    pub fn delete_fact(&self, id: &str) -> io::Result<bool> {
        // Only a name the folder really holds: `id` comes from outside.
        if !self.facts()?.iter().any(|f| f.id == id) {
            return Ok(false);
        }
        std::fs::remove_file(self.fact_file(id))?;
        Ok(true)
    }

    fn fact_file(&self, id: &str) -> PathBuf {
        self.facts.join(format!("{id}.md"))
    }

    fn write(&self, fact: &Fact) -> io::Result<()> {
        std::fs::create_dir_all(&self.facts)?;
        let path = self.fact_file(&fact.id);
        let temp = path.with_extension("md.tmp");
        std::fs::write(&temp, render(fact))?;
        std::fs::rename(&temp, path)
    }

    /// Every proposal, the refused ones too. A file that does not read is an error: writing over
    /// it would lose them.
    pub fn proposals(&self) -> io::Result<Vec<FactProposal>> {
        Ok(read_json(&self.proposals)?.unwrap_or_default())
    }

    pub fn propose(&self, new: NewProposal, at: Timestamp) -> io::Result<FactProposal> {
        let mut all = self.proposals()?;
        let number = all.iter().filter_map(|p| p.id.parse::<u64>().ok()).max();
        let proposal = FactProposal {
            id: (number.unwrap_or(0) + 1).to_string(),
            text: new.text.trim().to_owned(),
            author: new.author,
            at,
            task: new.task,
            task_title: new.task_title,
            refused: false,
        };
        all.push(proposal.clone());
        write_json(&self.proposals, &all)?;
        Ok(proposal)
    }

    /// Refuses a proposal, or takes the refusal back. `false`: there is no such proposal.
    pub fn refuse(&self, id: &str, refused: bool) -> io::Result<bool> {
        let mut all = self.proposals()?;
        let Some(found) = all.iter_mut().find(|p| p.id == id) else {
            return Ok(false);
        };
        found.refused = refused;
        write_json(&self.proposals, &all)?;
        Ok(true)
    }

    /// Makes a fact of a proposal. `None`: there is no such proposal.
    pub fn keep(&self, id: &str, text: Option<&str>, at: Timestamp) -> io::Result<Option<Fact>> {
        let mut all = self.proposals()?;
        let Some(ix) = all.iter().position(|p| p.id == id) else {
            return Ok(None);
        };
        let proposal = all.remove(ix);
        let text = text.unwrap_or(&proposal.text);
        let fact = self.add_fact(text, Some(proposal.author.clone()), at)?;
        write_json(&self.proposals, &all)?;
        Ok(Some(fact))
    }

    pub fn files(&self) -> io::Result<Vec<SharedFile>> {
        let mut files = Vec::new();
        for path in listed(&self.files)? {
            if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
                files.push(SharedFile {
                    name: name.to_owned(),
                    size: path.metadata()?.len(),
                });
            }
        }
        files.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(files)
    }

    /// `name` is the name of a file, already checked: never a path.
    pub fn add_file(&self, name: &str, bytes: &[u8]) -> io::Result<SharedFile> {
        std::fs::create_dir_all(&self.files)?;
        std::fs::write(self.files.join(name), bytes)?;
        Ok(SharedFile {
            name: name.to_owned(),
            size: bytes.len() as u64,
        })
    }

    /// `false`: there was no such file.
    pub fn delete_file(&self, name: &str) -> io::Result<bool> {
        if !self.files()?.iter().any(|f| f.name == name) {
            return Ok(false);
        }
        std::fs::remove_file(self.files.join(name))?;
        Ok(true)
    }
}

/// The files of a folder that may not exist.
fn listed(dir: &Path) -> io::Result<Vec<PathBuf>> {
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e),
    };
    let mut out = Vec::new();
    for entry in entries {
        let path = entry?.path();
        if path.is_file() {
            out.push(path);
        }
    }
    Ok(out)
}

/// A file name made from the first words of a fact.
fn stem(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars().flat_map(char::to_lowercase) {
        let c = match c {
            'à' | 'â' | 'ä' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'î' | 'ï' => 'i',
            'ô' | 'ö' => 'o',
            'ù' | 'û' | 'ü' => 'u',
            'ç' => 'c',
            c => c,
        };
        if c.is_ascii_alphanumeric() {
            out.push(c);
        } else if !out.is_empty() && !out.ends_with('-') {
            if out.len() >= MAX_STEM - 8 {
                break;
            }
            out.push('-');
        }
        if out.len() >= MAX_STEM {
            break;
        }
    }
    let out = out.trim_end_matches('-');
    if out.is_empty() {
        "fact".to_owned()
    } else {
        // `con.md` and the like cannot be a file on Windows.
        format!("fact-{out}")
    }
}

fn render(fact: &Fact) -> String {
    let mut out = String::from("---\n");
    if let Some(author) = &fact.author {
        let author = author.replace(['\r', '\n'], " ");
        out.push_str(&format!("author: {author}\n"));
    }
    if let Some(at) = fact.at {
        out.push_str(&format!("validated_at: {at}\n"));
    }
    out.push_str(&format!("---\n\n{}\n", fact.text));
    out
}

/// A file written by hand may have no header, or lines we do not know.
fn parse(id: &str, text: &str) -> Fact {
    let text = text.trim_start_matches('\u{feff}').replace("\r\n", "\n");
    let mut fact = Fact {
        id: id.to_owned(),
        text: text.trim().to_owned(),
        author: None,
        at: None,
    };
    let Some((header, body)) = text
        .strip_prefix("---\n")
        .and_then(|rest| rest.split_once("---\n"))
    else {
        return fact;
    };
    for line in header.lines() {
        let Some((key, value)) = line.split_once(':') else {
            continue;
        };
        let value = value.trim();
        match key.trim() {
            "author" if !value.is_empty() => fact.author = Some(value.to_owned()),
            "validated_at" => fact.at = value.parse().ok(),
            _ => {}
        }
    }
    fact.text = body.trim().to_owned();
    fact
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store(dir: &Path) -> MemoryStore {
        MemoryStore::new(
            &DataLayout::new(dir.join("data")),
            &ProjectId::from("p"),
            &dir.join("home"),
        )
    }

    fn at(text: &str) -> Timestamp {
        text.parse().unwrap()
    }

    fn new(text: &str) -> NewProposal {
        NewProposal {
            text: text.into(),
            author: "dev".into(),
            task: Some(TaskId::from("t1")),
            task_title: "Faster".into(),
        }
    }

    #[test]
    fn a_fact_is_a_file_one_can_read_and_edit_by_hand() {
        let dir = tempfile::tempdir().unwrap();
        let s = store(dir.path());
        assert_eq!(s.read().unwrap(), ProjectMemory::default());
        let made = s
            .add_fact(
                " Pas de base : tout est écrit. ",
                None,
                at("2026-12-01T08:00:00Z"),
            )
            .unwrap();
        assert_eq!(made.id, "fact-pas-de-base-tout-est-ecrit");
        let again = s
            .add_fact(
                "Pas de base, tout est écrit",
                Some("dev".into()),
                at("2026-12-02T08:00:00Z"),
            )
            .unwrap();
        assert_eq!(again.id, "fact-pas-de-base-tout-est-ecrit-2");
        assert_eq!(s.facts().unwrap(), [made.clone(), again.clone()]);

        let folder = dir.path().join("home/memory");
        std::fs::write(folder.join("hand.md"), "Written by hand.\r\n").unwrap();
        assert_eq!(s.facts().unwrap()[0].text, "Written by hand.");
        s.edit_fact(&again.id, "New words").unwrap().unwrap();
        let edited = s.facts().unwrap().pop().unwrap();
        assert_eq!(
            (edited.text.as_str(), edited.author),
            ("New words", Some("dev".into()))
        );
        assert!(s.delete_fact("hand").unwrap());
        assert!(!s.delete_fact("../../data/x").unwrap());
        assert!(s.edit_fact("gone", "x").unwrap().is_none());
    }

    #[test]
    fn a_proposal_waits_is_kept_or_refused() {
        let dir = tempfile::tempdir().unwrap();
        let s = store(dir.path());
        let now = at("2026-12-01T08:00:00Z");
        let first = s.propose(new("One"), now).unwrap();
        let second = s.propose(new("Two"), now).unwrap();
        assert!(s.refuse(&first.id, true).unwrap());
        assert_eq!(s.read().unwrap().proposals, std::slice::from_ref(&second));
        assert!(s.refuse(&first.id, false).unwrap());
        assert_eq!(s.read().unwrap().proposals.len(), 2);
        let fact = s
            .keep(&second.id, Some("Two, better"), now)
            .unwrap()
            .unwrap();
        assert_eq!(
            (fact.text.as_str(), fact.author.as_deref()),
            ("Two, better", Some("dev"))
        );
        assert!(s.keep(&second.id, None, now).unwrap().is_none());
        assert_eq!(s.read().unwrap().facts.len(), 1);
    }

    #[test]
    fn files_are_added_listed_and_deleted() {
        let dir = tempfile::tempdir().unwrap();
        let s = store(dir.path());
        s.add_file("charter.md", b"abc").unwrap();
        assert_eq!(s.files().unwrap()[0].size, 3);
        assert!(!s.delete_file("../memory-proposals.json").unwrap());
        assert!(s.delete_file("charter.md").unwrap());
        assert!(s.files().unwrap().is_empty());
    }
}
