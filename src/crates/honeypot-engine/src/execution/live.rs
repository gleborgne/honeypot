//! What the UI does with live executions: answers, pause, rewind, cancel, reading.

use std::sync::Arc;

use honeypot_core::answered::DeviceRef;
use honeypot_core::{
    Actor, AnswerSource, ExecutionId, ExecutionState, ExecutionStatus, HarnessKind, HumanAnswer,
    PermissionDecision, PointEdge, RequestId, StepId,
};
use honeypot_store::TaskLayout;

use crate::error::EngineError;
use crate::messages::AnswerOrigin;
use crate::scheduler::QuotaKey;
use crate::sync::lock;
use crate::tools::{AgentId, AgentInfo};

use super::ctx::{ExecutionCtx, GateEdits, ReviewWords};

use super::Engine;

impl Engine {
    pub(super) fn live(&self, execution: &ExecutionId) -> Result<Arc<ExecutionCtx>, EngineError> {
        self.services
            .execution(execution)
            .ok_or_else(|| EngineError::UnknownExecution(execution.clone()))
    }

    /// The same, while its steps run: not a finished run whose agent answers the human.
    fn driven(&self, execution: &ExecutionId) -> Result<Arc<ExecutionCtx>, EngineError> {
        self.live(execution)
            .ok()
            .filter(|ctx| ctx.is_driven())
            .ok_or_else(|| EngineError::UnknownExecution(execution.clone()))
    }

    /// Answers a pending `HumanRequested` (journaled before the step resumes).
    pub fn answer_human(
        &self,
        execution: &ExecutionId,
        request: &RequestId,
        answer: HumanAnswer,
    ) -> Result<(), EngineError> {
        self.live(execution)?.answer_human(
            request,
            answer,
            Actor::Human,
            None,
            ReviewWords::default(),
            AnswerOrigin::default(),
        )
    }

    /// The same for a `human_gate`, with the code the human had before them and what they
    /// wrote on it. Refused when files changed that they did not see.
    pub fn answer_gate(
        &self,
        execution: &ExecutionId,
        request: &RequestId,
        answer: HumanAnswer,
        words: ReviewWords,
    ) -> Result<(), EngineError> {
        self.answer_gate_from(execution, request, answer, words, AnswerOrigin::default())
    }

    /// The same, from a paired phone or with the id of a message: the journal says which one.
    pub fn answer_gate_from(
        &self,
        execution: &ExecutionId,
        request: &RequestId,
        answer: HumanAnswer,
        words: ReviewWords,
        from: impl Into<AnswerOrigin>,
    ) -> Result<(), EngineError> {
        self.live(execution)?
            .answer_human(request, answer, Actor::Human, None, words, from.into())
    }

    /// An agent of a run starts a point, or finished it: keeps the code as it is now, to show
    /// what changed for this point (`ExecutionState::point_marks`). Returns at once; nothing
    /// happens for a run that is over.
    pub fn mark_point(
        &self,
        execution: &ExecutionId,
        agent: &str,
        point: u64,
        round: u32,
        edge: PointEdge,
    ) {
        if let Some(ctx) = self.services.execution(execution) {
            ctx.ask_point_mark(agent, point, round, edge);
        }
    }

    /// What changed by hand since the gate that waits opened. `None` when no gate waits.
    pub fn gate_edits(&self, execution: &ExecutionId) -> Result<Option<GateEdits>, EngineError> {
        self.live(execution)?.gate_edits()
    }

    /// Answers the question of an agent for the human, from something already written.
    pub fn answer_for_human(
        &self,
        execution: &ExecutionId,
        request: &RequestId,
        text: String,
        source: AnswerSource,
    ) -> Result<(), EngineError> {
        self.live(execution)?.answer_human(
            request,
            HumanAnswer::Reply { text },
            Actor::Concierge,
            Some(source),
            ReviewWords::default(),
            AnswerOrigin::default(),
        )
    }

    /// Answers a pending `PermissionRequested`.
    pub fn answer_permission(
        &self,
        execution: &ExecutionId,
        request: &RequestId,
        decision: PermissionDecision,
    ) -> Result<(), EngineError> {
        self.answer_permission_from(execution, request, decision, None, None)
    }

