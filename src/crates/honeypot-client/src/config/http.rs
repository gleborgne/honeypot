//! [`ConfigClient`](super::ConfigClient) over the service's HTTP API.

use super::*;
use crate::http::{HttpClient, segment};
use crate::{ClientError, ClientResult, api};
use honeypot_core::ProjectId;
use reqwest::Method;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// `?project=..&lang=..` (and more pairs).
fn query(project: Option<&ProjectId>, extra: &[(&str, String)]) -> String {
    let mut pairs = vec![("lang", honeypot_i18n::current_locale())];
    if let Some(p) = project {
        pairs.push(("project", p.to_string()));
    }
    pairs.extend(extra.iter().map(|(k, v)| (*k, v.clone())));
    let joined: Vec<String> = pairs
        .into_iter()
        .map(|(k, v)| format!("{k}={}", segment(&v)))
        .collect();
    format!("?{}", joined.join("&"))
}

fn parse<T: DeserializeOwned>(text: &str) -> ClientResult<T> {
    serde_json::from_str(text).map_err(|e| ClientError::BadResponse(e.to_string()))
}

/// Reads the answer to a write: saved, conflict, invalid, or an error.
pub(super) fn outcome<T: DeserializeOwned>(
    (status, text): (u16, String),
) -> ClientResult<WriteOutcome<T>> {
    if (200..300).contains(&status) {
        return parse(&text).map(WriteOutcome::Saved);
    }
    let body: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
    let error = &body["error"];
    match error["code"].as_str() {
        Some("config_conflict") => Ok(WriteOutcome::Conflict {
            current_hash: error["current_hash"].as_str().map(str::to_owned),
        }),
        Some("invalid_config") => Ok(WriteOutcome::Invalid(
            serde_json::from_value(error["diagnostics"].clone()).unwrap_or_default(),
        )),
        _ => Err(api::error_from(status, &text)),
    }
}

pub(super) fn delete_outcome((status, text): (u16, String)) -> ClientResult<DeleteOutcome> {
    if (200..300).contains(&status) {
        return Ok(DeleteOutcome::Deleted);
    }
    let body: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
    if body["error"]["code"] == "config_in_use" {
        return Ok(DeleteOutcome::InUse(
            serde_json::from_value(body["error"]["used_by"].clone()).unwrap_or_default(),
        ));
    }
    Err(api::error_from(status, &text))
}

fn ok_text((status, text): (u16, String)) -> ClientResult<String> {
    if (200..300).contains(&status) {
        Ok(text)
    } else {
        Err(api::error_from(status, &text))
    }
}

fn to_json<T: Serialize>(value: &T) -> ClientResult<Value> {
    serde_json::to_value(value).map_err(|e| ClientError::BadResponse(e.to_string()))
}

#[derive(Deserialize)]
struct Created {
    id: ProjectId,
}

impl ConfigClient for HttpClient {
    fn project_config(&self, project: &ProjectId) -> ClientResult<ProjectConfigFile> {
        let path = format!("/projects/{}/config", segment(project.as_str()));
        parse(&ok_text(self.send_raw(Method::GET, &path, None)?)?)
    }

    fn create_project(
        &self,
        id: Option<&str>,
        config: &ProjectConfigDraft,
    ) -> ClientResult<WriteOutcome<ProjectId>> {
        let body = json!({ "id": id, "config": to_json(config)? });
        let path = format!("/projects{}", query(None, &[]));
        let created: WriteOutcome<Created> =
            outcome(self.send_raw(Method::POST, &path, Some(&body))?)?;
        Ok(match created {
            WriteOutcome::Saved(c) => WriteOutcome::Saved(c.id),
            WriteOutcome::Conflict { current_hash } => WriteOutcome::Conflict { current_hash },
            WriteOutcome::Invalid(d) => WriteOutcome::Invalid(d),
        })
    }

    fn save_project_config(
        &self,
        project: &ProjectId,
        hash: &str,
        config: &ProjectConfigDraft,
    ) -> ClientResult<WriteOutcome<Saved>> {
        let path = format!(
            "/projects/{}/config{}",
            segment(project.as_str()),
            query(None, &[])
        );
        let body = json!({ "hash": hash, "config": to_json(config)? });
        outcome(self.send_raw(Method::PUT, &path, Some(&body))?)
    }

    fn save_project_text(
        &self,
        project: &ProjectId,
        hash: &str,
        text: &str,
    ) -> ClientResult<WriteOutcome<Saved>> {
        let path = format!(
            "/projects/{}/config{}",
            segment(project.as_str()),
            query(None, &[])
        );
        let body = json!({ "hash": hash, "text": text });
        outcome(self.send_raw(Method::PUT, &path, Some(&body))?)
    }

    fn save_project_prompt(
        &self,
        project: &ProjectId,
        hash: Option<&str>,
        text: &str,
    ) -> ClientResult<WriteOutcome<Saved>> {
        let path = format!("/projects/{}/prompt", segment(project.as_str()));
        let body = json!({ "hash": hash, "text": text });
        outcome(self.send_raw(Method::PUT, &path, Some(&body))?)
    }

    fn delete_project(&self, project: &ProjectId, files: bool) -> ClientResult<()> {
        let path = format!("/projects/{}?files={files}", segment(project.as_str()));
        ok_text(self.send_raw(Method::DELETE, &path, None)?).map(|_| ())
    }

    fn repos_status(&self, project: &ProjectId) -> ClientResult<Vec<RepoStatus>> {
        let path = format!("/projects/{}/repos/status", segment(project.as_str()));
        parse(&ok_text(self.send_raw(Method::GET, &path, None)?)?)
    }

