//! A new, working root folder (spec §4): what `honeypot init` and the desktop onboarding write.
//!
//! ```text
//! <root>/
//!   agents/chat.yaml                  ← agent of the free chats (§9)
//!   agents/dev.yaml                   ← a developer agent
//!   orchestrations/dev-review.yaml    ← dev, then a human review of the diff
//!   projects/                          ← one folder per project
//!   schemas/*.schema.json             ← editor autocompletion for the files above
//! ```
//!
//! The scaffold never overwrites anything: when one of these files already exists, nothing is
//! written and [`ScaffoldError::Exists`] names it. The result passes `honeypot validate`
//! (a test checks it).

use std::path::{Path, PathBuf};

use crate::loader::PROJECTS_DIR;
use crate::schema;

/// Why a root folder could not be created.
#[derive(Debug, thiserror::Error)]
pub enum ScaffoldError {
    /// The path exists and is a file.
    #[error("{0} is a file, not a folder")]
    NotADirectory(PathBuf),
    /// A file the scaffold would write is already there (nothing was written).
    #[error("{0} already exists")]
    Exists(PathBuf),
    #[error("cannot write {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
}

const CHAT_AGENT: &str = "\
# yaml-language-server: $schema=../schemas/agent.schema.json
# Agent of the free chats (§9). It starts in the project's home folder.
name: chat
harness: claude
model: sonnet
instructions: |
  You help the user think about their project: answer questions, read the code,
  draft plans and tasks. Ask before changing files outside the home folder.
permissions:
  edit_files: workspace
  run_commands: ask
  network: ask
  delete_files: ask
  git_push: deny
";

const DEV_AGENT: &str = "\
# yaml-language-server: $schema=../schemas/agent.schema.json
# A developer agent. Orchestrations call it by its name.
name: dev
harness: claude
model: sonnet
effort: medium
instructions: |
  You are a developer. Read task.md, implement it in the repositories of the project,
  run the tests, then write a short summary of what you changed in summary.md.
permissions:
  edit_files: workspace
  run_commands: ask
  network: ask
  delete_files: ask
  git_push: deny
";

const DEV_REVIEW_ORCHESTRATION: &str = "\
# yaml-language-server: $schema=../schemas/orchestration.schema.json
# The simplest useful flow: the dev agent works, then you review the diff.
name: dev-review
steps:
  - id: implementation
    type: agent
    agent: dev
    input: task.md
    output: summary.md
  - id: human-review
    type: human_gate
    kind: review
    show: [summary.md, execution.diff]
    on_reject: { goto: implementation }
";

/// The files of a new root folder, as `(relative path, content)`.
fn files() -> Vec<(PathBuf, String)> {
    let mut files = vec![
        (Path::new("agents").join("chat.yaml"), CHAT_AGENT.to_owned()),
        (Path::new("agents").join("dev.yaml"), DEV_AGENT.to_owned()),
        (
            Path::new("orchestrations").join("dev-review.yaml"),
            DEV_REVIEW_ORCHESTRATION.to_owned(),
        ),
    ];
    for (name, value) in schema::all() {
        files.push((Path::new("schemas").join(name), schema::render(&value)));
    }
    files
}

/// Creates a root folder at `root` (the folder itself is created when missing; it may already
/// hold other files). Returns the files written. Writes nothing when one of them exists.
pub fn scaffold_root(root: &Path) -> Result<Vec<PathBuf>, ScaffoldError> {
    if root.exists() && !root.is_dir() {
        return Err(ScaffoldError::NotADirectory(root.to_path_buf()));
    }
    let files = files();
    if let Some((existing, _)) = files.iter().find(|(path, _)| root.join(path).exists()) {
        return Err(ScaffoldError::Exists(root.join(existing)));
    }
    let io = |path: &Path| {
        let path = path.to_path_buf();
        move |source| ScaffoldError::Io { path, source }
    };
    let projects = root.join(PROJECTS_DIR);
    std::fs::create_dir_all(&projects).map_err(io(&projects))?;
    let mut written = Vec::with_capacity(files.len());
    for (relative, content) in files {
        let path = root.join(relative);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(io(parent))?;
        }
        std::fs::write(&path, content).map_err(io(&path))?;
        written.push(path);
    }
    Ok(written)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Severity, load_root, validate::validate};

    #[test]
    fn a_scaffolded_root_passes_validation() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("HoneyPot");
        let written = scaffold_root(&root).unwrap();
        assert!(written.iter().all(|p| p.is_file()));
        assert!(root.join("projects").is_dir());

        let mut catalog = load_root(&root);
        validate(&mut catalog);
        let problems: Vec<String> = catalog
            .diagnostics
            .iter()
            .filter(|d| d.severity == Severity::Error)
            .map(ToString::to_string)
            .collect();
        assert!(problems.is_empty(), "{problems:?}");
        assert!(catalog.agents.contains_key("chat"));
        assert!(catalog.agents.contains_key("dev"));
        assert!(catalog.orchestrations.contains_key("dev-review"));
    }

    #[test]
    fn nothing_is_overwritten() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("agents")).unwrap();
        std::fs::write(dir.path().join("agents/dev.yaml"), "mine").unwrap();
        let error = scaffold_root(dir.path()).unwrap_err();
        assert!(matches!(error, ScaffoldError::Exists(p) if p.ends_with("dev.yaml")));
        assert!(!dir.path().join("agents/chat.yaml").exists());
        assert_eq!(
            std::fs::read_to_string(dir.path().join("agents/dev.yaml")).unwrap(),
            "mine"
        );
    }

    #[test]
    fn a_file_is_not_a_root() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("file.txt");
        std::fs::write(&file, "").unwrap();
        assert!(matches!(
            scaffold_root(&file),
            Err(ScaffoldError::NotADirectory(_))
        ));
    }
}
