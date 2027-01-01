//! [`ServiceClient`] of the mock.

use super::*;
use honeypot_core::{ChatId, ExecutionId, ExecutionStatus, ProjectId, RequestId, StepId, TaskId};
use jiff::Timestamp;
use std::sync::mpsc::{Receiver, channel};

impl ServiceClient for MockClient {
    fn projects(&self) -> ClientResult<Vec<ProjectSummary>> {
        let s = self.lock();
        let active = |p: &str| {
            s.tasks
                .iter()
                .filter(|t| {
                    t.project.as_str() == p
                        && !matches!(
                            t.status,
                            Some(ExecutionStatus::Succeeded | ExecutionStatus::Cancelled)
                        )
                })
                .count()
        };
        let mk = |id: &str, repos: &[&str]| ProjectSummary {
            id: ProjectId::from(id),
            name: mock_project_name(id),
            repos: repos.iter().map(|r| r.to_string()).collect(),
            folders: repos
                .iter()
                .map(|r| format!("/home/demo/projets/{r}"))
                .collect(),
            active_tasks: active(id),
        };
        let mut projects = vec![
            mk("honeypot", &["honeypot-core", "honeypot-ui"]),
            mk("inwink-front", &["front", "design-system"]),
            mk("api-events", &["api", "workers"]),
            mk("api", &["api"]),
            mk("site-web", &["site"]),
        ];
        projects.retain(|p| !s.removed.contains(&p.id));
        projects.extend(s.added.iter().map(|p| mk(p.as_str(), &["main"])));
        drop(s);
        // The name written in the file wins: it may have been changed.
        let config = self.config_state();
        for project in &mut projects {
            if let Some((file, _)) = config.projects.get(&project.id) {
                project.name.clone_from(&file.name);
            }
        }
        Ok(projects)
    }

    fn addable_projects(&self) -> ClientResult<Vec<ProjectId>> {
        let s = self.lock();
        Ok(ADDABLE
            .iter()
            .map(|p| ProjectId::from(*p))
            .filter(|p| !s.added.contains(p))
            .chain(s.removed.iter().cloned())
            .collect())
    }

    fn add_project(&self, project: &ProjectId) -> ClientResult<()> {
        let mut s = self.lock();
        if s.removed.contains(project) {
            s.removed.retain(|p| p != project);
            s.changed();
            return Ok(());
        }
        if !ADDABLE.contains(&project.as_str()) {
            return Err(ClientError::NotFound(project.to_string()));
        }
        if !s.added.contains(project) {
            s.added.push(project.clone());
        }
        s.changed();
        Ok(())
    }

    fn remove_project(&self, project: &ProjectId) -> ClientResult<()> {
        let mut s = self.lock();
        let listed = BASE_PROJECTS.contains(&project.as_str()) && !s.removed.contains(project)
            || s.added.contains(project);
        if !listed {
            return Err(ClientError::Api {
                code: "unknown_project".into(),
                message: format!("project {project} is not added"),
            });
        }
        if crate::facts::running_executions(&s.tasks, project) > 0 {
            return Err(ClientError::Api {
                code: "project_busy".into(),
                message: format!("project {project} has running executions"),
            });
        }
        s.tree.place(project, None);
        if s.added.contains(project) {
            s.added.retain(|p| p != project);
        } else {
            s.removed.push(project.clone());
        }
        s.changed();
        Ok(())
    }

    fn counters(&self) -> ClientResult<Counters> {
        let s = self.lock();
        let count = |st: ExecutionStatus| s.tasks.iter().filter(|t| t.status == Some(st)).count();
        Ok(Counters {
            running: count(ExecutionStatus::Running),
            queued: count(ExecutionStatus::Queued),
            harnesses: vec![
                HarnessUsage {
                    name: "Claude".into(),
                    used: 3,
                    total: 4,
                },
                HarnessUsage {
                    name: "Codex".into(),
                    used: 2,
                    total: 3,
                },
            ],
        })
    }

    fn kanban(&self) -> ClientResult<Vec<TaskCard>> {
        Ok(self.lock().tasks.clone())
    }