    /// The same. With a `folder`, "always" covers it and not only the file asked: refused when
    /// the request does not edit a file of this folder, or when the folder is too wide.
    /// `device`: the paired phone that answers.
    pub fn answer_permission_from(
        &self,
        execution: &ExecutionId,
        request: &RequestId,
        decision: PermissionDecision,
        folder: Option<&str>,
        device: Option<DeviceRef>,
    ) -> Result<(), EngineError> {
        self.live(execution)?
            .answer_permission(request, decision, folder, device)
    }

    /// The human asks a loop to stop after its current step (`until: human`).
    pub fn request_loop_exit(
        &self,
        execution: &ExecutionId,
        step: &StepId,
    ) -> Result<(), EngineError> {
        self.driven(execution)?.request_loop_exit(step.clone());
        Ok(())
    }

    /// The human pauses a live execution (§8): no new step, agent turn or sub-agent
    /// starts until [`Engine::resume`]; a turn already running ends first (its session is
    /// kept, so the work resumes where it stopped). Journals `Paused`. Idempotent.
    pub fn pause(&self, execution: &ExecutionId) -> Result<(), EngineError> {
        let ctx = self.driven(execution)?;
        if ctx.control.set_paused(true) {
            ctx.set_status(
                ExecutionStatus::Paused,
                Some("paused by the user".to_owned()),
            )?;
        }
        Ok(())
    }

    /// Resumes a paused execution. Journals `Running`. Idempotent.
    pub fn resume(&self, execution: &ExecutionId) -> Result<(), EngineError> {
        let ctx = self.driven(execution)?;
        if ctx.control.set_paused(false) {
            ctx.set_status(ExecutionStatus::Running, None)?;
        }
        Ok(())
    }

    /// Whether the human paused this live execution.
    pub fn is_paused(&self, execution: &ExecutionId) -> bool {
        self.services
            .execution(execution)
            .is_some_and(|ctx| ctx.control.is_paused())
    }

    /// Journal ids of the steps running now, outermost first (loops and
    /// sub-orchestrations hold the steps they run).
    pub fn running_steps(&self, execution: &ExecutionId) -> Vec<StepId> {
        self.services
            .execution(execution)
            .map(|ctx| ctx.control.running_steps())
            .unwrap_or_default()
    }

    /// "Cancel this step" (§8): `step`, or the innermost running step, stops; its agents
    /// are stopped, its pending requests withdrawn, and it fails with the usual
    /// `on_error` semantics (§7). Returns the cancelled step.
    pub fn cancel_step(
        &self,
        execution: &ExecutionId,
        step: Option<&StepId>,
    ) -> Result<StepId, EngineError> {
        self.driven(execution)?.control.cancel_step(step)
    }

    /// "Go back before step `to`" (§8): restores the checkpoint taken before `to` (with a
    /// safety snapshot first) and runs again from there; journals `Rewound`. `to` must have
    /// a checkpoint and belong to the step list of a running step. In current-branch mode,
    /// when other executions share the branch, `force` is needed.
    pub fn rewind(
        &self,
        execution: &ExecutionId,
        to: &StepId,
        force: bool,
    ) -> Result<(), EngineError> {
        let ctx = self.driven(execution)?;
        let has_checkpoint = ctx
            .journal
            .with_state(|s| s.checkpoints.iter().any(|c| &c.step == to));
        if !has_checkpoint {
            return Err(EngineError::NoCheckpoint(to.clone()));
        }
        let blocked = ctx.rollback_blocked();
        if blocked && !force {
            return Err(EngineError::RollbackBlocked);
        }
        ctx.control.rewind(to, blocked)
    }

    /// The accounts of `harness` are worth another try: paused executions resume.
    pub fn restore_quota(&self, harness: HarnessKind) {
        let scheduler = &self.services.scheduler;
        scheduler.restore_quota(&QuotaKey::harness(harness));
        for account in self.services.quota.restore_all(harness) {
            scheduler.restore_quota(&account);
        }
    }

    /// State of a live execution.
    pub fn state(&self, execution: &ExecutionId) -> Option<ExecutionState> {
        self.services
            .execution(execution)
            .map(|ctx| ctx.journal.state())
    }

