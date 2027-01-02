//! The conversations the human opens with one more agent of a task of the demo.

use honeypot_core::projection::AgentPulse;
use honeypot_core::{AgentRole, AgentRunStatus, ExecutionId, TaskId};

use super::sample::converse;
use super::{State, board, exec_id};
use crate::board::{RunAgents, TaskAgent};
use crate::{AgentSession, EngineChoice, LaunchOptions, OutgoingMessage};

const MARK: &str = "-chat-";

pub(super) struct Beside {
    task: TaskId,
    run: ExecutionId,
    agent: TaskAgent,
}

/// The task in the id of a run, without what tells its conversations apart.
pub(super) fn task_part(id: &str) -> &str {
    id.split(MARK).next().unwrap_or(id)
}

impl State {
    /// Starts the agent, which answers at once.
    pub(super) fn open_beside(&mut self, task: &TaskId, options: LaunchOptions) -> ExecutionId {
        let number = self.beside.len() + 1;
        let run = ExecutionId::from(format!("{}{MARK}{number}", exec_id(task.as_str())));
        let name = honeypot_config::single_agent(&options.orchestration)
            .unwrap_or(&options.orchestration)
            .to_owned();
        let EngineChoice { harness, model, .. } = options.engine.unwrap_or_default();
        let agent = TaskAgent {
            id: format!("{name}{MARK}{number}"),
            label: Some(name.clone()),
            name,
            step: Some("work".into()),
            role: AgentRole::StepAgent,
            status: AgentRunStatus::Running,
            repo: None,
            parent: None,
            worktree: None,
            worker: false,
            progress: None,
            harness: Some(format!(
                "{} · {}",
                harness.unwrap_or(honeypot_core::HarnessKind::Claude),
                model.unwrap_or_default()
            )),
            last_activity_at: None,
            pulse: AgentPulse::default(),
            wait: None,
            requests: Default::default(),
            shared_files: Vec::new(),
        };
        let mut entries = Vec::new();
        let words = OutgoingMessage {
            text: options.chat.unwrap_or_default(),
            images: Vec::new(),
            hold: false,
            id: None,
        };
        converse(&mut entries, &words, "(réponse simulée de l'agent)");
        self.agent_chats.push((agent.id.clone(), entries));
        self.beside.push(Beside {
            task: task.clone(),
            run: run.clone(),
            agent,
        });
        run
    }

    pub(super) fn runs_beside(&self, task: &TaskId) -> impl Iterator<Item = RunAgents> {
        let of_task = self.beside.iter().filter(move |b| b.task == *task);
        of_task.map(|beside| RunAgents {
            execution: beside.run.clone(),
            live: true,
            agents: vec![beside.agent.clone()],
            accounts: Default::default(),
        })
    }

    pub(super) fn sessions_beside(&self, run: &ExecutionId) -> Option<Vec<AgentSession>> {
        let beside = self.beside.iter().find(|b| b.run == *run)?;
        Some(board::sessions_of(self, vec![beside.agent.clone()]))
    }
}
