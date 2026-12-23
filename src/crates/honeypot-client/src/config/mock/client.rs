//! [`ConfigClient`](crate::config::ConfigClient) of the mock: reads and writes of the demo root folder.

use super::*;
use crate::mock::MockClient;
use crate::{ClientError, ClientResult};
use honeypot_core::ProjectId;
use serde_json::json;
use std::path::PathBuf;

impl ConfigClient for MockClient {
    fn project_config(&self, project: &ProjectId) -> ClientResult<ProjectConfigFile> {
        let s = self.config_state();
        let (config, prompt) = s
            .projects
            .get(project)
            .ok_or_else(|| ClientError::NotFound(project.to_string()))?;
        let text = project_yaml(config);
        Ok(ProjectConfigFile {
            id: project.clone(),
            path: PathBuf::from(format!("~/HoneyPot/projects/{project}/project.yaml")),
            hash: mock_hash(&text),
            text,
            config: config.clone(),
            prompt: PromptFile {
                path: PathBuf::from(format!("~/HoneyPot/projects/{project}/AGENTS.md")),
                hash: Some(mock_hash(prompt)),
                text: prompt.clone(),
            },
        })
    }

    fn create_project(
        &self,
        id: Option<&str>,
        config: &ProjectConfigDraft,
    ) -> ClientResult<WriteOutcome<ProjectId>> {
        let id = {
            let mut s = self.config_state();
            // As the service: without an id, a free one is made from the name.
            let base = slug(&config.name);
            let free = || {
                let numbered = (2..).map(|n| format!("{base}-{n}"));
                let mut ids = std::iter::once(base.clone()).chain(numbered);
                ids.find(|id| !s.projects.contains_key(&ProjectId::from(id.as_str())))
            };
            let id = id.map(str::to_owned).or_else(free).unwrap_or_default();
            let id = ProjectId::from(id);
            if s.projects.contains_key(&id) {
                return Err(ClientError::Api {
                    code: "config_exists".into(),
                    message: format!("{id} already exists"),
                });
            }
            if config.name.trim().is_empty() {
                return Ok(WriteOutcome::Invalid(vec![mock_diagnostic(
                    "config.diag.empty_field",
                    "\"name\" must not be empty",
                    None,
                )]));
            }
            s.projects
                .insert(id.clone(), (config.clone(), String::new()));
            id
        };
        self.add_mock_project(&id);
        Ok(WriteOutcome::Saved(id))
    }

    fn save_project_config(
        &self,
        project: &ProjectId,
        hash: &str,
        config: &ProjectConfigDraft,
    ) -> ClientResult<WriteOutcome<Saved>> {
        let mut s = self.config_state();
        let entry = s
            .projects
            .get_mut(project)
            .ok_or_else(|| ClientError::NotFound(project.to_string()))?;
        let current = mock_hash(&project_yaml(&entry.0));
        if current != hash {
            return Ok(WriteOutcome::Conflict {
                current_hash: Some(current),
            });
        }
        entry.0 = config.clone();
        let text = project_yaml(config);
        let path = PathBuf::from(format!("~/HoneyPot/projects/{project}/project.yaml"));
        drop(s);
        self.notify_changed();
        Ok(WriteOutcome::Saved(saved(path, &text)))
    }

    fn save_project_text(
        &self,
        project: &ProjectId,
        hash: &str,
        text: &str,
    ) -> ClientResult<WriteOutcome<Saved>> {
        let config: ProjectConfigDraft = match serde_yaml_ng::from_str(text) {
            Ok(config) => config,
            Err(e) => {
                let line = e.location().and_then(|l| u32::try_from(l.line()).ok());
                let mut d = mock_diagnostic("config.diag.read_error", &e.to_string(), line);
                d.path = PathBuf::from(format!("~/HoneyPot/projects/{project}/project.yaml"));
                return Ok(WriteOutcome::Invalid(vec![d]));
            }
        };
        if config.max_agents == Some(0) {
            let mut d = mock_diagnostic(
                "config.diag.max_agents_zero",
                "max_agents must be at least 1",
                None,
            );
            d.path = PathBuf::from(format!("~/HoneyPot/projects/{project}/project.yaml"));
            return Ok(WriteOutcome::Invalid(vec![d]));
        }
        let mut s = self.config_state();
        let entry = s
            .projects
            .get_mut(project)
            .ok_or_else(|| ClientError::NotFound(project.to_string()))?;
        let current = mock_hash(&project_yaml(&entry.0));
        if current != hash {
            return Ok(WriteOutcome::Conflict {
                current_hash: Some(current),
            });
        }
        entry.0 = config.clone();
        let path = PathBuf::from(format!("~/HoneyPot/projects/{project}/project.yaml"));
        drop(s);
        self.notify_changed();
        Ok(WriteOutcome::Saved(saved(path, &project_yaml(&config))))
    }

