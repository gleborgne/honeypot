//! What a launch will do, said before it is asked for (spec §7 "Before launch"): one line of
//! effects, the steps under it, what cannot work, and what only makes it wait.

use honeypot_client::{LaunchPreview, WorkMode};
use honeypot_config::launch_plan::{LaunchStep, LaunchStepKind};
use honeypot_core::LaunchEnd;
use honeypot_core::accounts::AccountsView;
use honeypot_i18n::{tr, trf, trn};

use crate::accounts::quota_name;
use crate::style::AppIcon;

/// What a launch button may do with a preview.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Gate {
    /// It starts. With an end the human accepted, the run stops there.
    Open(Option<LaunchEnd>),
    /// A step cannot succeed. With an end, the human may accept to stop there.
    Closed(Option<LaunchEnd>),
}

/// `accepted`: the end the human said yes to. It counts only while it is still the one offered:
/// another recipe, or an edited one, asks again.
pub fn gate(preview: &LaunchPreview, accepted: Option<&LaunchEnd>) -> Gate {
    if preview.problems.is_empty() {
        return Gate::Open(None);
    }
    match (&preview.end, accepted) {
        (Some(end), Some(yes)) if end == yes => Gate::Open(Some(end.clone())),
        (end, _) => Gate::Closed(end.clone()),
    }
}

/// "2 validations · envoi de la branche · création d'une PR": what the run asks of the human,
/// then what it does outside the folder of the agents, each effect once.
pub fn effects(steps: &[LaunchStep], end: Option<&LaunchEnd>) -> String {
    let kept = || steps.iter().filter(|s| !is_left_out(s, end));
    let count = |is: fn(&LaunchStepKind) -> bool| kept().filter(|s| is(&s.kind)).count();
    let gates = count(|k| matches!(k, LaunchStepKind::Review | LaunchStepKind::Question));
    let commands = count(|k| matches!(k, LaunchStepKind::RunCommand { .. }));
    let mut said = vec![match gates {
        0 => tr("ui.launch_checks.effect.no_gate"),
        n => trn("ui.launch_checks.effect.gates", n),
    }];
    for step in kept() {
        let effect = match step.kind {
            LaunchStepKind::RunChecks => tr("ui.launch_checks.effect.run_checks"),
            LaunchStepKind::RunCommand { .. } => {
                trn("ui.launch_checks.effect.run_command", commands)
            }
            LaunchStepKind::GitPush => tr("ui.launch_checks.effect.git_push"),
            LaunchStepKind::CreatePr => tr("ui.launch_checks.effect.create_pr"),
            LaunchStepKind::WaitCi => tr("ui.launch_checks.effect.wait_ci"),
            LaunchStepKind::Notify => tr("ui.launch_checks.effect.notify"),
            _ => continue,
        };
        if !said.contains(&effect) {
            said.push(effect);
        }
    }
    said.join(" · ")
}

fn is_left_out(step: &LaunchStep, end: Option<&LaunchEnd>) -> bool {
    end.is_some_and(|end| end.omitted.contains(&step.id))
}

/// A step of the unfolded list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StepRow {
    /// Its name in its own recipe.
    pub name: String,
    pub depth: u32,
    pub icon: AppIcon,
    pub what: String,
    /// `what` is a name of the configuration or a command.
    pub code: bool,
    /// The run ends before it.
    pub left_out: bool,
    /// It cannot succeed.
    pub fails: bool,
}

pub fn step_rows(preview: &LaunchPreview, end: Option<&LaunchEnd>) -> Vec<StepRow> {
    preview
        .steps
        .iter()
        .map(|step| {
            let (icon, what, code) = kind_of(&step.kind);
            let what = match &step.repo {
                Some(repo) => trf(
                    "ui.launch_checks.step.in_repo",
                    &[("what", what), ("repo", repo.clone())],
                ),
                None => what,
            };
            StepRow {
                name: own_name(&step.id).to_owned(),
                depth: step.depth,
                icon,
                what,
                code,
                left_out: is_left_out(step, end),
                fails: preview.problems.iter().any(|p| p.step == step.id),
            }
        })
        .collect()
}

/// `push` for the step `deliver.push` of a nested recipe, whose line stands above.
fn own_name(id: &str) -> &str {
    id.rsplit('.').next().unwrap_or(id)
}

fn kind_of(kind: &LaunchStepKind) -> (AppIcon, String, bool) {
    let action = |key: &str| tr(&format!("ui.catalog.action.{key}"));
    match kind {
        LaunchStepKind::Agent { agent } => (AppIcon::Agent, agent.clone(), true),
        LaunchStepKind::Supervised { agent } => (AppIcon::Supervised, agent.clone(), true),
        LaunchStepKind::Review => (
            AppIcon::HumanGate,
            tr("ui.launch_checks.step.review"),
            false,
        ),
        LaunchStepKind::Question => (
            AppIcon::HumanGate,
            tr("ui.launch_checks.step.question"),
            false,
        ),
        LaunchStepKind::Loop { max } => {
            (AppIcon::Loop, trn("ui.launch_checks.step.loop", max), false)
        }
        LaunchStepKind::Recipe { name } => (AppIcon::Workflow, name.clone(), true),
        LaunchStepKind::GitPush => (AppIcon::Push, action("git_push"), false),
        LaunchStepKind::CreatePr => (AppIcon::Merge, action("create_pr"), false),
        LaunchStepKind::WaitCi => (AppIcon::Action, action("wait_ci"), false),
        LaunchStepKind::RunChecks => (AppIcon::Action, action("run_checks"), false),
        LaunchStepKind::RunCommand { command } if command.is_empty() => {
            (AppIcon::Terminal, action("run_command"), false)
        }
        LaunchStepKind::RunCommand { command } => (AppIcon::Terminal, command.clone(), true),
        LaunchStepKind::Notify => (AppIcon::Action, action("notify"), false),
    }
}

/// "Quota Claude en pause…": the launch goes through, its agents wait.
pub fn paused(preview: &LaunchPreview, accounts: &AccountsView) -> Option<String> {
    if preview.paused.is_empty() {
        return None;
    }
    let names: Vec<String> = (preview.paused.iter())
        .map(|quota| quota_name(accounts, quota))
        .collect();
    Some(trf(
        "ui.launch_checks.paused",
        &[("quota", names.join(", "))],
    ))
}

/// In place, the run works on the branches checked out now: `(repository, branch)`.
pub fn branches(preview: &LaunchPreview, mode: WorkMode) -> Vec<(String, String)> {
    if mode != WorkMode::CurrentBranch {
        return Vec::new();
    }
    let branch = |known: &Option<String>| match known {
        Some(branch) => branch.clone(),
        None => tr("ui.launch_checks.no_branch"),
    };
    let repos = preview.repos.iter();
    repos.map(|r| (r.name.clone(), branch(&r.branch))).collect()
}

/// "push, pr": the steps a shortened run leaves out, by the names the unfolded list shows.
pub fn left_out(end: &LaunchEnd) -> String {
    end.omitted.join(", ")
}

#[cfg(test)]
mod tests;