    fn start_execution(&self, task: &TaskId, options: LaunchOptions) -> ClientResult<ExecutionId> {
        self.check_launch(task, &options)?;
        let mut s = self.lock();
        s.reopen(task);
        if options.chat.is_some() {
            s.task_mut(task)?;
            let run = s.open_beside(task, options);
            s.changed();
            return Ok(run);
        }
        let steps_total = s
            .orchestrations
            .iter()
            .find(|o| o.id == options.orchestration)
            .map(|o| o.steps.len());
        let card = s.task_mut(task)?;
        card.status = Some(ExecutionStatus::Running);
        card.orchestration = options.orchestration;
        if let Some(n) = steps_total {
            card.steps_total = n;
        }
        card.steps_done = 0;
        card.minutes = Some(0);
        card.badges.clear();
        let project = card.project.clone();
        s.agent_review.at_launch(&project, options.agent_review);
        s.agent_review.stop(task);
        let points = s.points.entry(task.clone()).or_default();
        points.launch(&options.points, &exec_id(task.as_str()));
        s.changed();
        Ok(exec_id(task.as_str()))
    }

    fn closed_tasks(&self) -> ClientResult<Vec<ClosedTask>> {
        Ok(self
            .lock()
            .closed
            .iter()
            .map(|(card, at)| ClosedTask {
                id: card.id.clone(),
                project: card.project.clone(),
                title: card.title.clone(),
                closed_at: Some(*at),
            })
            .collect())
    }

    fn close_task(&self, _: &ProjectId, task: &TaskId) -> ClientResult<Vec<ReleasedLine>> {
        let mut s = self.lock();
        let card = s.task_mut(task)?.clone();
        if card.status.is_some_and(|status| !api::is_final(status)) {
            return Err(ClientError::Api {
                code: "execution_active".into(),
                message: "the task has an execution in progress".into(),
            });
        }
        s.tasks.retain(|t| &t.id != task);
        s.snoozed.remove(task);
        s.closed.retain(|(card, _)| &card.id != task);
        s.closed.insert(0, (card, Timestamp::now()));
        s.changed();
        let exec = exec_id(task.as_str());
        let line = |kind: &str, target: String, outcome, reason: Option<&str>| ReleasedLine {
            kind: kind.into(),
            repo: Some("app".into()),
            target,
            outcome,
            reason: reason.map(Into::into),
            error: None,
        };
        Ok(vec![
            line(
                "worktree",
                format!("…/executions/{exec}/worktrees/app"),
                ReleaseOutcome::Freed,
                None,
            ),
            line(
                "checkpoint_refs",
                format!("refs/honeypot/{exec}/"),
                ReleaseOutcome::Freed,
                None,
            ),
            line(
                "branch",
                format!("hp/{exec}"),
                ReleaseOutcome::Kept,
                Some("unmerged"),
            ),
        ])
    }

    fn end_task(&self, project: &ProjectId, task: &TaskId) -> ClientResult<Vec<ReleasedLine>> {
        let live = (self.lock().task_mut(task)?.status).is_some_and(|s| !api::is_final(s));
        if live {
            self.cancel_execution(&exec_id(task.as_str()))?;
        }
        self.close_task(project, task)
    }

    fn reopen_task(&self, _: &ProjectId, task: &TaskId) -> ClientResult<()> {
        let mut s = self.lock();
        s.card(task)?;
        s.reopen(task);
        s.changed();
        Ok(())
    }

    fn snooze_task(&self, task: &TaskId, hours: u32) -> ClientResult<()> {
        let mut s = self.lock();
        s.card(task)?;
        s.reopen(task);
        let now = Timestamp::now();
        let until = now + jiff::SignedDuration::from_hours(hours.into());
        s.snoozed.insert(task.clone(), (now, until));
        s.changed();
        Ok(())
    }

    fn unsnooze_task(&self, task: &TaskId) -> ClientResult<()> {
        let mut s = self.lock();
        s.snoozed.remove(task);
        s.changed();
        Ok(())
    }