    fn save_project_prompt(
        &self,
        project: &ProjectId,
        hash: Option<&str>,
        text: &str,
    ) -> ClientResult<WriteOutcome<Saved>> {
        let mut s = self.config_state();
        let entry = s
            .projects
            .get_mut(project)
            .ok_or_else(|| ClientError::NotFound(project.to_string()))?;
        let current = mock_hash(&entry.1);
        if hash != Some(current.as_str()) {
            return Ok(WriteOutcome::Conflict {
                current_hash: Some(current),
            });
        }
        entry.1 = text.to_owned();
        let path = PathBuf::from(format!("~/HoneyPot/projects/{project}/AGENTS.md"));
        Ok(WriteOutcome::Saved(saved(path, text)))
    }

    fn delete_project(&self, project: &ProjectId, files: bool) -> ClientResult<()> {
        crate::ServiceClient::remove_project(self, project)?;
        if files {
            self.config_state().projects.remove(project);
        }
        Ok(())
    }

    fn repos_status(&self, project: &ProjectId) -> ClientResult<Vec<RepoStatus>> {
        let s = self.config_state();
        let (config, _) = s
            .projects
            .get(project)
            .ok_or_else(|| ClientError::NotFound(project.to_string()))?;
        Ok(config
            .repos
            .iter()
            .enumerate()
            .map(|(i, r)| RepoStatus {
                name: r.name.clone(),
                path: PathBuf::from(&r.path),
                exists: true,
                git: true,
                branch: Some("main".into()),
                dirty: Some(if i == 0 { 3 } else { 0 }),
                ahead: Some(u32::from(i == 0)),
                behind: Some(0),
            })
            .collect())
    }

    fn learned_permissions(&self, project: &ProjectId) -> ClientResult<LearnedPermissions> {
        let s = self.config_state();
        if !s.projects.contains_key(project) {
            return Err(ClientError::NotFound(project.to_string()));
        }
        Ok(LearnedPermissions {
            project: ProjectLearned {
                path: PathBuf::from(format!("~/HoneyPot/projects/{project}/project.yaml")),
                rules: s.learned.get(project).cloned().unwrap_or_default(),
            },
            agents: s
                .agent_learned
                .iter()
                .map(|(name, rules)| AgentLearned {
                    name: name.clone(),
                    project: None,
                    path: Self::agent_path(name),
                    rules: rules.clone(),
                })
                .collect(),
        })
    }

    fn revoke_learned(
        &self,
        project: &ProjectId,
        rule: &RevokeRule,
    ) -> ClientResult<WriteOutcome<Saved>> {
        let mut s = self.config_state();
        let rules = match &rule.agent {
            Some(agent) => match s.agent_learned.iter_mut().find(|(n, _)| n == agent) {
                Some((_, rules)) => rules,
                None => {
                    return Err(ClientError::Api {
                        code: "unknown_rule".into(),
                        message: rule.category.clone(),
                    });
                }
            },
            None => s.learned.entry(project.clone()).or_default(),
        };
        let removed = match (rules.get_mut(&rule.category), &rule.pattern) {
            (None, _) => false,
            (Some(_), None) => rules.remove(&rule.category).is_some(),
            (Some(RuleValue::Patterns(list)), Some(p)) => {
                let before = list.len();
                list.retain(|x| x != p);
                let removed = list.len() != before;
                if list.is_empty() {
                    rules.remove(&rule.category);
                }
                removed
            }
            (Some(RuleValue::Mode(_)), Some(_)) => false,
        };
        if !removed {
            return Err(ClientError::Api {
                code: "unknown_rule".into(),
                message: rule.category.clone(),
            });
        }
        let path = PathBuf::from(format!("~/HoneyPot/projects/{project}/project.yaml"));
        Ok(WriteOutcome::Saved(saved(path, &rule.category)))
    }

