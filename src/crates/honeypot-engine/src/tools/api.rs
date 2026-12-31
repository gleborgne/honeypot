//! [`EngineTools`]: the entry point of the tools.

use std::fmt;

use honeypot_core::HumanAnswer;

use crate::execution::ctx::Services;
use std::sync::Arc;

use super::{
    AgentId, AgentInfo, Caller, SubAgentResult, ToolError, ToolErrorCode, ToolRequest,
    ToolResponse, Verdict, dispatch,
};

/// Entry point of the tools for the MCP adapter (and tests).
#[derive(Clone)]
pub struct EngineTools {
    services: Arc<Services>,
}

impl EngineTools {
    pub(crate) fn services(&self) -> Arc<Services> {
        Arc::clone(&self.services)
    }
}

impl fmt::Debug for EngineTools {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("EngineTools").finish_non_exhaustive()
    }
}

impl EngineTools {
    pub(crate) fn new(services: Arc<Services>) -> Self {
        Self { services }
    }

    /// Executes one tool call.
    pub async fn call(
        &self,
        caller: &Caller,
        request: ToolRequest,
    ) -> Result<ToolResponse, ToolError> {
        let ctx = self
            .services
            .execution(&caller.execution)
            .ok_or_else(|| ToolError::not_found(format!("execution {}", caller.execution)))?;
        dispatch(&ctx, &caller.agent, request).await
    }

    /// Executes one tool call given as a name and JSON arguments; returns JSON.
    pub async fn call_json(
        &self,
        caller: &Caller,
        name: &str,
        input: serde_json::Value,
    ) -> Result<serde_json::Value, ToolError> {
        let request = ToolRequest::from_call(name, input)?;
        let response = self.call(caller, request).await?;
        serde_json::to_value(response)
            .map_err(|e| ToolError::new(ToolErrorCode::Internal, e.to_string()))
    }

    /// What waits for the caller, to join to the answer of the tool it called: the messages of
    /// other agents, and the reminder HoneyPot holds for it.
    pub(crate) fn to_attach(&self, caller: &Caller) -> Option<String> {
        let ctx = self.services.execution(&caller.execution)?;
        let mail = ctx.mail_to_attach(&caller.agent);
        let reminder = ctx.reminder_to_attach(&caller.agent);
        match (mail, reminder) {
            (Some(mail), Some(reminder)) => Some(format!("{mail}\n{reminder}")),
            (mail, reminder) => mail.or(reminder),
        }
    }

    /// Information about the calling agent (what its session token stands for).
    pub fn whoami(&self, caller: &Caller) -> Result<AgentInfo, ToolError> {
        let ctx = self
            .services
            .execution(&caller.execution)
            .ok_or_else(|| ToolError::not_found(format!("execution {}", caller.execution)))?;
        ctx.with_agent(&caller.agent, |e| e.info.clone())
            .ok_or_else(|| ToolError::not_found(format!("agent {}", caller.agent)))
    }

    pub async fn ask_human(
        &self,
        caller: &Caller,
        question: &str,
    ) -> Result<HumanAnswer, ToolError> {
        match self
            .call(
                caller,
                ToolRequest::AskHuman {
                    question: question.to_owned(),
                    options: Vec::new(),
                },
            )
            .await?
        {
            ToolResponse::HumanAnswer { answer } => Ok(answer),
            other => Err(unexpected(other)),
        }
    }

    pub async fn write_artifact(
        &self,
        caller: &Caller,
        name: &str,
        content: &str,
    ) -> Result<(), ToolError> {
        self.call(
            caller,
            ToolRequest::WriteArtifact {
                name: name.to_owned(),
                content: Some(content.to_owned()),
                path: None,
            },
        )
        .await
        .map(|_| ())
    }

    pub async fn submit_verdict(
        &self,
        caller: &Caller,
        verdict: Verdict,
        points: Vec<String>,
    ) -> Result<(), ToolError> {
        self.call(
            caller,
            ToolRequest::SubmitVerdict {
                verdict,
                points,
                criteria: Vec::new(),
                checked: Vec::new(),
                remarks: Vec::new(),
            },
        )
        .await
        .map(|_| ())
    }

    pub async fn spawn_agent(
        &self,
        caller: &Caller,
        agent: &str,
        prompt: &str,
        repo: Option<&str>,
    ) -> Result<AgentId, ToolError> {
        match self
            .call(
                caller,
                ToolRequest::SpawnAgent {
                    agent: agent.to_owned(),
                    prompt: prompt.to_owned(),
                    repo: repo.map(str::to_owned),
                    key: None,
                    label: None,
                    worktree: None,
                    items: Vec::new(),
                    optional: false,
                    early_result: false,
                    worker: false,
                    runs_on: Default::default(),
                },
            )
            .await?
        {
            ToolResponse::Spawned { agent, .. } => Ok(agent),
            other => Err(unexpected(other)),
        }
    }

    /// The results known when the wait ends: the failure of another agent cuts it short.
    pub async fn wait_agent(
        &self,
        caller: &Caller,
        agents: Vec<AgentId>,
    ) -> Result<Vec<SubAgentResult>, ToolError> {
        let any = false;
        match (self.call(caller, ToolRequest::WaitAgent { agents, any })).await? {
            ToolResponse::Waited { results, .. } => Ok(results),
            other => Err(unexpected(other)),
        }
    }

    pub async fn complete_step(&self, caller: &Caller) -> Result<(), ToolError> {
        self.call(caller, ToolRequest::CompleteStep { summary: None })
            .await
            .map(|_| ())
    }

    pub async fn list_agents(&self, caller: &Caller) -> Result<Vec<AgentInfo>, ToolError> {
        let request = ToolRequest::ListAgents { models_of: None };
        match self.call(caller, request).await? {
            ToolResponse::Agents { agents, .. } => Ok(agents),
            other => Err(unexpected(other)),
        }
    }
}

fn unexpected(response: ToolResponse) -> ToolError {
    ToolError::new(
        ToolErrorCode::Internal,
        format!("unexpected response {response:?}"),
    )
}
