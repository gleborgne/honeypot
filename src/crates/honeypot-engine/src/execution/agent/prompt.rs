//! The prompt of an agent.

use honeypot_config::model::ActionKind;
use honeypot_config::resolve::{ResolvedAgent, ResolvedStep};

use crate::artifacts::{HUMAN_FEEDBACK_MD, TASK_MD};

use crate::execution::ctx::{ExecutionCtx, Scope};

use crate::execution::team::Crew;

use super::toolset::shows_its_plan;

/// Told to every agent of a recipe that ends with a push or a pull request: only the commits
/// leave the machine.
const COMMIT_NOTE: &str = "If you change files, commit your work on this branch before the end: \
     this recipe publishes the commits, and does not see the rest.";

/// Told to an agent that may create others, whatever its skills and its notes say: an agent
/// started elsewhere is seen by nobody, and its result reaches nobody.
fn other_agents_note(crew: &Crew) -> String {
    let mut out = "## Other agents\n\nWhen the user or your work calls for another agent, \
         create it with `spawn_agent`: the user sees it, and you are woken up with its result."
        .to_owned();
    if !crew.recipe {
        out.push_str(
            " For an agent of another brand or model (GPT, Gemini…), give `harness` and `model`: \
             `list_agents` says what exists here, and the exact names of the models with \
             `models_of`.",
        );
    }
    out.push_str(
        " An agent you created keeps its conversation after its end: for a report it did not \
         give, a correction or a question about its work, write to it with `send_message` and \
         `needs_reply` instead of creating another one. For one piece of work whose result is all \
         you need, create it with `worker`: it leaves the user's list once it succeeds.",
    );
    out.push_str(
        " Never start one with a command (`codex exec`, `claude -p`…), a skill or another \
         application (Orca…): HoneyPot would neither show it nor give you its result. This wins \
         over a skill or a note that says otherwise.\n\n",
    );
    out
}

/// Does the recipe push the branch or open a pull request, nested recipes included?
fn publishes(steps: &[ResolvedStep]) -> bool {
    steps.iter().any(|step| match step {
        ResolvedStep::Action(s) => {
            matches!(s.action, ActionKind::GitPush | ActionKind::CreatePr)
        }
        ResolvedStep::Loop(s) => publishes(&s.steps),
        ResolvedStep::Orchestration(s) => publishes(&s.scope.steps),
        ResolvedStep::Agent(_) | ResolvedStep::HumanGate(_) | ResolvedStep::Supervised(_) => false,
    })
}

/// The prompt of an agent: the task, its inputs and the outputs it must write. `crew`: the
/// agents it may create ([`Crew::open_at`]).
/// What the human wrote of the previous attempt.
fn feedback(scope: &Scope, inputs: &[String]) -> Option<String> {
    let given = inputs.iter().any(|i| i == HUMAN_FEEDBACK_MD);
    let read = || scope.artifacts.read_to_string(HUMAN_FEEDBACK_MD).ok();
    given.then(read).flatten()
}

/// How long it is in the prompt.
pub(super) fn feedback_bytes(scope: &Scope, inputs: &[String]) -> usize {
    feedback(scope, inputs).map_or(0, |text| text.trim().len())
}

pub(super) fn build_prompt(
    ctx: &ExecutionCtx,
    scope: &Scope,
    agent: &ResolvedAgent,
    inputs: &[String],
    outputs: &[String],
    crew: Option<&Crew>,
    extra: Option<&str>,
) -> String {
    let task = &ctx.task;
    let mut out = format!("# Task: {}\n\n", task.title);
    if !task.description.trim().is_empty() {
        out.push_str(task.description.trim_end());
        out.push_str("\n\n");
    }
    if !task.success_criteria.is_empty() {
        out.push_str("## Success criteria\n\n");
        for (i, c) in task.success_criteria.iter().enumerate() {
            out.push_str(&format!("{}. {c}\n", i + 1));
        }
        out.push('\n');
    }
    out.push_str(&format!(
        "Task statement: {}\n\n",
        scope.artifacts.path(TASK_MD).display()
    ));
    if !ctx.resolved.read_only {
        out.push_str(&format!(
            "Id of this task: `{}`. Id of this run: `{}`. The tools of HoneyPot take them: \
             `read_task` and `add_task_note` for a task, `send_message` for an agent (`list_agents` \
             gives the ids of the agents, and yours).\n\n",
            task.id, ctx.id
        ));
    }
    let images = scope
        .artifacts
        .root_dir()
        .join(crate::artifacts::TASK_ATTACHMENTS_DIR);
    if images.is_dir() {
        out.push_str(&format!(
            "Images referenced in the description are files in {}\n\n",
            images.display()
        ));
    }
    if !inputs.is_empty() {
        out.push_str("## Inputs\n\n");
        for name in inputs {
            if scope.artifacts.exists(name) {
                out.push_str(&format!(
                    "- {name}: {}\n",
                    scope.artifacts.path(name).display()
                ));
            } else {
                out.push_str(&format!("- {name}: (not available)\n"));
            }
        }
        out.push('\n');
    }
    if let Some(feedback) = feedback(scope, inputs) {
        // Their words too, not only the file: an agent does not always open its inputs.
        out.push_str(&format!(
            "The user reviewed the previous attempt: address the feedback in human_feedback.md, \
             which says:\n\n{}\n\n",
            feedback.trim()
        ));
    }
    let reads_only = ctx.resolved.read_only;
    if !reads_only {
        out.push_str(&ctx.hand_edits_prompt());
    }
    if !outputs.is_empty() && !reads_only {
        out.push_str(
            "## Outputs\n\nWrite each of these artifacts with the `write_artifact` tool. \
             Pass the name exactly as written here, extension included:\n\n",
        );
        for name in outputs {
            out.push_str(&format!("- `{name}`\n"));
        }
        out.push('\n');
    }
    if publishes(&ctx.resolved.root.steps) {
        out.push_str(COMMIT_NOTE);
        out.push_str("\n\n");
    }
    if !reads_only {
        out.push_str(&ctx.documents_prompt(shows_its_plan(ctx, agent)));
    }
    if let Some(crew) = crew.filter(|_| !reads_only) {
        out.push_str(&other_agents_note(crew));
    }
    if let Some(extra) = extra {
        out.push_str(extra.trim_end());
        out.push('\n');
    }
    out
}