    fn agent_file(&self, name: &str, project: Option<&ProjectId>) -> ClientResult<AgentFile> {
        let s = self.config_state();
        let i = s
            .agent_index(name, project)
            .ok_or_else(|| ClientError::NotFound(name.to_owned()))?;
        let (location, def) = &s.agents[i];
        let text = agent_yaml(def);
        Ok(ConfigItem {
            name: name.to_owned(),
            scope: if location.is_some() {
                ConfigScope::Project
            } else {
                ConfigScope::Root
            },
            project: location.clone(),
            path: MockConfig::file_path(location.as_ref(), "agents", name),
            hash: mock_hash(&text),
            text,
            definition: def.clone(),
            used_by: s.agent_users(name),
            tasks: Vec::new(),
        })
    }

    fn create_agent(
        &self,
        project: Option<&ProjectId>,
        source: &NewAgentSource,
    ) -> ClientResult<WriteOutcome<Saved>> {
        let mut s = self.config_state();
        let def = match source {
            NewAgentSource::Definition(def) => def.clone(),
            NewAgentSource::Template { name, .. } => AgentDraft {
                name: name.clone(),
                harness: "claude".into(),
                ..AgentDraft::default()
            },
            NewAgentSource::Duplicate {
                from,
                from_project,
                name,
            } => {
                let seen = from_project.as_ref().or(project);
                let i = s
                    .agent_index(from, seen)
                    .ok_or_else(|| ClientError::NotFound(from.clone()))?;
                AgentDraft {
                    name: name.clone(),
                    ..s.agents[i].1.clone()
                }
            }
        };
        if s.agents
            .iter()
            .any(|(loc, a)| loc.as_ref() == project && a.name == def.name)
        {
            return Err(ClientError::Api {
                code: "config_exists".into(),
                message: def.name,
            });
        }
        let text = agent_yaml(&def);
        let path = MockConfig::file_path(project, "agents", &def.name);
        s.agents.push((project.cloned(), def));
        Ok(WriteOutcome::Saved(saved(path, &text)))
    }

    fn save_agent(
        &self,
        name: &str,
        project: Option<&ProjectId>,
        hash: &str,
        definition: &AgentDraft,
    ) -> ClientResult<WriteOutcome<Saved>> {
        let mut s = self.config_state();
        let i = s
            .agent_index(name, project)
            .ok_or_else(|| ClientError::NotFound(name.to_owned()))?;
        let current = mock_hash(&agent_yaml(&s.agents[i].1));
        if current != hash {
            return Ok(WriteOutcome::Conflict {
                current_hash: Some(current),
            });
        }
        let mut def = definition.clone();
        def.name = name.to_owned();
        let text = agent_yaml(&def);
        let path = MockConfig::file_path(s.agents[i].0.as_ref(), "agents", name);
        s.agents[i].1 = def;
        Ok(WriteOutcome::Saved(saved(path, &text)))
    }

    fn delete_agent(
        &self,
        name: &str,
        project: Option<&ProjectId>,
        force: bool,
    ) -> ClientResult<DeleteOutcome> {
        let mut s = self.config_state();
        let i = s
            .agent_index(name, project)
            .ok_or_else(|| ClientError::NotFound(name.to_owned()))?;
        let users = s.agent_users(name);
        if !users.is_empty() && !force {
            return Ok(DeleteOutcome::InUse(users));
        }
        s.agents.remove(i);
        Ok(DeleteOutcome::Deleted)
    }

    fn orchestration_file(
        &self,
        name: &str,
        project: Option<&ProjectId>,
    ) -> ClientResult<OrchestrationFile> {
        let s = self.config_state();
        let i = s
            .orchestration_index(name, project)
            .ok_or_else(|| ClientError::NotFound(name.to_owned()))?;
        let (location, _, text) = &s.orchestrations[i];
        Ok(ConfigItem {
            name: name.to_owned(),
            scope: if location.is_some() {
                ConfigScope::Project
            } else {
                ConfigScope::Root
            },
            project: location.clone(),
            path: MockConfig::file_path(location.as_ref(), "orchestrations", name),
            hash: mock_hash(text),
            text: text.clone(),
            definition: json!({ "name": name }),
            used_by: s.orchestration_users(name),
            tasks: self.tasks_running(name),
        })
    }