    fn pin_task(&self, task: &TaskId, on: bool) -> ClientResult<()> {
        let mut s = self.lock();
        s.card(task)?;
        s.pinned.remove(task);
        if on {
            s.pinned.insert(task.clone(), Timestamp::now());
        }
        s.changed();
        Ok(())
    }

    fn task_fields(&self, task: &TaskId) -> ClientResult<TaskFields> {
        let s = self.lock();
        let (card, _) = s.card(task)?;
        let (project, title, depends_on) = (
            card.project.clone(),
            card.title.clone(),
            card.depends_on.first().cloned(),
        );
        let (description, criteria) = s.details.get(task).cloned().unwrap_or_default();
        Ok(TaskFields {
            project,
            title,
            description,
            criteria,
            depends_on,
        })
    }

    fn execution(&self, task: &TaskId) -> ClientResult<Option<ExecutionView>> {
        let s = self.lock();
        let (card, _) = s.card(task)?;
        let Some(status) = card.status else {
            return Ok(None);
        };
        Ok(Some(execution_view(
            &s,
            card,
            exec_id(task.as_str()),
            status,
        )))
    }

    fn control(&self, execution: &ExecutionId, action: ControlAction) -> ClientResult<()> {
        let mut s = self.lock();
        let task = task_of_exec(execution);
        match action {
            ControlAction::Pause => s.task_mut(&task)?.status = Some(ExecutionStatus::Paused),
            ControlAction::Resume => {
                let card = s.task_mut(&task)?;
                if !matches!(
                    card.status,
                    Some(
                        ExecutionStatus::Paused
                            | ExecutionStatus::Interrupted
                            | ExecutionStatus::PausedQuota
                    )
                ) {
                    return Err(ClientError::Api {
                        code: "not_running".into(),
                        message: "the execution is not running".into(),
                    });
                }
                card.status = Some(ExecutionStatus::Running);
            }
            ControlAction::CancelStep => {
                let card = s.task_mut(&task)?;
                card.steps_done = card.steps_done.saturating_sub(1);
            }
        }
        s.changed();
        Ok(())
    }

    fn send_message(
        &self,
        execution: &ExecutionId,
        agent: &str,
        message: OutgoingMessage,
    ) -> ClientResult<MessageDelivery> {
        self.demo_send_message(execution, agent, message)
    }

    fn sessions(&self, execution: &ExecutionId) -> ClientResult<Vec<AgentSession>> {
        self.demo_sessions(execution)
    }

    fn transcript(&self, execution: &ExecutionId, agent: &str) -> ClientResult<AgentTranscript> {
        self.demo_transcript(execution, agent)
    }

    fn log(&self, _execution: &ExecutionId) -> ClientResult<Vec<LogEntry>> {
        Ok(self.lock().log.clone())
    }

    fn diff(&self, execution: &ExecutionId) -> ClientResult<DiffData> {
        if let Some(review) = self.review_diff(execution) {
            return review;
        }
        if let Some(diff) = self.guide_run_diff(execution) {
            return Ok(diff);
        }
        if let Some(diff) = self.agent_review_diff(execution) {
            return Ok(diff);
        }
        Ok(DiffData {
            files: vec![
                sample_diff("src/tickets/azure.rs", 42, 3),
                sample_diff("src/tickets/mapping.rs", 18, 6),
                sample_diff("src/tickets/mod.rs", 6, 0),
                sample_diff("crates/honeypot-service/src/api.rs", 21, 9),
                sample_diff("tests/azure_fake_server.rs", 64, 0),
            ],
        })
    }

