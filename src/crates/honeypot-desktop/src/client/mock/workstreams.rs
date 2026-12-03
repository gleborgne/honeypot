//! The demo's workstreams (§8): a parent task in `api` with three workstreams — one in
//! `site-web` whose agent waits on the human, one done in `inwink-front`, one in `api-events`
//! whose launch waits for approval — plus the questions the parent supervisor settled.

use honeypot_core::{
    ExecutionId, ExecutionStatus, ProjectId, QuestionEscalation, RequestId, StateFamily, StepId,
    TaskId, WorkstreamEnd, WorkstreamStart,
};

use super::super::*;
use super::{MockClient, State, exec_id, mock_ago, mock_project_name, task, task_of_exec};

/// The demo parent task.
pub(super) const PARENT: &str = "t-api-parent";
/// Its workstream that waits on the human.
pub(super) const SITE: &str = "t-site-form";
const FRONT: &str = "t-front-widget";
const EVENTS: &str = "t-events-hook";

fn parent_ref() -> ParentRef {
    ParentRef {
        project: ProjectId::from("api"),
        task: TaskId::from(PARENT),
        found: true,
        title: Some("Nouvelle API des inscriptions".into()),
        project_name: Some(mock_project_name("api")),
    }
}

/// The parent and its child tasks, as kanban cards.
pub(super) fn sample_tasks() -> Vec<TaskCard> {
    use ExecutionStatus::*;
    let mut parent = task(
        PARENT,
        "api",
        "Nouvelle API des inscriptions",
        "feature-standard",
        Some(Running),
        1,
        Some(4),
        vec![Badge::Agents(2), Badge::Minutes(26)],
    );
    parent.current_step = Some("plan".into());
    parent.minutes = Some(26);
    let mut site = task(
        SITE,
        "site-web",
        "Formulaire d'inscription du site",
        "feature-standard",
        Some(WaitingAnswer),
        2,
        Some(4),
        vec![],
    );
    site.current_step = Some("implementation".into());
    let front = task(
        FRONT,
        "inwink-front",
        "Widget d'inscription",
        "bugfix",
        Some(Succeeded),
        5,
        None,
        vec![Badge::PullRequest {
            number: 312,
            merged: false,
        }],
    );
    let events = task(
        EVENTS,
        "api-events",
        "Webhook des nouvelles inscriptions",
        "bugfix",
        None,
        0,
        None,
        vec![],
    );
    let mut cards = vec![parent, site, front, events];
    for card in cards.iter_mut().skip(1) {
        card.parent = Some(parent_ref());
    }
    cards
}

/// The workstreams of the demo parent, by parent task.
pub(super) fn sample_workstreams() -> Vec<(TaskId, Workstream)> {
    let ws = |project: &str, task: &str, title: &str, family: StateFamily| Workstream {
        project: ProjectId::from(project),
        project_name: mock_project_name(project),
        task: TaskId::from(task),
        key: None,
        title: title.into(),
        start: WorkstreamStart::Now,
        available: true,
        family,
        status: None,
        execution: None,
        end: None,
        closed: false,
        launch_pending: false,
        steps_done: 0,
        steps_total: 0,
        current_step: None,
        last_activity: None,
        pending_decisions: 0,
        pull_requests: Vec::new(),
        summary_path: None,
        outputs: Vec::new(),
        last_progress: None,
        questions: Vec::new(),
    };
    let mut site = ws(
        "site-web",
        SITE,
        "Formulaire d'inscription du site",
        StateFamily::YourTurn,
    );
    site.pending_decisions = 1;
    site.last_progress = Some(ProgressNote {
        agent: "dev".into(),
        note: "Le formulaire envoie déjà le nom et l'e-mail. Reste le choix des sessions.".into(),
        at: mock_ago(7 * 60),
    });
    site.questions = vec![OpenQuestion {
        id: RequestId::from("req-ws-site"),
        agent: "dev".into(),
        question: SITE_QUESTION.into(),
        asked_at: mock_ago(5 * 60),
        escalated: true,
    }];
    let mut front = ws(
        "inwink-front",
        FRONT,
        "Widget d'inscription",
        StateFamily::Done,
    );
    front.end = Some(WorkstreamEnd::Done);
    front.pull_requests =
        vec!["https://dev.azure.com/inwink/front/_git/front/pullrequest/312".into()];
    front.summary_path = Some("summary.md".into());
    front.last_progress = Some(ProgressNote {
        agent: "dev".into(),
        note: "Le widget appelle la nouvelle route POST /registrations. Tests verts.".into(),
        at: mock_ago(40 * 60),
    });
    let mut events = ws(
        "api-events",
        EVENTS,
        "Webhook des nouvelles inscriptions",
        StateFamily::YourTurn,
    );
    events.launch_pending = true;
    events.pending_decisions = 1;
    let parent = TaskId::from(PARENT);
    vec![
        (parent.clone(), site),
        (parent.clone(), front),
        (parent, events),
    ]
}

