//! What a launch would do in the demo: read from the recipes of its root folder, with two
//! repositories that cannot publish.

use honeypot_config::launch_plan::{LaunchStep, LaunchStepKind};
use honeypot_config::model::{ActionKind, GateKind, Orchestration, Step};
use honeypot_config::single_agent;
use honeypot_core::answered::OutwardAction;
use honeypot_core::{LaunchEnd, ProjectId, TaskId};

use super::MockClient;
use crate::board::BoardClient;
use crate::cannot_finish::CannotFinish;
use crate::config::ConfigClient;
use crate::launch_preview::*;
use crate::{ClientError, ClientResult, LaunchOptions, LifecycleClient, ServiceClient};

/// What is missing in a repository of the demo to publish: `(repository, missing, name)`.
const CANNOT_PUBLISH: [(&str, &str, &str); 2] = [
    ("api", "unsupported_host", "git.example.org"),
    ("workers", "no_remote", ""),
];

impl LaunchPreviewClient for MockClient {
    fn launch_preview(&self, question: &LaunchQuestion) -> ClientResult<LaunchPreview> {
        let mut steps = Vec::new();
        self.steps(
            question.projects.first(),
            &question.orchestration,
            "",
            0,
            &mut steps,
        )?;
        let repos: Vec<LaunchRepo> = self
            .projects()?
            .into_iter()
            .filter(|p| question.projects.contains(&p.id))
            .flat_map(|p| p.repos)
            .filter(|r| question.repos.is_empty() || question.repos.contains(r))
            .map(|name| LaunchRepo {
                branch: Some(if name == "workers" { "develop" } else { "main" }.into()),
                commit: Some(
                    if name == "workers" {
                        "9c04d1ab"
                    } else {
                        "28e7a53f"
                    }
                    .into(),
                ),
                name,
            })
            .collect();
        let problems: Vec<LaunchProblem> = steps
            .iter()
            .flat_map(|step| repos.iter().filter_map(|repo| problem(step, &repo.name)))
            .collect();
        let end = problems
            .first()
            .and_then(|first| end_before(&steps, &first.step));
        let account = question
            .harness
            .unwrap_or(honeypot_core::HarnessKind::Claude)
            .to_string();
        let paused = self
            .quotas()?
            .into_iter()
            .filter(|q| q.paused && q.quota == account);
        let mut quota = LaunchQuota {
            quota: account.clone(),
            agents: Vec::new(),
        };
        for step in &steps {
            if let LaunchStepKind::Agent { agent } | LaunchStepKind::Supervised { agent } =
                &step.kind
                && !quota.agents.contains(agent)
            {
                quota.agents.push(agent.clone());
            }
        }
        Ok(LaunchPreview {
            steps,
            repos,
            problems,
            end,
            paused: paused.map(|q| q.quota).collect(),
            quotas: vec![quota],
        })
    }
}

impl MockClient {
    /// Like the service: a run that cannot finish starts only with the end the human accepted.
    pub(super) fn check_launch(&self, task: &TaskId, options: &LaunchOptions) -> ClientResult<()> {
        let question = LaunchQuestion {
            harness: options.engine.as_ref().and_then(|engine| engine.harness),
            projects: self
                .board_task(task)
                .map(|t| t.projects)
                .unwrap_or_default(),
            orchestration: options.orchestration.clone(),
            mode: options.mode,
            repos: options.repos.clone(),
        };
        // The demo runs name recipes its root folder does not hold.
        let Ok(preview) = self.launch_preview(&question) else {
            return Ok(());
        };
        if preview.problems.is_empty() {
            return Ok(());
        }
        match &options.end {
            None => Err(ClientError::CannotFinish(Box::new(CannotFinish {
                problems: preview.problems,
            }))),
            end if *end == preview.end => Ok(()),
            _ => Err(ClientError::Api {
                code: "plan_changed".into(),
                message: "the recipe changed".into(),
            }),
        }
    }

    /// What a recipe sends outside before it asks the human.
    pub(super) fn before_first_gate(
        &self,
        project: &ProjectId,
        recipe: &str,
    ) -> ClientResult<Vec<OutwardAction>> {
        let mut steps = Vec::new();
        self.steps(Some(project), recipe, "", 0, &mut steps)?;
        let gate = |step: &LaunchStep| {
            matches!(step.kind, LaunchStepKind::Review | LaunchStepKind::Question)
        };
        let mut actions = Vec::new();
        for step in steps.iter().take_while(|step| !gate(step)) {
            let action = match step.kind {
                LaunchStepKind::GitPush => OutwardAction::Push,
                LaunchStepKind::CreatePr => OutwardAction::PullRequest,
                LaunchStepKind::RunCommand { .. } => OutwardAction::RunCommand,
                _ => continue,
            };
            if !actions.contains(&action) {
                actions.push(action);
            }
        }
        Ok(actions)
    }

