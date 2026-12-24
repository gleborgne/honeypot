//! What a resolved recipe does, step by step, and where it can end early (spec §7 "Before
//! launch"). Nothing here starts anything: the preview and the launch both read this.

use std::collections::BTreeSet;

use honeypot_core::LaunchEnd;
use serde::{Deserialize, Serialize};

use crate::model::{ActionKind, GateKind, OnError, OnReject};
use crate::resolve::{ResolvedAgent, ResolvedOrchestration, ResolvedStep};

/// One step of the plan, nested recipes included.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LaunchStep {
    /// Full id: `deliver.push` for the step `push` of the recipe called by `deliver`.
    pub id: String,
    /// How deep it is: 0 for a step of the recipe itself.
    pub depth: u32,
    #[serde(flatten)]
    pub kind: LaunchStepKind,
    /// The only repository it works on, when the recipe names one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repo: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum LaunchStepKind {
    Agent {
        agent: String,
    },
    Supervised {
        agent: String,
    },
    /// A human reviews a result.
    Review,
    /// A human answers a question.
    Question,
    Loop {
        max: u32,
    },
    Recipe {
        name: String,
    },
    GitPush,
    CreatePr,
    WaitCi,
    RunChecks,
    RunCommand {
        #[serde(default)]
        command: String,
    },
    Notify,
}

impl LaunchStepKind {
    /// Its work is done by the steps under it.
    pub fn is_group(&self) -> bool {
        matches!(self, Self::Loop { .. } | Self::Recipe { .. })
    }
}

impl ResolvedOrchestration {
    /// Every step in order, each group before the steps it holds.
    pub fn launch_steps(&self) -> Vec<LaunchStep> {
        let mut out = Vec::new();
        list("", 0, &self.root.steps, &mut out);
        out
    }

    /// The agents that do the steps: the supervisor alone for a supervised step.
    pub fn working_agents(&self) -> Vec<&ResolvedAgent> {
        let mut out = Vec::new();
        agents(&self.root.steps, &mut out);
        out
    }

    /// The last human review before `step` where the run can end, with what that leaves out.
    pub fn last_review_before(&self, step: &str) -> Option<LaunchEnd> {
        self.launch_steps()
            .iter()
            .take_while(|s| s.id != step)
            .filter(|s| s.kind == LaunchStepKind::Review)
            .filter_map(|s| self.ending_at(&s.id))
            .map(|(_, end)| end)
            .filter(|end| end.omitted.iter().any(|id| id == step))
            .last()
    }

    /// The same recipe, ended by the review `at`, with what is left out. `None` when `at` is no
    /// human review, when it is inside a loop (which may go round or stop without it), or when a
    /// step that stays could jump to one that goes.
    pub fn ending_at(&self, at: &str) -> Option<(Self, LaunchEnd)> {
        let mut short = self.clone();
        if !cut("", &mut short.root.steps, at) || !jumps_exist(&short.root.steps) {
            return None;
        }
        let kept: BTreeSet<String> = short.launch_steps().into_iter().map(|s| s.id).collect();
        let omitted = self
            .launch_steps()
            .into_iter()
            .map(|s| s.id)
            .filter(|id| !kept.contains(id))
            .collect();
        short.hash = short.compute_hash();
        let end = LaunchEnd {
            at: at.to_owned(),
            omitted,
        };
        Some((short, end))
    }
}

fn list(prefix: &str, depth: u32, steps: &[ResolvedStep], out: &mut Vec<LaunchStep>) {
    for step in steps {
        let id = format!("{prefix}{}", step.id());
        let mut repo = None;
        let kind = match step {
            ResolvedStep::Agent(s) => LaunchStepKind::Agent {
                agent: s.agent.name.clone(),
            },
            ResolvedStep::Supervised(s) => LaunchStepKind::Supervised {
                agent: s.supervisor.name.clone(),
            },
            ResolvedStep::HumanGate(s) => match s.kind {
                GateKind::Review => LaunchStepKind::Review,
                GateKind::Question => LaunchStepKind::Question,
            },
            ResolvedStep::Loop(s) => LaunchStepKind::Loop {
                max: s.max_iterations,
            },
            ResolvedStep::Orchestration(s) => LaunchStepKind::Recipe {
                name: s.scope.name.clone(),
            },
            ResolvedStep::Action(s) => {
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
            // The steps of a loop keep the ids of the recipe that holds it.
            ResolvedStep::Loop(s) => list(prefix, depth + 1, &s.steps, out),
            ResolvedStep::Orchestration(s) => {
                list(&format!("{id}."), depth + 1, &s.scope.steps, out);
            }
            _ => {}
        }
    }
}

fn agents<'a>(steps: &'a [ResolvedStep], out: &mut Vec<&'a ResolvedAgent>) {
    for step in steps {
        match step {
            ResolvedStep::Agent(s) => out.push(&s.agent),
            ResolvedStep::Supervised(s) => out.push(&s.supervisor),
            ResolvedStep::Loop(s) => agents(&s.steps, out),
            ResolvedStep::Orchestration(s) => agents(&s.scope.steps, out),
            ResolvedStep::HumanGate(_) | ResolvedStep::Action(_) => {}
        }
    }
}

/// Removes what follows the review `at`, here and in the recipes that hold it.
fn cut(prefix: &str, steps: &mut Vec<ResolvedStep>, at: &str) -> bool {
    let found = steps.iter_mut().position(|step| match step {
        ResolvedStep::HumanGate(s) => {
            s.kind == GateKind::Review && at.strip_prefix(prefix) == Some(s.id.as_str())
        }
        ResolvedStep::Orchestration(s) => {
            let before = s.scope.steps.len();
            let inside = cut(&format!("{prefix}{}.", s.id), &mut s.scope.steps, at);
            if inside && s.scope.steps.len() != before {
                // The steps left out may write them, and nothing reads them any more.
                s.scope.outputs.clear();
            }
            inside
        }
        _ => false,
    });
    if let Some(index) = found {
        steps.truncate(index + 1);
    }
    found.is_some()
}

/// Every `goto` of a recipe leads to one of its steps.
fn jumps_exist(steps: &[ResolvedStep]) -> bool {
    fn walk<'a>(steps: &'a [ResolvedStep], ids: &mut BTreeSet<&'a str>, to: &mut Vec<&'a str>) {
        for step in steps {
            ids.insert(step.id());
            let on_error = match step {
                ResolvedStep::Agent(s) => &s.on_error,
                ResolvedStep::HumanGate(s) => {
                    if let OnReject::Goto(target) = &s.on_reject {
                        to.push(target);
                    }
                    &s.on_error
                }
                ResolvedStep::Supervised(s) => &s.on_error,
                ResolvedStep::Loop(s) => {
                    walk(&s.steps, ids, to);
                    &s.on_error
                }
                ResolvedStep::Action(s) => &s.on_error,
                ResolvedStep::Orchestration(s) => &s.on_error,
            };
            if let OnError::Goto(target) = on_error {
                to.push(target);
            }
        }
    }
    fn nested(steps: &[ResolvedStep]) -> bool {
        steps.iter().all(|step| match step {
            ResolvedStep::Orchestration(s) => jumps_exist(&s.scope.steps),
            ResolvedStep::Loop(s) => nested(&s.steps),
            _ => true,
        })
    }
    let (mut ids, mut to) = (BTreeSet::new(), Vec::new());
    walk(steps, &mut ids, &mut to);
    to.iter().all(|target| ids.contains(target)) && nested(steps)
}

#[cfg(test)]
mod tests;