const SITE_QUESTION: &str = "Le formulaire doit-il proposer toutes les sessions, ou seulement celles qui ont encore des places ?";

/// The decisions of the demo workstreams: the escalated question and the launch approval.
pub(super) fn sample_decisions() -> Vec<Decision> {
    vec![
        Decision {
            id: RequestId::from("req-ws-site"),
            execution: exec_id(SITE),
            task: TaskId::from(SITE),
            task_title: "Formulaire d'inscription du site".into(),
            project: ProjectId::from("site-web"),
            project_name: mock_project_name("site-web"),
            step: StepId::from("implementation"),
            minutes_ago: 5,
            body: DecisionBody::Question {
                text: SITE_QUESTION.into(),
                options: vec![
                    "Toutes les sessions".into(),
                    "Celles avec des places".into(),
                ],
            },
            link: Some(DecisionLink {
                parent: parent_ref(),
                agent: Some("dev".into()),
                escalation: Some(Escalation {
                    why: QuestionEscalation::Supervisor,
                    note: Some("C'est un choix produit : je ne peux pas trancher.".into()),
                }),
            }),
            overdue: false,
        },
        launch_decision(EVENTS, "Webhook des nouvelles inscriptions", 12),
    ]
}

fn launch_decision(task: &str, title: &str, minutes_ago: u32) -> Decision {
    Decision {
        id: RequestId::from(format!("launch-{task}").as_str()),
        execution: ExecutionId::from(""),
        task: TaskId::from(task),
        task_title: title.into(),
        project: ProjectId::from("api-events"),
        project_name: mock_project_name("api-events"),
        step: StepId::from(""),
        minutes_ago,
        body: DecisionBody::LaunchApproval {
            title: title.into(),
            orchestration: Some("bugfix".into()),
            feedback: Some(
                "Le webhook doit partir à chaque inscription validée, pas avant le paiement."
                    .into(),
            ),
        },
        link: Some(DecisionLink {
            parent: parent_ref(),
            agent: Some("superviseur".into()),
            escalation: None,
        }),
        overdue: false,
    }
}

/// The questions the workstream agents routed to the parent.
pub(super) fn sample_routed() -> Vec<RoutedQuestion> {
    vec![
        RoutedQuestion {
            project: ProjectId::from("inwink-front"),
            task: TaskId::from(FRONT),
            task_title: "Widget d'inscription".into(),
            execution: exec_id(FRONT),
            request: RequestId::from("req-ws-front"),
            agent: "dev".into(),
            question: "La route d'inscription renvoie-t-elle l'identifiant du participant ?"
                .into(),
            asked_at: mock_ago(55 * 60),
            escalated: None,
            escalation_note: None,
            answer: Some(
                "Oui : le champ `participantId`, dans la réponse 201. Voir le plan de la tâche mère."
                    .into(),
            ),
            answered_by: Some("superviseur".into()),
            answered_at: Some(mock_ago(54 * 60)),
        },
        RoutedQuestion {
            project: ProjectId::from("site-web"),
            task: TaskId::from(SITE),
            task_title: "Formulaire d'inscription du site".into(),
            execution: exec_id(SITE),
            request: RequestId::from("req-ws-site"),
            agent: "dev".into(),
            question: SITE_QUESTION.into(),
            asked_at: mock_ago(5 * 60),
            escalated: Some(QuestionEscalation::Supervisor),
            escalation_note: Some("C'est un choix produit : je ne peux pas trancher.".into()),
            answer: None,
            answered_by: None,
            answered_at: None,
        },
    ]
}

