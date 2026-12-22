//! Parsing and validation of a file about to be written, with positioned diagnostics.

use std::path::Path;

use serde::de::DeserializeOwned;

use super::Located;
use crate::loader::{Catalog, ConfigFile, Diagnostic, ProjectEntry};
use crate::model::{AgentDef, Orchestration, ProjectConfig};
use crate::validate::validate;

/// Parses YAML text into `T`; a failure is one error diagnostic with its line and column.
pub fn parse_text<T: DeserializeOwned>(path: &Path, text: &str) -> Result<T, Located> {
    serde_yaml_ng::from_str(text).map_err(|e| {
        let location = e.location();
        Located {
            diagnostic: Diagnostic::error(path, "config.diag.read_error").arg("detail", &e),
            line: location.as_ref().map(serde_yaml_ng::Location::line),
            column: location.as_ref().map(serde_yaml_ng::Location::column),
        }
    })
}

/// A file about to be written, to check against the catalog.
#[derive(Debug, Clone)]
pub enum Candidate {
    Agent(AgentDef),
    Orchestration(Orchestration),
    Project(ProjectConfig),
}

/// Validates `candidate`, to be written at `path` (inside `project`, or at the root level),
/// against `base` with the candidate in place. Returns the diagnostics about `path` only,
/// positioned in `text` when it is given.
pub fn check_candidate(
    base: &Catalog,
    project: Option<&str>,
    path: &Path,
    candidate: &Candidate,
    text: Option<&str>,
) -> Vec<Located> {
    let mut catalog = base.clone();
    catalog.diagnostics.clear();
    let mut extra = Vec::new();
    match candidate {
        Candidate::Agent(def) => {
            let file = ConfigFile {
                path: path.to_path_buf(),
                value: def.clone(),
            };
            let map = match project.and_then(|p| catalog.projects.get_mut(p)) {
                Some(entry) => &mut entry.agents,
                None => &mut catalog.agents,
            };
            map.retain(|_, f| f.path != path);
            map.insert(def.name.clone(), file);
        }
        Candidate::Orchestration(orch) => {
            let file = ConfigFile {
                path: path.to_path_buf(),
                value: orch.clone(),
            };
            let map = match project.and_then(|p| catalog.projects.get_mut(p)) {
                Some(entry) => &mut entry.orchestrations,
                None => &mut catalog.orchestrations,
            };
            map.retain(|_, f| f.path != path);
            map.insert(orch.name.clone(), file);
        }
        Candidate::Project(config) => {
            let key = project.unwrap_or_default().to_owned();
            let file = ConfigFile {
                path: path.to_path_buf(),
                value: config.clone(),
            };
            match catalog.projects.get_mut(&key) {
                Some(entry) => entry.config = file,
                None => {
                    catalog.projects.insert(
                        key.clone(),
                        ProjectEntry {
                            home_dir: path.parent().unwrap_or(path).to_path_buf(),
                            config: file,
                            agents: Default::default(),
                            orchestrations: Default::default(),
                            skills: Default::default(),
                        },
                    );
                }
            }
            extra = project_checks(&catalog, &key, path, config);
        }
    }
    validate(&mut catalog);
    catalog
        .diagnostics
        .into_iter()
        .chain(extra)
        .filter(|d| d.path == path)
        .map(|d| locate(d, text))
        .collect()
}

/// Checks of `project.yaml` that [`validate`] does not make (it trusts the loader for them).
fn project_checks(
    catalog: &Catalog,
    key: &str,
    path: &Path,
    config: &ProjectConfig,
) -> Vec<Diagnostic> {
    let mut out = Vec::new();
    if config.name.trim().is_empty() {
        out.push(Diagnostic::error(path, "config.diag.empty_field").arg("field", "name"));
    }
    if config.max_agents == Some(0) {
        out.push(Diagnostic::error(path, "config.diag.max_agents_zero"));
    }
    let mut seen = std::collections::BTreeSet::new();
    for repo in &config.repos {
        if repo.name.trim().is_empty() {
            out.push(Diagnostic::error(path, "config.diag.empty_field").arg("field", "repos.name"));
        } else if !seen.insert(repo.name.as_str()) {
            out.push(Diagnostic::error(path, "config.diag.duplicate_repo").arg("name", &repo.name));
        }
        if repo.path.trim().is_empty() {
            out.push(
                Diagnostic::error(path, "config.diag.empty_field")
                    .arg("field", format!("repos.{}.path", repo.name)),
            );
        }
    }
    let agents = catalog.agents_for(Some(key));
    for name in config.agents.keys() {
        if !agents.contains_key(name.as_str()) {
            out.push(
                Diagnostic::warning(path, "config.diag.project_override_unknown_agent")
                    .arg("name", name),
            );
        }
    }
    out
}

