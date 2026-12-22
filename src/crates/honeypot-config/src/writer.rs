//! Writing the root folder from the app: projects, agents, orchestrations, `AGENTS.md`, learned
//! permissions.
//!
//! The YAML files stay the source of truth: the app edits them in place, the way a person with a
//! text editor would. Every write follows the same rules:
//!
//! - **Atomic**: the new content goes to a temporary file of the same folder, which is then
//!   renamed over the target. A reader (the root watcher, OneDrive, an editor) sees the old file
//!   or the new one, never half of it. A rename refused for a moment (a sync client holding the
//!   file) is retried.
//! - **Validated first**: the candidate is parsed, then checked with [`crate::validate`] against
//!   the catalog with the candidate in place. An error refuses the write with structured
//!   diagnostics ([`Located`]: message key, arguments, line and column when known).
//! - **Optimistic concurrency**: a read returns a content hash ([`content_hash`]); a write gives
//!   the hash it started from and is refused ([`WriteError::Conflict`]) when the file changed.
//! - **Header kept**: the `# yaml-language-server: $schema=` line is kept; new files get one that
//!   points to `<root>/schemas/`, which [`ensure_schemas`] fills with the published schemas.
//! - **Comments kept where practical**: a structured edit of an existing file (project, agent)
//!   is a targeted patch of the top-level keys that changed ([`render_document`]). The other
//!   keys keep their exact text, comments included. Comments *inside* a changed key's block are
//!   lost, and so are all comments when the file has a shape the patcher does not handle (flow
//!   style, several documents): then the whole file is rewritten, only its leading comment lines
//!   (header) kept. Orchestrations are edited as raw text: nothing is lost.

mod agents;
mod check;
mod error;
mod files;
mod header;
mod orchestrations;
mod permissions;
mod projects;
mod render;

use std::path::{Path, PathBuf};

use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::loader::{Catalog, Diagnostic, PROJECT_FILE, PROJECTS_DIR};

pub use agents::NewAgent;
pub use check::{Candidate, check_candidate, parse_text};
pub use error::{Located, WriteError};
pub use files::{
    FileText, check_unchanged, content_hash, is_valid_name, read_text, remove_file, slugify,
    write_atomic,
};
pub use header::{ensure_schemas, schema_header, with_header};
pub use orchestrations::NewOrchestration;
pub use permissions::{PERMISSION_CATEGORIES, policy_field_mut, revoke_rule};
pub use render::render_document;

/// First characters of the line that tells YAML editors which JSON schema applies.
pub const SCHEMA_HEADER: &str = "# yaml-language-server: $schema=";
/// Folder of the root folder holding the published JSON schemas (written by [`ensure_schemas`]).
pub const SCHEMAS_DIR: &str = "schemas";
/// Folder of agent definitions (root folder and project home folders).
pub const AGENTS_DIR: &str = "agents";
/// Folder of orchestrations (root folder and project home folders).
pub const ORCHESTRATIONS_DIR: &str = "orchestrations";
/// The project's system prompt, in its home folder (spec §4).
pub const PROJECT_PROMPT_FILE: &str = "AGENTS.md";

/// The three kinds of YAML files of the root folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileKind {
    Agent,
    Orchestration,
    Project,
}

impl FileKind {
    /// File name of the JSON schema of this kind (see [`crate::schema::all`]).
    pub fn schema_file(self) -> &'static str {
        match self {
            Self::Agent => "agent.schema.json",
            Self::Orchestration => "orchestration.schema.json",
            Self::Project => "project.schema.json",
        }
    }
}

/// A successful write.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Saved {
    pub path: PathBuf,
    /// Hash of the new content (the `expected` of the next write).
    pub hash: String,
    /// Warnings of the validation (errors refuse the write).
    pub warnings: Vec<Located>,
}

/// Writes the files of one root folder, checked against its current catalog.
///
/// The caller serializes writes (one writer at a time) and reloads the catalog after each one.
/// `project` arguments are the **location** of a file (`None` = root level), not a view.
pub struct RootWriter<'a> {
    pub root: &'a Path,
    pub catalog: &'a Catalog,
}

impl<'a> RootWriter<'a> {
    pub fn new(root: &'a Path, catalog: &'a Catalog) -> Self {
        Self { root, catalog }
    }

    // -- paths -----------------------------------------------------------------

    pub fn project_dir(&self, key: &str) -> PathBuf {
        self.root.join(PROJECTS_DIR).join(key)
    }