    fn learned_permissions(&self, project: &ProjectId) -> ClientResult<LearnedPermissions> {
        let path = format!(
            "/projects/{}/learned-permissions",
            segment(project.as_str())
        );
        parse(&ok_text(self.send_raw(Method::GET, &path, None)?)?)
    }

    fn revoke_learned(
        &self,
        project: &ProjectId,
        rule: &RevokeRule,
    ) -> ClientResult<WriteOutcome<Saved>> {
        let mut extra = Vec::new();
        if let Some(agent) = &rule.agent {
            extra.push(("agent", agent.clone()));
        }
        if let Some(pattern) = &rule.pattern {
            extra.push(("pattern", pattern.clone()));
        }
        let path = format!(
            "/projects/{}/learned-permissions/{}{}",
            segment(project.as_str()),
            segment(&rule.category),
            query(None, &extra)
        );
        outcome(self.send_raw(Method::DELETE, &path, None)?)
    }

    fn agent_file(&self, name: &str, project: Option<&ProjectId>) -> ClientResult<AgentFile> {
        let path = format!("/catalog/agents/{}{}", segment(name), query(project, &[]));
        parse(&ok_text(self.send_raw(Method::GET, &path, None)?)?)
    }

    fn create_agent(
        &self,
        project: Option<&ProjectId>,
        source: &NewAgentSource,
    ) -> ClientResult<WriteOutcome<Saved>> {
        let mut body = match source {
            NewAgentSource::Definition(def) => json!({ "definition": to_json(def)? }),
            NewAgentSource::Template { template, name } => {
                json!({ "template": template, "name": name })
            }
            NewAgentSource::Duplicate {
                from,
                from_project,
                name,
            } => json!({ "from": from, "from_project": from_project, "name": name }),
        };
        body["project"] = json!(project);
        let path = format!("/catalog/agents{}", query(None, &[]));
        outcome(self.send_raw(Method::POST, &path, Some(&body))?)
    }

    fn save_agent(
        &self,
        name: &str,
        project: Option<&ProjectId>,
        hash: &str,
        definition: &AgentDraft,
    ) -> ClientResult<WriteOutcome<Saved>> {
        let path = format!("/catalog/agents/{}{}", segment(name), query(project, &[]));
        let body = json!({ "hash": hash, "definition": to_json(definition)? });
        outcome(self.send_raw(Method::PUT, &path, Some(&body))?)
    }

    fn delete_agent(
        &self,
        name: &str,
        project: Option<&ProjectId>,
        force: bool,
    ) -> ClientResult<DeleteOutcome> {
        let path = format!(
            "/catalog/agents/{}{}",
            segment(name),
            query(project, &[("force", force.to_string())])
        );
        delete_outcome(self.send_raw(Method::DELETE, &path, None)?)
    }

    fn orchestration_file(
        &self,
        name: &str,
        project: Option<&ProjectId>,
    ) -> ClientResult<OrchestrationFile> {
        let path = format!(
            "/catalog/orchestrations/{}{}",
            segment(name),
            query(project, &[])
        );
        parse(&ok_text(self.send_raw(Method::GET, &path, None)?)?)
    }

    fn create_orchestration(
        &self,
        project: Option<&ProjectId>,
        source: &NewOrchestrationSource,
    ) -> ClientResult<WriteOutcome<Saved>> {
        let mut body = match source {
            NewOrchestrationSource::Text(text) => json!({ "text": text }),
            NewOrchestrationSource::Template {
                template,
                name,
                agent,
            } => json!({ "template": template, "name": name, "agent": agent }),
            NewOrchestrationSource::Duplicate {
                from,
                from_project,
                name,
            } => json!({ "from": from, "from_project": from_project, "name": name }),
        };
        body["project"] = json!(project);
        let path = format!("/catalog/orchestrations{}", query(None, &[]));
        outcome(self.send_raw(Method::POST, &path, Some(&body))?)
    }

    fn save_orchestration(
        &self,
        name: &str,
        project: Option<&ProjectId>,
        hash: &str,
        text: &str,
    ) -> ClientResult<WriteOutcome<Saved>> {
        let path = format!(
            "/catalog/orchestrations/{}{}",
            segment(name),
            query(project, &[])
        );
        let body = json!({ "hash": hash, "text": text });
        outcome(self.send_raw(Method::PUT, &path, Some(&body))?)
    }

    fn validate_orchestration(
        &self,
        project: Option<&ProjectId>,
        name: Option<&str>,
        text: &str,
    ) -> ClientResult<Vec<ConfigDiagnostic>> {
        #[derive(Deserialize)]
        struct Checked {
            diagnostics: Vec<ConfigDiagnostic>,
        }
        let path = format!("/catalog/validate-orchestration{}", query(None, &[]));
        let body = json!({ "project": project, "name": name, "text": text });
        let checked: Checked = parse(&ok_text(self.send_raw(
            Method::POST,
            &path,
            Some(&body),
        )?)?)?;
        Ok(checked.diagnostics)
    }

    fn delete_orchestration(
        &self,
        name: &str,
        project: Option<&ProjectId>,
        force: bool,
    ) -> ClientResult<DeleteOutcome> {
        let path = format!(
            "/catalog/orchestrations/{}{}",
            segment(name),
            query(project, &[("force", force.to_string())])
        );
        delete_outcome(self.send_raw(Method::DELETE, &path, None)?)
    }
}
