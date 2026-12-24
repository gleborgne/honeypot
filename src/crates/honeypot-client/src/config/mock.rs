//! The demo root folder in memory: its files, lookups and diagnostics.

use super::*;
use crate::api;
use crate::mock::MockClient;
use honeypot_core::ProjectId;
use serde_json::json;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};

mod client;
mod demo_root;

/// Root folder of the demo (`--mock`): the projects, agents and orchestrations of the mockups.
#[derive(Debug, Clone)]
pub struct MockConfig {
    pub(crate) projects: BTreeMap<ProjectId, (ProjectConfigDraft, String)>,
    /// (location, definition): `None` = root level.
    agents: Vec<(Option<ProjectId>, AgentDraft)>,
    /// (location, name, text).
    orchestrations: Vec<(Option<ProjectId>, String, String)>,
    learned: BTreeMap<ProjectId, LearnedRules>,
    /// Rules learned "for this agent everywhere": (agent, rules).
    agent_learned: Vec<(String, LearnedRules)>,
}

pub(super) fn mock_hash(text: &str) -> String {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    text.hash(&mut h);
    format!("{:016x}", h.finish())
}

pub(super) fn agent_yaml(def: &AgentDraft) -> String {
    serde_yaml_ng::to_string(def).unwrap_or_else(|_| format!("name: {}\n", def.name))
}

pub(super) fn project_yaml(config: &ProjectConfigDraft) -> String {
    let mut out = format!("name: {}\nrepos:\n", config.name);
    for repo in &config.repos {
        out.push_str(&format!(
            "  - name: {}\n    path: {}\n",
            repo.name, repo.path
        ));
        if let Some(setup) = &repo.setup {
            out.push_str(&format!("    setup: {setup}\n"));
        }
    }
    if let Some(max) = config.max_agents {
        out.push_str(&format!("max_agents: {max}\n"));
    }
    out
}

pub(super) fn yaml_name(text: &str) -> Option<String> {
    text.lines()
        .find_map(|l| l.strip_prefix("name:"))
        .map(|n| n.trim().trim_matches(['"', '\'']).to_owned())
        .filter(|n| !n.is_empty())
}

pub(super) fn mock_diagnostic(key: &str, message: &str, line: Option<u32>) -> ConfigDiagnostic {
    let mut args = BTreeMap::new();
    if key == "config.diag.read_error" {
        // Like the service: the reader's own text is the argument.
        args.insert("detail".to_owned(), message.to_owned());
    }
    ConfigDiagnostic {
        severity: DiagnosticSeverity::Error,
        key: key.into(),
        args,
        message: message.into(),
        path: PathBuf::from("orchestrations/new.yaml"),
        line,
        column: line.map(|_| 1),
    }
}

impl MockConfig {
    /// The file `name` seen from `project` (a project definition hides the root one).
    pub(super) fn find<T>(
        items: &[(Option<ProjectId>, T)],
        project: Option<&ProjectId>,
        is: impl Fn(&T) -> bool,
    ) -> Option<usize> {
        let local = project.and_then(|p| {
            items
                .iter()
                .position(|(loc, x)| loc.as_ref() == Some(p) && is(x))
        });
        local.or_else(|| items.iter().position(|(loc, x)| loc.is_none() && is(x)))
    }

    pub(super) fn agent_index(&self, name: &str, project: Option<&ProjectId>) -> Option<usize> {
        Self::find(&self.agents, project, |a| a.name == name)
    }

    pub(super) fn orchestration_index(
        &self,
        name: &str,
        project: Option<&ProjectId>,
    ) -> Option<usize> {
        let items: Vec<(Option<ProjectId>, String)> = self
            .orchestrations
            .iter()
            .map(|(l, n, _)| (l.clone(), n.clone()))
            .collect();
        Self::find(&items, project, |n| n == name)
    }

    pub(super) fn file_path(location: Option<&ProjectId>, dir: &str, name: &str) -> PathBuf {
        let base = location.map_or_else(
            || "~/HoneyPot".to_owned(),
            |p| format!("~/HoneyPot/projects/{p}"),
        );
        PathBuf::from(format!("{base}/{dir}/{name}.yaml"))
    }

    pub(super) fn agent_users(&self, name: &str) -> Vec<UsedBy> {
        // `agent: x`, `supervisor: x`, `allowed_agents: [x, y]`.
        let uses = |text: &str| {
            text.lines().any(|line| {
                let line = line.trim().trim_start_matches("- ");
                ["agent:", "supervisor:", "allowed_agents:"]
                    .iter()
                    .filter_map(|key| line.strip_prefix(key))
                    .any(|rest| {
                        rest.split([',', '[', ']'])
                            .any(|n| n.trim().trim_matches(['"', '\'']) == name)
                    })
            })
        };
        self.orchestrations
            .iter()
            .filter(|(_, _, text)| uses(text))
            .map(|(loc, n, _)| UsedBy {
                kind: UsedByKind::Orchestration,
                name: n.clone(),
                project: loc.clone(),
                path: Self::file_path(loc.as_ref(), "orchestrations", n),
            })
            .collect()
    }