    fn steps(
        &self,
        project: Option<&ProjectId>,
        recipe: &str,
        prefix: &str,
        depth: u32,
        out: &mut Vec<LaunchStep>,
    ) -> ClientResult<()> {
        if let Some(agent) = single_agent(recipe) {
            let step = |id: &str, kind| LaunchStep {
                id: id.into(),
                depth,
                kind,
                repo: None,
            };
            let agent = agent.to_owned();
            out.push(step("work", LaunchStepKind::Agent { agent }));
            out.push(step("review", LaunchStepKind::Review));
            return Ok(());
        }
        let text = self.orchestration_file(recipe, project)?.text;
        let recipe: Orchestration =
            serde_yaml_ng::from_str(&text).map_err(|e| ClientError::BadResponse(e.to_string()))?;
        self.list(project, &recipe.steps, prefix, depth, out)
    }

    fn list(
        &self,
        project: Option<&ProjectId>,
        steps: &[Step],
        prefix: &str,
        depth: u32,
        out: &mut Vec<LaunchStep>,
    ) -> ClientResult<()> {
        for step in steps {
            let id = format!("{prefix}{}", step.id());
            let mut repo = None;
            let kind = match step {
                Step::Agent(s) => LaunchStepKind::Agent {
                    agent: s.agent.clone(),
                },
                Step::Supervised(s) => LaunchStepKind::Supervised {
                    agent: s.supervisor.clone(),
                },
                Step::HumanGate(s) => match s.kind {
                    GateKind::Review => LaunchStepKind::Review,
                    GateKind::Question => LaunchStepKind::Question,
                },
                Step::Loop(s) => LaunchStepKind::Loop {
                    max: s.max_iterations,
                },
                Step::Orchestration(s) => LaunchStepKind::Recipe {
                    name: s.use_.clone(),
                },
                Step::Action(s) => {
                    repo.clone_from(&s.repo);
                    match s.action {
                        ActionKind::GitPush => LaunchStepKind::GitPush,
                        ActionKind::CreatePr => LaunchStepKind::CreatePr,
                        ActionKind::WaitCi => LaunchStepKind::WaitCi,
                        ActionKind::RunChecks => LaunchStepKind::RunChecks,
                        ActionKind::Notify => LaunchStepKind::Notify,
                        ActionKind::RunCommand => LaunchStepKind::RunCommand {
                            command: s.command.clone().unwrap_or_default(),
                        },
                    }
                }
            };
            out.push(LaunchStep {
                id: id.clone(),
                depth,
                kind,
                repo,
            });
            match step {
                Step::Loop(s) => self.list(project, &s.steps, prefix, depth + 1, out)?,
                Step::Orchestration(s) => {
                    self.steps(project, &s.use_, &format!("{id}."), depth + 1, out)?;
                }
                _ => {}
            }
        }
        Ok(())
    }
}

fn problem(step: &LaunchStep, repo: &str) -> Option<LaunchProblem> {
    let (missing, name) = match step.kind {
        LaunchStepKind::WaitCi => ("wait_ci", ""),
        LaunchStepKind::GitPush | LaunchStepKind::CreatePr => CANNOT_PUBLISH
            .iter()
            .filter(|(at, missing, _)| {
                // Any site takes a push; only some take a pull request.
                *at == repo && (step.kind == LaunchStepKind::CreatePr || *missing == "no_remote")
            })
            .map(|(_, missing, name)| (*missing, *name))
            .next()?,
        _ => return None,
    };
    Some(LaunchProblem {
        step: step.id.clone(),
        repo: repo.to_owned(),
        missing: missing.into(),
        name: name.into(),
    })
}

/// The last review of the recipe itself before `step`: the demo has none in its nested ones.
fn end_before(steps: &[LaunchStep], step: &str) -> Option<LaunchEnd> {
    let first = steps.iter().position(|s| s.id == step)?;
    let at = steps[..first]
        .iter()
        .rposition(|s| s.depth == 0 && s.kind == LaunchStepKind::Review)?;
    Some(LaunchEnd {
        at: steps[at].id.clone(),
        omitted: steps[at + 1..].iter().map(|s| s.id.clone()).collect(),
    })
}
