//! What several service calls share: journal and lanes, views, tasks and catalog.

use super::*;
use crate::api::{self, ApiCatalogEntry, ApiExecution, ApiTask};
use honeypot_core::{ExecutionId, ExecutionStatus, ProjectId, RequestId, TaskId};
use jiff::Timestamp;
use reqwest::Method;
use serde_json::json;
use std::time::Duration;

impl HttpClient {
    // ------------------------------------------------------------ execution control, planning

    /// Reads the journal events not read yet into the log cache.
    pub(super) fn journal_slot(&self, execution: &ExecutionId) -> Arc<Mutex<ExecLog>> {
        let mut logs = lock(&self.logs);
        if let Some(slot) = logs.get(execution) {
            return slot.clone();
        }
        let slot = Arc::default();
        logs.insert(execution.clone(), Arc::clone(&slot));
        slot
    }

    pub(super) fn read_journal(
        &self,
        execution: &ExecutionId,
        slot: &Mutex<ExecLog>,
    ) -> ClientResult<()> {
        let from = lock(slot).seq + 1;
        let fresh: api::ApiEvents = self.get(&format!(
            "/executions/{}/events?from={from}",
            segment(execution.as_str())
        ))?;
        let mut log = lock(slot);
        for envelope in &fresh.events {
            if envelope.seq <= log.seq {
                continue;
            }
            log.seq = envelope.seq;
            log.activity.record(&envelope.event);
            log.entries.extend(api::log_entry(envelope));
        }
        Ok(())
    }

    /// Lanes of a live execution: its agents and their tool calls. Empty when it ended or the
    /// service is older than the route.
    pub(super) fn lanes(&self, exec: &ApiExecution) -> Vec<LaneView> {
        if exec.is_final() {
            return Vec::new();
        }
        let Ok(agents) = self
            .get::<api::ApiAgents>(&format!("/executions/{}/agents", segment(exec.id.as_str())))
        else {
            return Vec::new();
        };
        // The lanes are as fresh as the log.
        let slot = self.journal_slot(&exec.id);
        let _ = self.read_journal(&exec.id, &slot);
        let waiting: Vec<String> = exec
            .pending
            .iter()
            .filter(|p| p.kind == "permission")
            .filter_map(|p| p.agent.clone())
            .collect();
        let activity = lock(&slot).activity.clone();
        api::lanes(&agents.agents, &activity, &waiting)
    }

    /// Plans the launch of a task at a time typed by the user.
    pub(crate) fn schedule(
        &self,
        task: &TaskId,
        at: &str,
        options: &LaunchOptions,
    ) -> ClientResult<()> {
        let at = api::parse_local_time(at, Timestamp::now())?;
        let repos = (!options.repos.is_empty()).then(|| options.repos.clone());
        self.send_within(
            Method::PUT,
            &format!("/tasks/{}/schedule", segment(task.as_str())),
            Some(&json!({
                "at": at.to_string(),
                "orchestration": options.orchestration,
                "mode": mode_name(options.mode),
                "repos": repos,
                "end": options.end,
                "points": options.points,
                "code": options.code,
                "agent_review": options.agent_review,
            })),
            start_limit(options),
        )?;
        Ok(())
    }

    /// Pauses the execution that asked `request` (the inbox's "pause the task").
    pub(super) fn pause_for(&self, request: &RequestId) -> ClientResult<()> {
        let inbox: api::ApiInbox = self.get("/inbox")?;
        let item = inbox
            .items
            .iter()
            .find(|i| &i.pending.request == request)
            .ok_or_else(|| ClientError::NotFound(request.to_string()))?;
        self.control(&item.execution, ControlAction::Pause)
    }

    // ------------------------------------------------------------ helpers

