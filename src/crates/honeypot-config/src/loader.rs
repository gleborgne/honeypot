//! Reading the root folder.
//!
//! An unreadable file does not block the rest: it produces a [`Diagnostic`] and loading continues.
//! The app can thus show all errors at once.

use std::collections::BTreeMap;
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};

use serde::de::DeserializeOwned;

use crate::model::{AgentDef, Orchestration, ProjectConfig};

/// Name of the projects folder inside the root folder.
pub const PROJECTS_DIR: &str = "projects";
/// Name of a project's config file.
pub const PROJECT_FILE: &str = "project.yaml";
/// Name of the skills folder (root folder and project home folders).
pub const SKILLS_DIR: &str = "skills";
/// File that makes a folder of `skills/` a skill.
pub const SKILL_FILE: &str = "SKILL.md";

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Severity {
    Warning,
    Error,
}

/// A problem found in the configuration.
///
/// A diagnostic is **structured**: it carries a message `key` of the shared catalogue
/// (`config.diag.*`, see `honeypot-i18n`) and its `args`. It is rendered in a locale only at
/// display time ([`Diagnostic::message`], [`Diagnostic::message_in`], [`fmt::Display`]), so any
/// front end (CLI, desktop UI) can show it in the user's language.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diagnostic {
    pub severity: Severity,
    pub path: PathBuf,
    /// Catalogue key, e.g. `config.diag.unknown_agent`.
    pub key: &'static str,
    /// Named arguments of the message, e.g. `[("name", "dev")]`.
    pub args: Vec<(&'static str, String)>,
}

impl Diagnostic {
    pub fn error(path: impl Into<PathBuf>, key: &'static str) -> Self {
        Self::new(Severity::Error, path, key)
    }

    pub fn warning(path: impl Into<PathBuf>, key: &'static str) -> Self {
        Self::new(Severity::Warning, path, key)
    }

    fn new(severity: Severity, path: impl Into<PathBuf>, key: &'static str) -> Self {
        Self {
            severity,
            path: path.into(),
            key,
            args: Vec::new(),
        }
    }

    /// Adds a named argument (a `%{name}` placeholder of the catalogue message).
    #[must_use]
    pub fn arg(mut self, name: &'static str, value: impl ToString) -> Self {
        self.args.push((name, value.to_string()));
        self
    }

    /// The message rendered in the current locale.
    pub fn message(&self) -> String {
        self.message_in(&honeypot_i18n::current_locale())
    }

    /// The message rendered in an explicit locale (`"en"`, `"fr"`).
    pub fn message_in(&self, locale: &str) -> String {
        let args: Vec<(&str, String)> = self.args.iter().map(|(k, v)| (*k, v.clone())).collect();
        diagnostic_text(locale, self.key, &args)
    }
}

/// Renders a diagnostic `key` and its `args` in `locale`. The English text of the YAML reader
/// (`config.diag.read_error`) is translated too ([`crate::serde_text`]).
pub fn diagnostic_text(locale: &str, key: &str, args: &[(&str, String)]) -> String {
    if key == "config.diag.read_error"
        && let Some((_, detail)) = args.iter().find(|(name, _)| *name == "detail")
    {
        return crate::serde_text::read_error_text(locale, detail);
    }
    honeypot_i18n::translate_in(locale, key, args)
}

impl fmt::Display for Diagnostic {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let level = match self.severity {
            Severity::Warning => honeypot_i18n::t!("config.severity.warning"),
            Severity::Error => honeypot_i18n::t!("config.severity.error"),
        };
        write!(f, "{level}: {}: {}", self.path.display(), self.message())
    }
}

/// A value read from a file, with its path (for error messages).
#[derive(Debug, Clone)]
pub struct ConfigFile<T> {
    pub path: PathBuf,
    pub value: T,
}

/// A project: its home folder, its config and its local overrides.
#[derive(Debug, Clone)]
pub struct ProjectEntry {
    pub home_dir: PathBuf,
    pub config: ConfigFile<ProjectConfig>,
    pub agents: BTreeMap<String, ConfigFile<AgentDef>>,
    pub orchestrations: BTreeMap<String, ConfigFile<Orchestration>>,
    /// Skills of the project (`skills/<name>/SKILL.md`), by folder name.
    pub skills: BTreeMap<String, Skill>,
}

