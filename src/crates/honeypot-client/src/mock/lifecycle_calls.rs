//! [`LifecycleClient`] of the mock.

use super::*;
use honeypot_core::{ExecutionId, ExecutionStatus, TaskId};

impl LifecycleClient for MockClient {
    fn task_info(&self, task: &TaskId) -> ClientResult<TaskInfo> {
        let s = self.lock();
        let card = s
            .tasks
            .iter()
            .find(|t| &t.id == task)
            .ok_or_else(|| ClientError::NotFound(task.to_string()))?;
        let (description, criteria) = s.details.get(task).cloned().unwrap_or_else(|| {
            (
                format!(
                    "{}.\n\nLe comportement actuel gêne les utilisateurs du back-office : \
                     voir le ticket pour le contexte.",
                    card.title
                ),
                vec![
                    "les tests existants passent".into(),
                    "le comportement est couvert par un test".into(),
                ],
            )
        });
        let ticket = card.ticket.as_ref().map(|t| {
            let number: String = t.chars().filter(char::is_ascii_digit).collect();
            format!("https://dev.azure.com/demo/honeypot/_workitems/edit/{number}")
        });
        let mut executions = Vec::new();
        if let Some(status) = card.status {
            executions.push(ExecutionSummary {
                id: exec_id(task.as_str()),
                orchestration: card.orchestration.clone(),
                status: Some(status),
                minutes_ago: card.minutes.unwrap_or(40),
            });
        }
        if task.as_str() == "t-journal" {
            executions.push(ExecutionSummary {
                id: ExecutionId::from(OLDER_EXEC),
                orchestration: card.orchestration.clone(),
                status: Some(ExecutionStatus::Failed),
                minutes_ago: 2 * 1440,
            });
        }
        Ok(TaskInfo {
            description,
            criteria,
            ticket,
            executions,
        })
    }

    fn execution_by_id(
        &self,
        task: &TaskId,
        execution: &ExecutionId,
    ) -> ClientResult<ExecutionView> {
        let s = self.lock();
        let card = s
            .tasks
            .iter()
            .find(|t| &t.id == task)
            .ok_or_else(|| ClientError::NotFound(task.to_string()))?;
        if execution.as_str() == OLDER_EXEC && task.as_str() == "t-journal" {
            let mut older = card.clone();
            older.steps_done = 2;
            return Ok(execution_view(
                &s,
                &older,
                execution.clone(),
                ExecutionStatus::Failed,
            ));
        }
        match card.status {
            Some(status) if *execution == exec_id(task.as_str()) => {
                Ok(execution_view(&s, card, execution.clone(), status))
            }
            _ => Err(ClientError::NotFound(execution.to_string())),
        }
    }

    fn quotas(&self) -> ClientResult<Vec<QuotaState>> {
        let s = self.lock();
        Ok(vec![
            QuotaState {
                quota: "claude".into(),
                paused: s.claude_paused,
                running: 3,
                queued: u32::from(s.claude_paused),
                limit: Some(4),
            },
            QuotaState {
                quota: "codex".into(),
                paused: false,
                running: 3,
                queued: 1,
                limit: Some(3),
            },
        ])
    }

    fn cancel_execution(&self, execution: &ExecutionId) -> ClientResult<()> {
        let mut s = self.lock();
        let card = s.task_mut(&task_of_exec(execution))?;
        if card.status.is_none_or(api::is_final) {
            return Err(ClientError::Api {
                code: "not_running".into(),
                message: "the execution is not running".into(),
            });
        }
        card.status = Some(ExecutionStatus::Cancelled);
        s.changed();
        Ok(())
    }

    fn rewind(&self, execution: &ExecutionId, _step: &str, force: bool) -> ClientResult<()> {
        let mut s = self.lock();
        let task = task_of_exec(execution);
        // The demo task `t-cache` shares its branch with another execution.
        if task.as_str() == "t-cache" && !force {
            return Err(ClientError::Api {
                code: "rollback_blocked".into(),
                message: "other executions work on the same branch".into(),
            });
        }
        let card = s.task_mut(&task)?;
        card.steps_done = card.steps_done.saturating_sub(1);
        card.status = Some(ExecutionStatus::Running);
        s.changed();
        Ok(())
    }

    fn retry_quota(&self, quota: &str) -> ClientResult<()> {
        let mut s = self.lock();
        if quota == "claude" {
            s.claude_paused = false;
            for card in &mut s.tasks {
                if card.status == Some(ExecutionStatus::PausedQuota) {
                    card.status = Some(ExecutionStatus::Running);
                }
            }
        }
        s.changed();
        Ok(())
    }
}