    fn artifact(&self, _execution: &ExecutionId, name: &str) -> ClientResult<String> {
        Ok(match name {
            "task.md" => "# Import des tickets Azure DevOps\n\nQuand je colle un lien de ticket Azure DevOps, HoneyPot crée la tâche avec le titre, la description et les critères du ticket.\n\n## Critères de réussite\n1. Coller un lien de ticket crée une tâche avec ce lien.\n2. Le lien est visible sur la carte et dans task.md.\n",
            "plan.md" => "# Plan en 4 étapes\n\n1. Lire un lien Azure DevOps et en extraire l'organisation, le projet et l'identifiant.\n2. Appeler l'API pour lire le titre, la description et les critères du ticket.\n3. Créer la tâche avec ces champs, et garder le lien dans task.md.\n4. Ajouter un test avec un faux serveur Azure DevOps.\n\n```mermaid\nsequenceDiagram\n  participant H as HoneyPot\n  participant A as Azure DevOps\n  H->>A: Lire le ticket\n  A-->>H: Titre, description, critères\n  H->>H: Créer la tâche\n```\n",
            "ado_mapping.json" => "{\n  \"System.Title\": \"title\",\n  \"System.Description\": \"description\",\n  \"Microsoft.VSTS.Common.AcceptanceCriteria\": \"criteria\"\n}\n",
            "execution.diff" => "diff --git a/src/tickets/azure.rs b/src/tickets/azure.rs\n@@ -1,3 +1,45 @@\n(…)\n",
            other => return Err(ClientError::NotFound(other.to_owned())),
        }
        .to_owned())
    }

    fn inbox(&self) -> ClientResult<Vec<Decision>> {
        Ok(self.lock().decisions.clone())
    }

    fn dismiss_alert(&self, alert: &RequestId) -> ClientResult<()> {
        let mut s = self.lock();
        s.decisions
            .retain(|d| !(&d.id == alert && matches!(d.body, DecisionBody::StuckAlert { .. })));
        s.changed();
        Ok(())
    }

    fn answer(&self, request: &RequestId, answer: AnswerRequest) -> ClientResult<()> {
        self.answer_review(request, answer, false)
    }

    fn review(&self, task: &TaskId) -> ClientResult<ReviewView> {
        let code = self.review_code(&exec_id(task.as_str()))?;
        let s = self.lock();
        let card = s
            .tasks
            .iter()
            .find(|t| &t.id == task)
            .ok_or_else(|| ClientError::NotFound(task.to_string()))?;
        if card.status != Some(ExecutionStatus::WaitingReview) {
            return Err(ClientError::NotFound(format!("review of {task}")));
        }
        let with_verdict = s.with_verdict;
        let view = ReviewView {
            task: task.clone(),
            execution: exec_id(task.as_str()),
            project: card.project.clone(),
            title: card.title.clone(),
            step: StepId::from("relecture-humaine"),
            step_index: 5,
            steps_total: 7,
            summary_md: "Le thème sombre couvre les 14 écrans du back-office. Les couleurs passent par des variables : un seul fichier change le thème.\n\n- Les contrastes passent le seuil d'accessibilité (4,5 pour 1).\n- Point ouvert : les graphiques gardent un fond blanc. L'agent propose une tâche à part.\n".into(),
            verdict: with_verdict.then(sample_verdict),
            criteria: if with_verdict {
                sample_verdict_criteria()
            } else {
                vec![
                    "Tous les écrans du back-office suivent le thème.".to_owned(),
                    "Les contrastes passent 4,5 pour 1.".to_owned(),
                ]
                .into_iter()
                .map(|text| CriterionView { text, proof: Proof::ToVerify, checked: false, comment: None })
                .collect()
            },
            worktrees: vec![Worktree {
                repo: "back-office".into(),
                branch: Some("honeypot/theme-sombre".into()),
                path: "C:/Users/demo/HoneyPot/worktrees/theme-sombre".into(),
            }],
            rollback: Some(Checkpoint {
                id: "implementation".into(),
                label: CheckpointLabel::BeforeStep(StepId::from("implementation")),
                minutes_ago: 52,
            }),
            diff: theme_diff(),
            code,
        };
        drop(s);
        let view = super::agent_review::code::review_view(view);
        Ok(self.guide_review(task, view))
    }

    fn orchestrations(&self) -> ClientResult<Vec<OrchestrationSummary>> {
        // Every file of the demo root folder, projects included (the launch dialog's list).
        Ok(self.config_state().orchestration_summaries(None, true))
    }