/// Positions a diagnostic in `text`. With a step (`id`): the line of the value it names inside
/// that step (`name`, `target`, `repo`, `from`), else the step's `id:` line. Without a step:
/// the first line that uses the value.
pub(super) fn locate(diagnostic: Diagnostic, text: Option<&str>) -> Located {
    let mut located = Located::new(diagnostic);
    let Some(text) = text else {
        return located;
    };
    let arg = |name: &str| {
        located
            .diagnostic
            .args
            .iter()
            .find(|(k, _)| *k == name)
            .map(|(_, v)| v.clone())
    };
    let values: Vec<String> = ["name", "target", "repo", "from"]
        .iter()
        .filter_map(|k| arg(k))
        .collect();
    let in_text = |text: &str| values.iter().find_map(|value| find_token(text, value));
    let position = match arg("id").and_then(|id| find_step(text, &id)) {
        Some((line, column)) => {
            let block = step_block(text, line, column);
            Some(in_text(&block).map_or((line, column), |(l, c)| (line + l - 1, c)))
        }
        None => in_text(text),
    };
    if let Some((line, column)) = position {
        located.line = Some(line);
        located.column = Some(column);
    }
    located
}

/// `(line, column)` of `id: <id>`, 1-based.
fn find_step(text: &str, id: &str) -> Option<(usize, usize)> {
    text.lines().enumerate().find_map(|(n, line)| {
        let trimmed = line.trim_start().trim_start_matches("- ");
        let rest = trimmed.strip_prefix("id:")?;
        let value = rest.trim().trim_matches(['"', '\'']);
        (value == id).then(|| (n + 1, line.len() - trimmed.len() + 1))
    })
}

/// The lines of the step whose `id:` sits at `line`/`column` (1-based): up to the next list
/// item or key at the same or a lower indentation.
fn step_block(text: &str, line: usize, column: usize) -> String {
    // The `- ` of the item is left of the `id:` column when `id` is the item's first key.
    let item_indent = column.saturating_sub(1);
    let mut lines = text.lines().skip(line - 1);
    let mut block: Vec<&str> = lines.next().into_iter().collect();
    for next in lines {
        let indent = next.len() - next.trim_start().len();
        let trimmed = next.trim_start();
        if !trimmed.is_empty() && !trimmed.starts_with('#') && indent < item_indent {
            break;
        }
        block.push(next);
    }
    block.join("\n")
}

/// `(line, column)` of the first use of `token` as a value (not in a comment, not the
/// document's own `name:`), 1-based.
fn find_token(text: &str, token: &str) -> Option<(usize, usize)> {
    if token.is_empty() {
        return None;
    }
    let is_word = |c: char| c.is_alphanumeric() || matches!(c, '-' | '_' | '.');
    text.lines().enumerate().find_map(|(n, line)| {
        let code = line.split(" #").next().unwrap_or(line);
        if code.trim_start().starts_with('#') || code.starts_with("name:") {
            return None;
        }
        let mut from = 0;
        while let Some(i) = code[from..].find(token) {
            let start = from + i;
            let end = start + token.len();
            let before = code[..start].chars().next_back();
            let after = code[end..].chars().next();
            if !before.is_some_and(is_word) && !after.is_some_and(is_word) {
                return Some((n + 1, code[..start].chars().count() + 1));
            }
            from = end;
        }
        None
    })
}