    pub(super) fn open_tasks<'a>(
        &self,
        batch: &'a BoardReads,
    ) -> ClientResult<&'a crate::service::OpenTasks> {
        batch
            .tasks
            .get_or_init(|| {
                let mut board: api::ApiKanban = self.get("/kanban?activity=true")?;
                let activity = board
                    .activity
                    .take()
                    .map(|runs| runs.into_iter().map(|run| (run.id.clone(), run)).collect());
                Ok(crate::service::OpenTasks {
                    tasks: board.tasks(),
                    activity,
                })
            })
            .as_ref()
            .map_err(Clone::clone)
    }

    pub(crate) fn task_detail(&self, task: &TaskId) -> ClientResult<ApiTask> {
        self.get(&format!("/tasks/{}", segment(task.as_str())))
    }

    /// The execution changed: read it again next time.
    pub(crate) fn forget(&self, id: &ExecutionId) {
        lock(&self.finished).remove(id);
        lock(&self.logs).remove(id);
    }

    /// The cockpit view of any execution of a project.
    pub(crate) fn view_of(
        &self,
        project: &ProjectId,
        id: &ExecutionId,
    ) -> ClientResult<ExecutionView> {
        let (exec, mut view) = self.recorded_view(project, id)?;
        view.lanes = self.lanes(&exec);
        // The header counts the changed files and lines; no diff yet (no worktree) counts zero.
        if let Ok(diff) = self.diff(id) {
            view.diff_stats = api::diff_stats(&diff);
        }
        Ok(view)
    }

    /// What the record of an execution says, without its agents nor its diff.
    pub(crate) fn recorded_view(
        &self,
        project: &ProjectId,
        id: &ExecutionId,
    ) -> ClientResult<(ApiExecution, ExecutionView)> {
        let exec = self.api_execution(id)?;
        let defs = self.definitions(project);
        let view = api::execution_view(&exec, defs.get(&exec.orchestration), Timestamp::now());
        Ok((exec, view))
    }

    pub(super) fn api_execution(&self, id: &ExecutionId) -> ClientResult<ApiExecution> {
        if let Some(exec) = lock(&self.finished).get(id) {
            return Ok(exec.clone());
        }
        let exec: ApiExecution = self.get(&format!("/executions/{}", segment(id.as_str())))?;
        // An interrupted run can go on: it is read again each time.
        if exec.is_final() && exec.status != ExecutionStatus::Interrupted {
            lock(&self.finished).insert(id.clone(), exec.clone());
        }
        Ok(exec)
    }

    /// Catalog entries seen from a project (the root ones when the project left the root folder).
    pub(super) fn catalog(
        &self,
        kind: &str,
        project: Option<&ProjectId>,
    ) -> ClientResult<Vec<ApiCatalogEntry>> {
        if let Some(project) = project {
            let scoped = self.get(&format!(
                "/catalog/{kind}?project={}",
                segment(project.as_str())
            ));
            match scoped {
                Err(ClientError::Api { code, .. }) if code == "unknown_project" => {}
                other => return other,
            }
        }
        self.get(&format!("/catalog/{kind}"))
    }

    /// The orchestrations a project can run, by name. Each card and each run is told with them.
    pub(super) fn definitions(&self, project: &ProjectId) -> Arc<ByName> {
        self.definitions.of(project, || {
            let read = self.catalog("orchestrations", Some(project))?;
            Ok(read.into_iter().map(|e| (e.name, e.definition)).collect())
        })
    }

    pub(crate) fn start_in(
        &self,
        task: &TaskId,
        options: &LaunchOptions,
        revision: Option<&str>,
    ) -> ClientResult<ExecutionId> {
        let mode = mode_name(options.mode);
        // No repo listed means "all of them" for the service.
        let repos = (!options.repos.is_empty()).then(|| options.repos.clone());
        let answer = self.send_within(
            Method::POST,
            &format!("/tasks/{}/executions", segment(task.as_str())),
            Some(&json!({
                "orchestration": options.orchestration,
                "mode": mode,
                "repos": repos,
                "engine": options.engine,
                "points": options.points,
                "end": options.end,
                "code": options.code,
                "agent_review": options.agent_review,
                "revision": revision,
                "chat": options.chat,
            })),
            start_limit(options),
        )?;
        let exec: ApiExecution =
            serde_json::from_str(&answer).map_err(|e| ClientError::BadResponse(e.to_string()))?;
        Ok(exec.id)
    }
}

/// The service brings the chosen commits before it answers, for five minutes at most.
fn start_limit(options: &LaunchOptions) -> Duration {
    if options.code.is_empty() {
        REQUEST_TIMEOUT
    } else {
        Duration::from_secs(330)
    }
}

#[test]
fn an_evicted_log_keeps_its_in_flight_reader_but_restarts_at_one() {
    let mut logs = Recent::<Arc<Mutex<ExecLog>>, 1>::default();
    let old = Arc::new(Mutex::new(ExecLog {
        seq: 42,
        ..Default::default()
    }));
    let id = ExecutionId::from("first");
    logs.insert(id.clone(), old.clone());
    logs.insert("other".into(), Arc::default());
    assert!(logs.get(&id).is_none());
    assert_eq!(lock(&old).seq, 42);
    logs.insert(id.clone(), Arc::default());
    assert_eq!(lock(logs.get(&id).unwrap()).seq, 0);
}