    fn orchestrations_in(
        &self,
        project: Option<&ProjectId>,
    ) -> ClientResult<Vec<OrchestrationSummary>> {
        Ok(self.config_state().orchestration_summaries(project, false))
    }

    fn agents(&self, project: Option<&ProjectId>) -> ClientResult<Vec<AgentDetail>> {
        // The files of the demo root folder: what the agent editor writes is listed at once.
        Ok(self.config_state().agent_details(project))
    }

    fn reload_catalog(&self) -> ClientResult<()> {
        Ok(())
    }

    fn project_settings(&self, project: &ProjectId) -> ClientResult<ProjectSettings> {
        let agent = |name: &str, harness: &str, model: &str, permissions, scope| AgentSetting {
            name: name.into(),
            harness: harness.into(),
            model: model.into(),
            permissions,
            scope,
        };
        Ok(ProjectSettings {
            id: project.clone(),
            home: format!("~/HoneyPot/projects/{project}"),
            repos: vec![
                RepoSetting {
                    name: "honeypot-core".into(),
                    path: "~/code/honeypot-core".into(),
                    setup: "cargo fetch".into(),
                },
                RepoSetting {
                    name: "honeypot-ui".into(),
                    path: "~/code/honeypot-ui".into(),
                    setup: "cargo fetch".into(),
                },
            ],
            agents: vec![
                agent(
                    "analyste",
                    "Claude Code",
                    "opus",
                    PermissionProfile::ReadOnly,
                    Scope::Global,
                ),
                agent(
                    "superviseur",
                    "Claude Code",
                    "opus",
                    PermissionProfile::ReadPlusTools,
                    Scope::Global,
                ),
                agent(
                    "dev",
                    "Codex (ACP)",
                    "gpt-5",
                    PermissionProfile::WriteWorktree,
                    Scope::Project,
                ),
                agent(
                    "relecteur",
                    "Claude Code",
                    "opus",
                    PermissionProfile::ReadOnly,
                    Scope::Global,
                ),
                agent(
                    "chat",
                    "Claude Code",
                    "sonnet",
                    PermissionProfile::WriteHome,
                    Scope::Project,
                ),
            ],
        })
    }

    fn global_settings(&self) -> ClientResult<GlobalSettings> {
        Ok(crate::mock::settings::mock_settings())
    }

    fn save_global_settings(&self, settings: MachineSettings) -> ClientResult<GlobalSettings> {
        crate::mock::settings::mock_save(settings)
    }

    fn harness_health(&self) -> ClientResult<Vec<HarnessHealth>> {
        Ok(crate::mock::settings::mock_health())
    }

    fn concierge(&self) -> ClientResult<Option<crate::concierge::ConciergeView>> {
        Ok(Some(self.lock().concierge.view.clone()))
    }

    fn request_digest(&self) -> ClientResult<()> {
        self.demo_request_digest()
    }

    fn create_concierge_agent(
        &self,
        draft: crate::concierge::AgentDraft,
    ) -> ClientResult<crate::concierge::ConciergeWrite> {
        self.demo_create_concierge_agent(draft)
    }

    fn update_concierge_agent(
        &self,
        patch: crate::concierge::AgentPatch,
    ) -> ClientResult<crate::concierge::ConciergeWrite> {
        self.demo_update_concierge_agent(patch)
    }

    fn concierge_settings(&self) -> ClientResult<crate::concierge::ConciergeSettings> {
        Ok(self.lock().concierge.settings.clone())
    }

    fn save_concierge_settings(
        &self,
        settings: crate::concierge::ConciergeSettings,
    ) -> ClientResult<crate::concierge::ConciergeSettings> {
        self.demo_save_concierge_settings(settings)
    }

    fn chats(&self, project: &ProjectId) -> ClientResult<Vec<ChatSummary>> {
        self.demo_chats(project)
    }

    fn chat(&self, chat: &ChatId) -> ClientResult<ChatDetail> {
        self.demo_chat(chat)
    }