/// A skill: a folder holding a `SKILL.md` (and any file it refers to). Its name is the
/// folder's name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Skill {
    pub name: String,
    /// The skill folder (the one that holds `SKILL.md`).
    pub dir: PathBuf,
}

/// Everything that was read from the root folder.
#[derive(Debug, Clone, Default)]
pub struct Catalog {
    pub root: PathBuf,
    pub agents: BTreeMap<String, ConfigFile<AgentDef>>,
    pub orchestrations: BTreeMap<String, ConfigFile<Orchestration>>,
    /// Shared skills (`skills/<name>/SKILL.md`), by folder name.
    pub skills: BTreeMap<String, Skill>,
    /// Key = name of the project's folder.
    pub projects: BTreeMap<String, ProjectEntry>,
    pub diagnostics: Vec<Diagnostic>,
}

impl Catalog {
    pub fn has_errors(&self) -> bool {
        self.diagnostics
            .iter()
            .any(|d| d.severity == Severity::Error)
    }

    /// Agents visible from a project: those of the root, replaced by the project's own
    /// when the name is the same. `None` = root view only.
    pub fn agents_for(&self, project: Option<&str>) -> BTreeMap<&str, &ConfigFile<AgentDef>> {
        let mut out: BTreeMap<&str, _> = self.agents.iter().map(|(k, v)| (k.as_str(), v)).collect();
        if let Some(p) = project.and_then(|p| self.projects.get(p)) {
            out.extend(p.agents.iter().map(|(k, v)| (k.as_str(), v)));
        }
        out
    }

    /// Skills visible from a project: those of the root, replaced by the project's own when
    /// the name is the same (same rule as [`Self::agents_for`]).
    pub fn skills_for(&self, project: Option<&str>) -> BTreeMap<&str, &Skill> {
        let mut out: BTreeMap<&str, _> = self.skills.iter().map(|(k, v)| (k.as_str(), v)).collect();
        if let Some(p) = project.and_then(|p| self.projects.get(p)) {
            out.extend(p.skills.iter().map(|(k, v)| (k.as_str(), v)));
        }
        out
    }

    /// Orchestrations visible from a project (same rule as [`Self::agents_for`]).
    pub fn orchestrations_for(
        &self,
        project: Option<&str>,
    ) -> BTreeMap<&str, &ConfigFile<Orchestration>> {
        let mut out: BTreeMap<&str, _> = self
            .orchestrations
            .iter()
            .map(|(k, v)| (k.as_str(), v))
            .collect();
        if let Some(p) = project.and_then(|p| self.projects.get(p)) {
            out.extend(p.orchestrations.iter().map(|(k, v)| (k.as_str(), v)));
        }
        out
    }
}

/// Reads the whole root folder. Only checks the shape of the files:
/// the consistency rules are in [`crate::validate`].
pub fn load_root(root: impl AsRef<Path>) -> Catalog {
    let root = root.as_ref().to_path_buf();
    let mut diagnostics = Vec::new();

    if !root.is_dir() {
        diagnostics.push(Diagnostic::error(&root, "config.diag.root_missing"));
        return Catalog {
            root,
            diagnostics,
            ..Default::default()
        };
    }

    let agents = load_named_dir(&root.join("agents"), &mut diagnostics, |a: &AgentDef| {
        &a.name
    });
    let orchestrations = load_named_dir(
        &root.join("orchestrations"),
        &mut diagnostics,
        |o: &Orchestration| &o.name,
    );
    let skills = load_skills(&root.join(SKILLS_DIR), &mut diagnostics);
    let projects = load_projects(&root.join(PROJECTS_DIR), &mut diagnostics);

    Catalog {
        root,
        agents,
        orchestrations,
        skills,
        projects,
        diagnostics,
    }
}