    pub(super) fn orchestration_users(&self, name: &str) -> Vec<UsedBy> {
        self.orchestrations
            .iter()
            .filter(|(_, n, text)| n != name && text.contains(&format!("use: {name}\n")))
            .map(|(loc, n, _)| UsedBy {
                kind: UsedByKind::Orchestration,
                name: n.clone(),
                project: loc.clone(),
                path: Self::file_path(loc.as_ref(), "orchestrations", n),
            })
            .collect()
    }

    pub(super) fn check_text(
        &self,
        project: Option<&ProjectId>,
        text: &str,
    ) -> Vec<ConfigDiagnostic> {
        if yaml_name(text).is_none() {
            return vec![mock_diagnostic(
                "config.diag.read_error",
                "missing field `name`",
                Some(1),
            )];
        }
        let mut out = Vec::new();
        let mut step = String::new();
        for (n, line) in text.lines().enumerate() {
            let trimmed = line.trim().trim_start_matches("- ");
            if let Some(id) = trimmed.strip_prefix("id:") {
                step = id.trim().trim_matches(['"', '\'']).to_owned();
            }
            if let Some(agent) = trimmed.strip_prefix("agent:") {
                let agent = agent.trim();
                if self.agent_index(agent, project).is_none() {
                    let mut d = mock_diagnostic(
                        "config.diag.unknown_agent",
                        &format!("agent \"{agent}\" not found"),
                        u32::try_from(n + 1).ok(),
                    );
                    d.args.insert("name".into(), agent.into());
                    d.args.insert("id".into(), step.clone());
                    out.push(d);
                }
            }
        }
        if out.is_empty()
            && let Err(located) = honeypot_config::writer::parse_text::<
                honeypot_config::model::Orchestration,
            >(std::path::Path::new("orchestration.yaml"), text)
        {
            out.push(mock_diagnostic(
                "config.diag.read_error",
                &located
                    .diagnostic
                    .args
                    .iter()
                    .find(|(k, _)| *k == "detail")
                    .map_or_else(|| located.diagnostic.message(), |(_, v)| v.clone()),
                located.line.and_then(|l| u32::try_from(l).ok()),
            ));
        }
        out
    }

    /// The agents seen from `project` (a project file hides the root one of the same name).
    pub(crate) fn agent_details(&self, project: Option<&ProjectId>) -> Vec<crate::AgentDetail> {
        self.agents
            .iter()
            .filter(|(loc, def)| match loc {
                Some(p) => Some(p) == project,
                None => !project.is_some_and(|p| {
                    self.agents
                        .iter()
                        .any(|(l, d)| l.as_ref() == Some(p) && d.name == def.name)
                }),
            })
            .map(|(loc, def)| {
                let entry = api::ApiCatalogEntry {
                    name: def.name.clone(),
                    scope: if loc.is_some() { "project" } else { "root" }.into(),
                    path: Self::file_path(loc.as_ref(), "agents", &def.name)
                        .display()
                        .to_string(),
                    definition: serde_json::to_value(def).unwrap_or_default(),
                };
                api::agent_detail(&entry, &[])
            })
            .collect()
    }

    /// The orchestrations seen from `project`, or every file with `all`.
    pub(crate) fn orchestration_summaries(
        &self,
        project: Option<&ProjectId>,
        all: bool,
    ) -> Vec<crate::OrchestrationSummary> {
        self.orchestrations
            .iter()
            .filter(|(loc, name, _)| {
                all || match loc {
                    Some(p) => Some(p) == project,
                    None => !project.is_some_and(|p| {
                        self.orchestrations
                            .iter()
                            .any(|(l, n, _)| l.as_ref() == Some(p) && n == name)
                    }),
                }
            })
            .map(|(loc, name, text)| {
                let entry = api::ApiCatalogEntry {
                    name: name.clone(),
                    scope: if loc.is_some() { "project" } else { "root" }.into(),
                    path: Self::file_path(loc.as_ref(), "orchestrations", name)
                        .display()
                        .to_string(),
                    definition: serde_yaml_ng::from_str(text)
                        .unwrap_or_else(|_| json!({ "name": name })),
                };
                let valid = self.check_text(loc.as_ref(), text).is_empty();
                api::orchestration_summary(&entry, Some(text.clone()), valid)
            })
            .collect()
    }
}

pub(super) fn saved(path: PathBuf, text: &str) -> Saved {
    Saved {
        path,
        hash: mock_hash(text),
        warnings: Vec::new(),
    }
}

impl MockClient {
    pub(crate) fn config_state(&self) -> MutexGuard<'_, MockConfig> {
        self.config.lock().unwrap_or_else(|p| p.into_inner())
    }

    pub(super) fn agent_path(name: &str) -> PathBuf {
        MockConfig::file_path(None, "agents", name)
    }
}

/// Shared state of the mock's root folder.
pub type SharedMockConfig = Arc<Mutex<MockConfig>>;