    fn create_chat(&self, project: &ProjectId, options: NewChat) -> ClientResult<ChatId> {
        self.demo_create_chat(project, options)
    }

    fn send_chat(&self, chat: &ChatId, message: OutgoingMessage) -> ClientResult<MessageDelivery> {
        self.demo_send_chat(chat, message)
    }

    fn answer_chat(&self, chat: &ChatId, request: &RequestId, allow: bool) -> ClientResult<()> {
        self.demo_answer_chat(chat, request, allow)
    }

    fn stop_chat(&self, chat: &ChatId) -> ClientResult<()> {
        self.demo_stop_chat(chat)
    }

    fn delete_chat(&self, chat: &ChatId) -> ClientResult<()> {
        self.demo_delete_chat(chat)
    }

    /// The demo serves the same gradient for every image.
    fn attachment(&self, source: &AttachmentSource, file: &str) -> ClientResult<Vec<u8>> {
        if let AttachmentSource::Task(_, task) = source {
            return self
                .task_file(task, file)
                .ok_or_else(|| ClientError::NotFound(file.into()));
        }
        Ok(sample_png())
    }

    fn subscribe(&self) -> Receiver<ServiceEvent> {
        let (tx, rx) = channel();
        self.lock().subscribers.push(tx);
        rx
    }
}

impl MockClient {
    /// `chosen`: the human said what becomes of the points still open.
    pub(super) fn answer_review(
        &self,
        request: &RequestId,
        answer: AnswerRequest,
        chosen: bool,
    ) -> ClientResult<()> {
        let mut s = self.lock();
        s.check_review(request, &answer)?;
        s.check_reply(request, &answer.answer)?;
        if answer.answer == Answer::Approve && !chosen && !s.left_behind(request).is_empty() {
            return Err(ClientError::Api {
                code: "open_points".into(),
                message: "demo".into(),
            });
        }
        let pos = s
            .decisions
            .iter()
            .position(|d| &d.id == request)
            .ok_or_else(|| ClientError::NotFound(request.to_string()))?;
        let decision = s.decisions.remove(pos);
        let run = Some(&decision.execution);
        remote::note(&mut s.answers, request, run, &answer.answer);
        s.board.answered(&decision, &answer);
        s.settle_document(&decision, &answer.answer);
        s.agent_review.stop(&decision.task);
        if matches!(decision.body, DecisionBody::TaskProposal { .. }) {
            if let Answer::AcceptProposal(edits) = answer.answer {
                let id = TaskId::from(format!("t-new-{}", s.next_id));
                s.next_id += 1;
                let mut card = task(
                    id.as_str(),
                    decision.project.as_str(),
                    &edits.title,
                    "feature-standard",
                    None,
                    0,
                    None,
                    vec![],
                );
                card.orchestration = "feature-standard".into();
                s.details.insert(id, (edits.description, edits.criteria));
                s.tasks.push(card);
            }
            s.changed();
            return Ok(());
        }
        let card = s.task_mut(&decision.task)?;
        card.badges.retain(|b| {
            !matches!(
                b,
                Badge::PermissionAsked
                    | Badge::PlanToValidate
                    | Badge::Question
                    | Badge::StepFailed
            )
        });
        match answer.answer {
            Answer::Abort => card.status = Some(ExecutionStatus::Cancelled),
            Answer::PauseTask => card.status = Some(ExecutionStatus::Paused),
            Answer::Skip => {
                card.steps_done += 1;
                card.status = Some(ExecutionStatus::Running);
            }
            Answer::Approve
                if matches!(
                    decision.body,
                    DecisionBody::DiffReview { .. } | DecisionBody::PlanReview { .. }
                ) =>
            {
                card.steps_done += 1;
                card.status = Some(ExecutionStatus::Running);
            }
            Answer::RequestChanges => {
                card.steps_done = card.steps_done.saturating_sub(2).max(2);
                card.status = Some(ExecutionStatus::Running);
            }
            _ => card.status = Some(ExecutionStatus::Running),
        }
        s.changed();
        Ok(())
    }
}