    /// Reads the state of a live execution without a copy. `read` must not call the engine: the
    /// journal is locked meanwhile.
    pub fn read_state<T>(
        &self,
        execution: &ExecutionId,
        read: impl FnOnce(&ExecutionState) -> T,
    ) -> Option<T> {
        let ctx = self.services.execution(execution)?;
        Some(ctx.journal.with_state(read))
    }

    /// Agents of a live execution (what `list_agents` shows).
    pub fn agents(&self, execution: &ExecutionId) -> Vec<AgentInfo> {
        self.services
            .execution(execution)
            .map(|ctx| ctx.agents())
            .unwrap_or_default()
    }

    /// Files announced by the agents of a live execution (`claim_file`), by path.
    pub fn claims(
        &self,
        execution: &ExecutionId,
    ) -> std::collections::BTreeMap<String, Vec<AgentId>> {
        self.services
            .execution(execution)
            .map(|ctx| ctx.claims())
            .unwrap_or_default()
    }

    /// The executions whose steps run now.
    pub fn live_executions(&self) -> Vec<ExecutionId> {
        lock(&self.services.executions)
            .iter()
            .filter(|(_, ctx)| ctx.is_driven())
            .map(|(id, _)| id.clone())
            .collect()
    }

    /// The live ones, and the finished ones with an agent that answers the human.
    pub fn open_executions(&self) -> Vec<ExecutionId> {
        lock(&self.services.executions).keys().cloned().collect()
    }

    /// Cancels a live execution: its task stops, its agents are released, and
    /// `Cancelled` is journaled. A finished one only stops the agents that answer the human.
    pub async fn cancel(&self, execution: &ExecutionId) -> Result<(), EngineError> {
        let ctx = self.live(execution)?;
        // One at a time: who comes second waits, and finds the run ended.
        let _alone = ctx.cancelling.lock().await;
        let driven = ctx.is_driven();
        let talks = ctx.stop_talks("cancelled by the user").await;
        super::control::processes_gone(talks.iter()).await;
        if !driven {
            return Ok(());
        }
        // Left there: whoever asked may go away before the end, and another one asks again.
        let driver = lock(&ctx.abort).clone();
        if let Some(driver) = &driver {
            driver.abort();
        }
        let agents = ctx.shutdown_agents().await;
        super::control::processes_gone(driver.iter().chain(&agents)).await;
        ctx.settle_point_marks().await;
        ctx.tell_the_other_runs();
        // Written before the run leaves the memory: who finds it gone finds it finished. It may
        // have come to its end by itself meanwhile, or somebody else cancelled it.
        let journaled = match ctx.journal.with_state(|state| state.is_finished()) {
            true => Ok(()),
            false => ctx.set_status(ExecutionStatus::Cancelled, None),
        };
        ctx.driver_left();
        ctx.done.send_replace(true);
        journaled
    }

    /// The service stops: nothing more starts, and the processes of the agents and of the
    /// chats get the time to end by themselves. Journals nothing for the executions: the next
    /// start finds them interrupted, their agents ready to go on.
    pub async fn shut_down(&self) {
        let live: Vec<Arc<ExecutionCtx>> =
            lock(&self.services.executions).values().cloned().collect();
        let mut stopped = Vec::new();
        for ctx in live {
            ctx.control.set_paused(true);
            stopped.extend(ctx.stop_talks("the service stops").await);
            let driver = lock(&ctx.abort).take();
            if let Some(driver) = driver {
                driver.abort();
                stopped.push(driver);
            }
            stopped.extend(ctx.shutdown_agents().await);
        }
        tokio::join!(
            super::control::processes_gone(stopped.iter()),
            self.stop_chats(super::control::STOP_LIMIT),
        );
    }

    /// At service start: marks the unfinished executions of the task in `folder` as
    /// `Interrupted` (live ones excepted). Returns their ids.
    pub fn recover_interrupted(
        &self,
        folder: &TaskLayout,
    ) -> Result<Vec<ExecutionId>, EngineError> {
        let live: Vec<ExecutionId> = self.open_executions();
        crate::recovery::mark_interrupted(folder, &live)
    }
}