    fn create_orchestration(
        &self,
        project: Option<&ProjectId>,
        source: &NewOrchestrationSource,
    ) -> ClientResult<WriteOutcome<Saved>> {
        let mut s = self.config_state();
        let text = match source {
            NewOrchestrationSource::Text(text) => text.clone(),
            NewOrchestrationSource::Template {
                template,
                name,
                agent,
            } => {
                let agent = agent.as_deref().unwrap_or("analyst");
                if template == "plan-then-build" {
                    format!(
                        "name: {name}\nsteps:\n  - id: plan\n    type: agent\n    agent: {agent}\n    input: task.md\n    output: plan.md\n  - id: plan-review\n    type: human_gate\n    kind: review\n    show: plan.md\n    on_reject: {{ goto: plan }}\n  - id: build\n    type: agent\n    agent: {agent}\n    input: plan.md\n"
                    )
                } else {
                    format!(
                        "name: {name}\nsteps:\n  - id: work\n    type: agent\n    agent: {agent}\n    input: task.md\n"
                    )
                }
            }
            NewOrchestrationSource::Duplicate {
                from,
                from_project,
                name,
            } => {
                let seen = from_project.as_ref().or(project);
                let i = s
                    .orchestration_index(from, seen)
                    .ok_or_else(|| ClientError::NotFound(from.clone()))?;
                s.orchestrations[i].2.replacen(
                    &format!("name: {from}"),
                    &format!("name: {name}"),
                    1,
                )
            }
        };
        let diagnostics = s.check_text(project, &text);
        if !diagnostics.is_empty() {
            return Ok(WriteOutcome::Invalid(diagnostics));
        }
        let name = yaml_name(&text).unwrap_or_default();
        if s.orchestrations
            .iter()
            .any(|(loc, n, _)| loc.as_ref() == project && *n == name)
        {
            return Err(ClientError::Api {
                code: "config_exists".into(),
                message: name,
            });
        }
        let path = MockConfig::file_path(project, "orchestrations", &name);
        let result = saved(path, &text);
        s.orchestrations.push((project.cloned(), name, text));
        Ok(WriteOutcome::Saved(result))
    }

    fn save_orchestration(
        &self,
        name: &str,
        project: Option<&ProjectId>,
        hash: &str,
        text: &str,
    ) -> ClientResult<WriteOutcome<Saved>> {
        let mut s = self.config_state();
        let i = s
            .orchestration_index(name, project)
            .ok_or_else(|| ClientError::NotFound(name.to_owned()))?;
        let current = mock_hash(&s.orchestrations[i].2);
        if current != hash {
            return Ok(WriteOutcome::Conflict {
                current_hash: Some(current),
            });
        }
        let diagnostics = s.check_text(project, text);
        if !diagnostics.is_empty() {
            return Ok(WriteOutcome::Invalid(diagnostics));
        }
        let path = MockConfig::file_path(s.orchestrations[i].0.as_ref(), "orchestrations", name);
        s.orchestrations[i].2 = text.to_owned();
        Ok(WriteOutcome::Saved(saved(path, text)))
    }

    fn validate_orchestration(
        &self,
        project: Option<&ProjectId>,
        _name: Option<&str>,
        text: &str,
    ) -> ClientResult<Vec<ConfigDiagnostic>> {
        Ok(self.config_state().check_text(project, text))
    }

    fn delete_orchestration(
        &self,
        name: &str,
        project: Option<&ProjectId>,
        force: bool,
    ) -> ClientResult<DeleteOutcome> {
        let mut s = self.config_state();
        let i = s
            .orchestration_index(name, project)
            .ok_or_else(|| ClientError::NotFound(name.to_owned()))?;
        let users = s.orchestration_users(name);
        if !users.is_empty() && !force {
            return Ok(DeleteOutcome::InUse(users));
        }
        s.orchestrations.remove(i);
        Ok(DeleteOutcome::Deleted)
    }
}

/// A folder name from a display name: `"My App"` → `"my-app"`.
pub(in crate::config) fn slug(name: &str) -> String {
    let mut out = String::new();
    for c in name.to_lowercase().chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c);
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
    }
    out.trim_end_matches('-').to_owned()
}