impl State {
    /// The kanban cards, with the workstreams of each parent filled from the demo state.
    pub(super) fn cards(&self) -> Vec<TaskCard> {
        let mut cards = self.tasks.clone();
        for card in &mut cards {
            let items: Vec<Workstream> = self
                .workstreams
                .iter()
                .filter(|(parent, _)| parent == &card.id)
                .map(|(_, ws)| self.live(ws))
                .collect();
            if let Some(family) = items.iter().map(|w| w.family).min() {
                card.workstreams = Some(TaskWorkstreams { family, items });
            }
        }
        cards
    }

    /// A workstream with the status and steps of its task.
    fn live(&self, ws: &Workstream) -> Workstream {
        let mut ws = ws.clone();
        if let Some(card) = self.tasks.iter().find(|t| t.id == ws.task) {
            ws.status = card.status;
            ws.execution = card.status.map(|_| exec_id(card.id.as_str()));
            ws.steps_done = card.steps_done;
            ws.steps_total = card.steps_total;
            ws.current_step = card.current_step.clone();
        } else {
            ws.available = false;
        }
        ws.pending_decisions = self.decisions.iter().filter(|d| d.task == ws.task).count();
        ws
    }

    pub(super) fn workstream_mut(&mut self, task: &TaskId) -> ClientResult<&mut Workstream> {
        self.workstreams
            .iter_mut()
            .map(|(_, ws)| ws)
            .find(|ws| &ws.task == task)
            .ok_or_else(|| ClientError::NotFound(task.to_string()))
    }

    /// A workstream of `parent` still runs or waits (a close is refused).
    pub(super) fn has_open_workstream(&self, parent: &TaskId) -> bool {
        self.workstreams
            .iter()
            .any(|(p, ws)| p == parent && ws.end.is_none() && !ws.closed)
    }
}

fn conflict(code: &str) -> ClientError {
    ClientError::Api {
        code: code.into(),
        message: code.replace('_', " "),
    }
}

impl WorkstreamClient for MockClient {
    fn workstream_questions(
        &self,
        _project: &ProjectId,
        task: &TaskId,
    ) -> ClientResult<Vec<RoutedQuestion>> {
        let s = self.lock();
        let children: Vec<&TaskId> = s
            .workstreams
            .iter()
            .filter(|(p, _)| p == task)
            .map(|(_, ws)| &ws.task)
            .collect();
        Ok(s.routed
            .iter()
            .filter(|q| children.contains(&&q.task))
            .cloned()
            .collect())
    }