fn load_projects(dir: &Path, diagnostics: &mut Vec<Diagnostic>) -> BTreeMap<String, ProjectEntry> {
    let mut out = BTreeMap::new();
    for home_dir in list_entries(dir, diagnostics, |p| p.is_dir()) {
        let Some(key) = home_dir
            .file_name()
            .and_then(|n| n.to_str())
            .map(str::to_owned)
        else {
            continue;
        };
        let file = home_dir.join(PROJECT_FILE);
        if !file.is_file() {
            diagnostics.push(
                Diagnostic::warning(&home_dir, "config.diag.project_file_missing")
                    .arg("file", PROJECT_FILE),
            );
            continue;
        }
        let Some(config) = read_yaml::<ProjectConfig>(&file, diagnostics) else {
            continue;
        };
        let agents = load_named_dir(&home_dir.join("agents"), diagnostics, |a: &AgentDef| {
            &a.name
        });
        let orchestrations = load_named_dir(
            &home_dir.join("orchestrations"),
            diagnostics,
            |o: &Orchestration| &o.name,
        );
        let skills = load_skills(&home_dir.join(SKILLS_DIR), diagnostics);
        out.insert(
            key,
            ProjectEntry {
                home_dir,
                config: ConfigFile {
                    path: file,
                    value: config,
                },
                agents,
                orchestrations,
                skills,
            },
        );
    }
    out
}

/// Reads every `*.yaml` / `*.yml` of a folder. The name comes from the `name` field.
fn load_named_dir<T: DeserializeOwned>(
    dir: &Path,
    diagnostics: &mut Vec<Diagnostic>,
    name_of: impl Fn(&T) -> &String,
) -> BTreeMap<String, ConfigFile<T>> {
    let mut out: BTreeMap<String, ConfigFile<T>> = BTreeMap::new();
    for path in list_entries(dir, diagnostics, is_yaml) {
        let Some(value) = read_yaml::<T>(&path, diagnostics) else {
            continue;
        };
        let name = name_of(&value).clone();
        if let Some(existing) = out.get(&name) {
            diagnostics.push(
                Diagnostic::error(&path, "config.diag.name_taken")
                    .arg("name", &name)
                    .arg("other", existing.path.display()),
            );
            continue;
        }
        out.insert(name, ConfigFile { path, value });
    }
    out
}

/// Reads a `skills/` folder: every sub-folder holding a `SKILL.md` is a skill. A sub-folder
/// without one is reported (warning) and left out.
fn load_skills(dir: &Path, diagnostics: &mut Vec<Diagnostic>) -> BTreeMap<String, Skill> {
    let mut out = BTreeMap::new();
    for skill_dir in list_entries(dir, diagnostics, |p| p.is_dir()) {
        let Some(name) = skill_dir
            .file_name()
            .and_then(|n| n.to_str())
            .map(str::to_owned)
        else {
            continue;
        };
        if !skill_dir.join(SKILL_FILE).is_file() {
            diagnostics.push(
                Diagnostic::warning(&skill_dir, "config.diag.skill_file_missing")
                    .arg("file", SKILL_FILE),
            );
            continue;
        }
        out.insert(
            name.clone(),
            Skill {
                name,
                dir: skill_dir,
            },
        );
    }
    out
}

fn is_yaml(path: &Path) -> bool {
    path.is_file()
        && matches!(
            path.extension().and_then(|e| e.to_str()),
            Some("yaml" | "yml")
        )
}

/// Entries of a folder, sorted (stable order across machines). Missing folder = empty.
fn list_entries(
    dir: &Path,
    diagnostics: &mut Vec<Diagnostic>,
    keep: impl Fn(&Path) -> bool,
) -> Vec<PathBuf> {
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Vec::new(),
        Err(e) => {
            diagnostics.push(Diagnostic::error(dir, "config.diag.read_error").arg("detail", e));
            return Vec::new();
        }
    };
    let mut paths: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| keep(p))
        .collect();
    paths.sort();
    paths
}

fn read_yaml<T: DeserializeOwned>(path: &Path, diagnostics: &mut Vec<Diagnostic>) -> Option<T> {
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) => {
            diagnostics.push(Diagnostic::error(path, "config.diag.read_error").arg("detail", e));
            return None;
        }
    };
    match serde_yaml_ng::from_str(&text) {
        Ok(value) => Some(value),
        Err(e) => {
            diagnostics.push(Diagnostic::error(path, "config.diag.read_error").arg("detail", e));
            None
        }
    }
}
