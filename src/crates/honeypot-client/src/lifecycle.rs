//! The lifecycle of an execution seen from the cockpit (§8): the history of a task, an older
//! execution, the paused quotas, and the actions on a whole execution (cancel it, go back
//! before a step with or without force, retry a paused quota).
//!
//! [`LifecycleClient`] is a supertrait of [`ServiceClient`]; the HTTP and cached
//! implementations live here, the demo one in `mock.rs`.

use honeypot_core::{ExecutionId, ExecutionStatus, StepId, TaskId};
use jiff::Timestamp;
use reqwest::Method;
use serde_json::json;

use super::cache::{CachedClient, Key, Value};
use super::http::{HttpClient, segment};
use super::{ClientError, ClientResult, ExecutionView, api};

/// Who an agent of a step is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AgentRole {
    /// The agent of an `agent` step (or of a loop body).
    Step,
    /// The supervisor of a `supervised` step.
    Supervisor,
    /// An agent the supervisor may call.
    SubAgent,
}

/// An agent that works on a step, with the harness and model it runs on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StepAgent {
    pub name: String,
    pub harness: String,
    pub model: Option<String>,
    pub role: AgentRole,
}

/// Why an agent waits for a slot (§4).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QueueReason {
    /// Its harness quota is exhausted: nothing starts until it comes back.
    QuotaPaused,
    /// The project already runs its maximum of agents.
    ProjectLimit(u32),
    /// The harness already runs its maximum of agents.
    HarnessLimit(u32),
    /// HoneyPot already runs its maximum of agents.
    TotalLimit(u32),
    /// The task already has its maximum of working agents.
    TaskLimit(u32),
    /// Next in line: it starts at once.
    Ready,
}

/// An agent of the execution waiting for a slot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QueuedStep {
    pub step: Option<StepId>,
    /// `claude`, or `claude/work` for a named account.
    pub quota: String,
    pub reason: QueueReason,
}

/// One execution of a task, for its history.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExecutionSummary {
    pub id: ExecutionId,
    pub orchestration: String,
    /// `None` when the service could not read its journal.
    pub status: Option<ExecutionStatus>,
    pub minutes_ago: u32,
}

/// What the cockpit shows of a task besides its execution.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TaskInfo {
    pub description: String,
    pub criteria: Vec<String>,
    /// The ticket link (an URL) or reference.
    pub ticket: Option<String>,
    /// Every execution of the task, newest first.
    pub executions: Vec<ExecutionSummary>,
}

/// One harness quota of the scheduler (§4).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuotaState {
    /// `claude`, or `claude/work` for a named account.
    pub quota: String,
    /// Exhausted: nothing starts on it until it comes back or "Retry now".
    pub paused: bool,
    pub running: u32,
    pub queued: u32,
    pub limit: Option<u32>,
}

/// The lifecycle calls of the cockpit.
pub trait LifecycleClient {
    /// Description, criteria, ticket and executions of a task.
    fn task_info(&self, task: &TaskId) -> ClientResult<TaskInfo>;
    /// Any execution of a task, the older ones included.
    fn execution_by_id(
        &self,
        task: &TaskId,
        execution: &ExecutionId,
    ) -> ClientResult<ExecutionView>;
    /// The harness quotas, paused or not.
    fn quotas(&self) -> ClientResult<Vec<QuotaState>>;
    /// Cancels the whole execution: its agents stop, it ends `cancelled`.
    fn cancel_execution(&self, execution: &ExecutionId) -> ClientResult<()>;
    /// Cancels several runs of one task. One that is over meanwhile is not an error; the others
    /// are cancelled even when one refuses, and the first refusal is told.
    fn cancel_executions(&self, executions: &[ExecutionId]) -> ClientResult<()> {
        let mut told = Ok(());
        for execution in executions {
            match self.cancel_execution(execution) {
                Err(ClientError::Api { code, .. }) if code == "not_running" => {}
                Err(error) if told.is_ok() => told = Err(error),
                _ => {}
            }
        }
        told
    }
    /// Goes back before a step (the id of a checkpoint). Without `force`, the service refuses
    /// with `rollback_blocked` while other executions work on the same branch.
    fn rewind(&self, execution: &ExecutionId, step: &str, force: bool) -> ClientResult<()>;
    /// "Retry now" on a paused quota (`claude` or `claude/work`).
    fn retry_quota(&self, quota: &str) -> ClientResult<()>;
}

// ---------------------------------------------------------------- HTTP

impl LifecycleClient for HttpClient {
    fn task_info(&self, task: &TaskId) -> ClientResult<TaskInfo> {
        let detail = self.task_detail(task)?;
        Ok(api::task_info(&detail, Timestamp::now()))
    }

    fn execution_by_id(
        &self,
        task: &TaskId,
        execution: &ExecutionId,
    ) -> ClientResult<ExecutionView> {
        let project = self.task_detail(task)?.project;
        self.view_of(&project, execution)
    }

    fn quotas(&self) -> ClientResult<Vec<QuotaState>> {
        let harnesses: api::ApiHarnesses = self.get("/harnesses")?;
        Ok(harnesses.harnesses.iter().map(api::quota_state).collect())
    }

    fn cancel_execution(&self, execution: &ExecutionId) -> ClientResult<()> {
        self.send(
            Method::POST,
            &format!("/executions/{}/cancel", segment(execution.as_str())),
            Some(&json!({})),
        )?;
        self.forget(execution);
        Ok(())
    }

    fn rewind(&self, execution: &ExecutionId, step: &str, force: bool) -> ClientResult<()> {
        self.send(
            Method::POST,
            &format!("/executions/{}/rewind", segment(execution.as_str())),
            Some(&json!({ "step": step, "force": force })),
        )?;
        self.forget(execution);
        Ok(())
    }

    fn retry_quota(&self, quota: &str) -> ClientResult<()> {
        self.send(
            Method::POST,
            &format!("/harnesses/{}/retry", segment(quota)),
            Some(&json!({})),
        )?;
        Ok(())
    }
}

// ---------------------------------------------------------------- cache

impl LifecycleClient for CachedClient {
    fn task_info(&self, task: &TaskId) -> ClientResult<TaskInfo> {
        self.read(Key::TaskInfo(task.clone()), |v| match v {
            Value::TaskInfo(x) => Some(x.as_ref().clone()),
            _ => None,
        })
    }

    fn execution_by_id(
        &self,
        task: &TaskId,
        execution: &ExecutionId,
    ) -> ClientResult<ExecutionView> {
        self.read(
            Key::ExecutionById(task.clone(), execution.clone()),
            |v| match v {
                Value::Execution(Some(x)) => Some(x.as_ref().clone()),
                _ => None,
            },
        )
    }

    fn quotas(&self) -> ClientResult<Vec<QuotaState>> {
        self.read(Key::Quotas, |v| match v {
            Value::Quotas(x) => Some(x.clone()),
            _ => None,
        })
    }

    fn cancel_execution(&self, execution: &ExecutionId) -> ClientResult<()> {
        self.wrote(self.inner().cancel_execution(execution))
    }

    fn rewind(&self, execution: &ExecutionId, step: &str, force: bool) -> ClientResult<()> {
        self.wrote(self.inner().rewind(execution, step, force))
    }

    fn retry_quota(&self, quota: &str) -> ClientResult<()> {
        self.wrote(self.inner().retry_quota(quota))
    }
}