    fn add_workstream(
        &self,
        _project: &ProjectId,
        task: &TaskId,
        workstream: NewWorkstream,
    ) -> ClientResult<()> {
        let mut s = self.lock();
        let parent = s.task_mut(task)?.clone();
        let make = super::task;
        if parent.live_parent().is_some() {
            return Err(conflict("nested_workstream"));
        }
        // The service derives the workstream's key from its title: a title already used by
        // a workstream of this task is a 409.
        let wanted = workstream.title.trim().to_lowercase();
        if s.workstreams
            .iter()
            .any(|(p, ws)| p == &parent.id && ws.title.trim().to_lowercase() == wanted)
        {
            return Err(conflict("workstream_key_used"));
        }
        let id = TaskId::from(format!("t-ws-{}", s.next_id));
        s.next_id += 1;
        let mut card = make(
            id.as_str(),
            workstream.project.as_str(),
            &workstream.title,
            "feature-standard",
            Some(ExecutionStatus::Running),
            0,
            None,
            vec![],
        );
        card.parent = Some(ParentRef {
            project: parent.project.clone(),
            task: parent.id.clone(),
            found: true,
            title: Some(parent.title.clone()),
            project_name: Some(parent.project_name.clone()),
        });
        card.activity.step_number = Some(1);
        s.details
            .insert(id.clone(), (workstream.description, workstream.criteria));
        let mut ws = sample_workstreams().remove(1).1;
        ws.project = workstream.project.clone();
        ws.project_name = mock_project_name(workstream.project.as_str());
        ws.task = id;
        ws.title = workstream.title;
        ws.family = StateFamily::Runs;
        ws.end = None;
        ws.pull_requests.clear();
        ws.summary_path = None;
        ws.last_progress = None;
        s.tasks.push(card);
        s.workstreams.push((parent.id, ws));
        s.changed();
        Ok(())
    }

    fn workstream_message(
        &self,
        _project: &ProjectId,
        task: &TaskId,
        _text: &str,
    ) -> ClientResult<()> {
        let mut s = self.lock();
        s.task_mut(task)?;
        s.changed();
        Ok(())
    }

    fn approve_launch(
        &self,
        _project: &ProjectId,
        task: &TaskId,
        options: LaunchOptions,
    ) -> ClientResult<()> {
        let mut s = self.lock();
        let card = s.task_mut(task)?;
        card.status = Some(ExecutionStatus::Running);
        if !options.orchestration.is_empty() {
            card.orchestration = options.orchestration;
        }
        card.activity.step_number = Some(1);
        let ws = s.workstream_mut(task)?;
        ws.launch_pending = false;
        ws.family = StateFamily::Runs;
        s.decisions
            .retain(|d| !matches!(d.body, DecisionBody::LaunchApproval { .. }) || &d.task != task);
        s.changed();
        Ok(())
    }

    fn refuse_launch(
        &self,
        _project: &ProjectId,
        task: &TaskId,
        _reason: Option<String>,
    ) -> ClientResult<()> {
        let mut s = self.lock();
        let ws = s.workstream_mut(task)?;
        ws.launch_pending = false;
        ws.end = Some(WorkstreamEnd::Refused);
        ws.family = StateFamily::Waiting;
        s.decisions
            .retain(|d| !matches!(d.body, DecisionBody::LaunchApproval { .. }) || &d.task != task);
        s.changed();
        Ok(())
    }

    fn cancel_with_workstreams(
        &self,
        execution: &ExecutionId,
        workstreams: bool,
    ) -> ClientResult<()> {
        self.cancel_execution(execution)?;
        if workstreams {
            let mut s = self.lock();
            let parent = task_of_exec(execution);
            let children: Vec<TaskId> = s
                .workstreams
                .iter()
                .filter(|(p, ws)| p == &parent && ws.end.is_none())
                .map(|(_, ws)| ws.task.clone())
                .collect();
            for child in &children {
                if let Ok(card) = s.task_mut(child)
                    && card.status.is_some_and(|st| !api::is_final(st))
                {
                    card.status = Some(ExecutionStatus::Cancelled);
                }
                let ws = s.workstream_mut(child)?;
                ws.end = Some(WorkstreamEnd::Cancelled);
                ws.launch_pending = false;
                ws.family = StateFamily::Waiting;
            }
            s.decisions.retain(|d| !children.contains(&d.task));
            s.changed();
        }
        Ok(())
    }

    fn rewind_warned(
        &self,
        execution: &ExecutionId,
        step: &str,
        force: bool,
    ) -> ClientResult<Vec<String>> {
        self.rewind(execution, step, force)?;
        let s = self.lock();
        Ok(if s.has_open_workstream(&task_of_exec(execution)) {
            vec!["workstreams_not_cancelled".into()]
        } else {
            Vec::new()
        })
    }
}
