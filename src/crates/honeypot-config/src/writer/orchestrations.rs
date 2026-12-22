//! Creating, checking and updating orchestration files.

use std::path::{Path, PathBuf};

use super::check::locate;
use super::{
    Candidate, FileKind, Located, RootWriter, SCHEMA_HEADER, Saved, WriteError, check_candidate,
    check_unchanged, is_valid_name, parse_text, read_text, with_header,
};
use crate::model::Orchestration;
use crate::templates;

/// How a new orchestration is made.
#[derive(Debug, Clone)]
pub enum NewOrchestration {
    /// YAML text, as typed (its `name` is the orchestration's name).
    Text(String),
    /// One of [`templates::ORCHESTRATION_TEMPLATES`]; `agent` fills its agent steps (default:
    /// the first agent visible from the scope).
    Template {
        template: String,
        name: String,
        agent: Option<String>,
    },
    /// A copy of another orchestration file, renamed (comments kept).
    Duplicate { from: PathBuf, name: String },
}

impl RootWriter<'_> {
    /// Creates an orchestration file in `project` (or at the root level).
    pub fn create_orchestration(
        &self,
        project: Option<&str>,
        new: NewOrchestration,
    ) -> Result<Saved, WriteError> {
        self.require_project(project)?;
        let (name, text) = match new {
            NewOrchestration::Text(text) => {
                let probe = self.orchestration_path(project, "new");
                let orch: Orchestration =
                    parse_text(&probe, &text).map_err(|d| WriteError::Invalid {
                        path: probe.clone(),
                        diagnostics: vec![d],
                    })?;
                (orch.name, text)
            }
            NewOrchestration::Template {
                template,
                name,
                agent,
            } => {
                let agent = agent.or_else(|| {
                    self.catalog
                        .agents_for(project)
                        .keys()
                        .next()
                        .map(|k| (*k).to_owned())
                });
                let text = templates::orchestration(&template, &name, agent.as_deref())
                    .ok_or_else(|| WriteError::UnknownTemplate(template.clone()))?;
                (name, text)
            }
            NewOrchestration::Duplicate { from, name } => {
                let source = read_text(&from)?.ok_or_else(|| WriteError::NotFound(from.clone()))?;
                let mut orch: Orchestration =
                    parse_text(&from, &source.text).map_err(|d| WriteError::Invalid {
                        path: from.clone(),
                        diagnostics: vec![d],
                    })?;
                orch.name = name.clone();
                let text = self.render(&from, Some(&source.text), &orch)?;
                (name, text)
            }
        };
        if !is_valid_name(&name) {
            return Err(WriteError::InvalidName(name));
        }
        let path = self.orchestration_path(project, &name);
        self.check_new_name(project, &path, &name, FileKind::Orchestration)?;
        let text = with_header(&text, &self.header(&path, FileKind::Orchestration)?);
        let orch = parse_text(&path, &text).map_err(|d| WriteError::Invalid {
            path: path.clone(),
            diagnostics: vec![d],
        })?;
        self.commit(project, &path, &Candidate::Orchestration(orch), &text)
    }

    /// Diagnostics of an orchestration's YAML text, without writing anything. `path` is the
    /// file being edited, `None` for a new one.
    pub fn check_orchestration_text(
        &self,
        project: Option<&str>,
        path: Option<&Path>,
        text: &str,
    ) -> Vec<Located> {
        let probe = path.map_or_else(
            || self.orchestration_path(project, "new"),
            Path::to_path_buf,
        );
        let orch: Orchestration = match parse_text(&probe, text) {
            Ok(orch) => orch,
            Err(d) => return vec![d],
        };
        let path = path.map_or_else(
            || self.orchestration_path(project, &orch.name),
            Path::to_path_buf,
        );
        let mut out = Vec::new();
        if let Some(problem) =
            self.name_problem(project, &path, &orch.name, FileKind::Orchestration)
        {
            out.push(locate(problem, Some(text)));
        }
        out.extend(check_candidate(
            self.catalog,
            project,
            &path,
            &Candidate::Orchestration(orch),
            Some(text),
        ));
        out
    }

    /// Replaces an orchestration with YAML text as typed (comments kept). The schema header of
    /// the file is kept when the text has none.
    pub fn update_orchestration(
        &self,
        project: Option<&str>,
        path: &Path,
        expected: &str,
        text: &str,
    ) -> Result<Saved, WriteError> {
        let current = check_unchanged(path, Some(expected))?
            .ok_or_else(|| WriteError::NotFound(path.to_path_buf()))?;
        let orch: Orchestration = parse_text(path, text).map_err(|d| WriteError::Invalid {
            path: path.to_path_buf(),
            diagnostics: vec![d],
        })?;
        if let Some(problem) = self.name_problem(project, path, &orch.name, FileKind::Orchestration)
        {
            return Err(WriteError::Invalid {
                path: path.to_path_buf(),
                diagnostics: vec![locate(problem, Some(text))],
            });
        }
        let old_header = current
            .text
            .lines()
            .next()
            .filter(|l| l.starts_with(SCHEMA_HEADER));
        let text = match old_header {
            Some(header) if !text.starts_with(SCHEMA_HEADER) => format!("{header}\n{text}"),
            _ => text.to_owned(),
        };
        self.commit(project, path, &Candidate::Orchestration(orch), &text)
    }
}
