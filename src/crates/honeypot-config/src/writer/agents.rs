//! Creating and updating agent files.

use std::path::{Path, PathBuf};

use super::{
    Candidate, FileKind, RootWriter, Saved, WriteError, check_unchanged, is_valid_name, parse_text,
    read_text, with_header,
};
use crate::model::AgentDef;
use crate::templates;

/// How a new agent is made.
#[derive(Debug, Clone)]
pub enum NewAgent {
    /// A structured definition (its `name` is the agent's name).
    Definition(Box<AgentDef>),
    /// One of [`templates::AGENT_TEMPLATES`].
    Template { template: String, name: String },
    /// A copy of another agent file, renamed (comments kept).
    Duplicate { from: PathBuf, name: String },
    /// The concierge (spec §17), from [`templates::concierge_agent`]: always named
    /// `concierge`, at the root level.
    Concierge {
        harness: honeypot_core::HarnessKind,
        model: Option<String>,
        effort: Option<crate::model::Effort>,
    },
}

impl RootWriter<'_> {
    /// Creates an agent file in `project` (or at the root level).
    pub fn create_agent(&self, project: Option<&str>, new: NewAgent) -> Result<Saved, WriteError> {
        self.require_project(project)?;
        let (name, def, text) = match new {
            NewAgent::Definition(def) => {
                let def = *def;
                let path = self.agent_path(project, &def.name);
                let body = self.render(&path, None, &def)?;
                (def.name.clone(), Some(def), body)
            }
            NewAgent::Template { template, name } => {
                let text = templates::agent(&template, &name)
                    .ok_or_else(|| WriteError::UnknownTemplate(template.clone()))?;
                (name, None, text)
            }
            NewAgent::Concierge {
                harness,
                model,
                effort,
            } => (
                honeypot_core::concierge::CONCIERGE_AGENT.to_owned(),
                None,
                templates::concierge_agent(harness, model.as_deref(), effort),
            ),
            NewAgent::Duplicate { from, name } => {
                let source = read_text(&from)?.ok_or_else(|| WriteError::NotFound(from.clone()))?;
                let mut def: AgentDef =
                    parse_text(&from, &source.text).map_err(|d| WriteError::Invalid {
                        path: from.clone(),
                        diagnostics: vec![d],
                    })?;
                def.name = name.clone();
                let text = self.render(&from, Some(&source.text), &def)?;
                (name, Some(def), text)
            }
        };
        if !is_valid_name(&name) {
            return Err(WriteError::InvalidName(name));
        }
        let path = self.agent_path(project, &name);
        self.check_new_name(project, &path, &name, FileKind::Agent)?;
        let text = with_header(&text, &self.header(&path, FileKind::Agent)?);
        let def = match def {
            Some(def) => def,
            None => parse_text(&path, &text).map_err(|d| WriteError::Invalid {
                path: path.clone(),
                diagnostics: vec![d],
            })?,
        };
        self.commit(project, &path, &Candidate::Agent(def), &text)
    }

    /// Replaces an agent definition (targeted patch). The name cannot change: duplicate, then
    /// delete, to rename.
    pub fn update_agent(
        &self,
        project: Option<&str>,
        path: &Path,
        expected: &str,
        def: &AgentDef,
    ) -> Result<Saved, WriteError> {
        let current = check_unchanged(path, Some(expected))?
            .ok_or_else(|| WriteError::NotFound(path.to_path_buf()))?;
        let old_name = serde_yaml_ng::from_str::<AgentDef>(&current.text)
            .ok()
            .map(|d| d.name);
        if old_name.as_deref().is_some_and(|old| old != def.name) {
            return Err(Self::invalid(
                path,
                "config.diag.name_change",
                &[("name", &def.name)],
            ));
        }
        let text = self.render(path, Some(&current.text), def)?;
        self.commit(project, path, &Candidate::Agent(def.clone()), &text)
    }
}