    pub fn project_file(&self, key: &str) -> PathBuf {
        self.project_dir(key).join(PROJECT_FILE)
    }

    pub fn prompt_file(&self, key: &str) -> PathBuf {
        self.project_dir(key).join(PROJECT_PROMPT_FILE)
    }

    fn scope_dir(&self, project: Option<&str>) -> PathBuf {
        project.map_or_else(|| self.root.to_path_buf(), |p| self.project_dir(p))
    }

    /// Where a new agent file goes.
    pub fn agent_path(&self, project: Option<&str>, name: &str) -> PathBuf {
        self.scope_dir(project)
            .join(AGENTS_DIR)
            .join(format!("{name}.yaml"))
    }

    /// Where a new orchestration file goes.
    pub fn orchestration_path(&self, project: Option<&str>, name: &str) -> PathBuf {
        self.scope_dir(project)
            .join(ORCHESTRATIONS_DIR)
            .join(format!("{name}.yaml"))
    }

    fn require_project(&self, project: Option<&str>) -> Result<(), WriteError> {
        match project {
            Some(p) if !self.catalog.projects.contains_key(p) => {
                Err(WriteError::NotFound(self.project_file(p)))
            }
            _ => Ok(()),
        }
    }

    /// Validates and writes; refuses on any error diagnostic.
    fn commit(
        &self,
        project: Option<&str>,
        path: &Path,
        candidate: &Candidate,
        text: &str,
    ) -> Result<Saved, WriteError> {
        let diagnostics = check_candidate(self.catalog, project, path, candidate, Some(text));
        if diagnostics.iter().any(Located::is_error) {
            return Err(WriteError::Invalid {
                path: path.to_path_buf(),
                diagnostics,
            });
        }
        write_atomic(path, text)?;
        Ok(Saved {
            path: path.to_path_buf(),
            hash: content_hash(text),
            warnings: diagnostics,
        })
    }

    fn header(&self, path: &Path, kind: FileKind) -> Result<String, WriteError> {
        ensure_schemas(self.root)?;
        Ok(schema_header(self.root, path, kind))
    }

    fn render<T>(&self, path: &Path, old: Option<&str>, value: &T) -> Result<String, WriteError>
    where
        T: Serialize + DeserializeOwned + PartialEq,
    {
        render_document(old, value).map_err(|e| WriteError::Invalid {
            path: path.to_path_buf(),
            diagnostics: vec![Located::new(
                Diagnostic::error(path, "config.diag.read_error").arg("detail", e),
            )],
        })
    }

    fn invalid(path: &Path, key: &'static str, args: &[(&'static str, &str)]) -> WriteError {
        let mut diagnostic = Diagnostic::error(path, key);
        for (k, v) in args {
            diagnostic = diagnostic.arg(k, v);
        }
        WriteError::Invalid {
            path: path.to_path_buf(),
            diagnostics: vec![Located::new(diagnostic)],
        }
    }

    /// The new name must be a free file and a free name in its scope.
    fn check_new_name(
        &self,
        project: Option<&str>,
        path: &Path,
        name: &str,
        kind: FileKind,
    ) -> Result<(), WriteError> {
        if path.exists() {
            return Err(WriteError::Exists(path.to_path_buf()));
        }
        match self.name_problem(project, path, name, kind) {
            Some(_) => Err(WriteError::Exists(path.to_path_buf())),
            None => Ok(()),
        }
    }

    /// A file of the same scope, other than `path`, already defines `name`.
    fn name_problem(
        &self,
        project: Option<&str>,
        path: &Path,
        name: &str,
        kind: FileKind,
    ) -> Option<Diagnostic> {
        let other = match (kind, project.and_then(|p| self.catalog.projects.get(p))) {
            (FileKind::Agent, Some(entry)) => entry.agents.get(name).map(|f| &f.path),
            (FileKind::Agent, None) => self.catalog.agents.get(name).map(|f| &f.path),
            (FileKind::Orchestration, Some(entry)) => {
                entry.orchestrations.get(name).map(|f| &f.path)
            }
            (FileKind::Orchestration, None) => {
                self.catalog.orchestrations.get(name).map(|f| &f.path)
            }
            (FileKind::Project, _) => None,
        }?;
        (other != path).then(|| {
            Diagnostic::error(path, "config.diag.name_taken")
                .arg("name", name)
                .arg("other", other.display())
        })
    }
}

#[cfg(test)]
mod tests;
