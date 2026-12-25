//! The run of a reviewer (spec §8, "A review by an agent"): one agent that reads the work of
//! another run and gives its verdict. It never comes from an orchestration file, and nothing of
//! the agent's own file lets it write.

use std::collections::BTreeMap;

use honeypot_core::{HarnessKind, RunsOn, ToolSelection};

use crate::effort::Effort;
use crate::model::{OnError, OneOrMany, PermissionMode, PermissionPolicy, PermissionRule};
use crate::resolve::{
    RESOLVED_FORMAT, ResolvedAgent, ResolvedAgentStep, ResolvedOrchestration, ResolvedProject,
    ResolvedScope, ResolvedStep,
};

/// The agent file that reviews, when the root folder or the project has one.
pub const REVIEWER_AGENT: &str = "reviewer";
/// Name of the orchestration of a review, and of its step.
pub const REVIEW_RUN: &str = "agent-review";
/// What it has to give.
const VERDICT: &str = "verdict";

/// Tools it does not even see (Claude Code names, which every harness understands).
const HIDDEN_TOOLS: [&str; 6] = [
    "Edit",
    "Write",
    "MultiEdit",
    "NotebookEdit",
    "WebFetch",
    "WebSearch",
];

/// The reviewer of a root folder without a `reviewer` file.
pub fn built_in_reviewer(harness: HarnessKind) -> ResolvedAgent {
    ResolvedAgent {
        name: REVIEWER_AGENT.to_owned(),
        harness,
        command: None,
        model: None,
        effort: None,
        instructions: Some(
            "You review the work of another agent. You read the code; you change nothing. \
             You look for what is wrong or missing with regard to the request, then for bugs, \
             and you only report what you checked in the code."
                .to_owned(),
        ),
        skills: Vec::new(),
        skill_dirs: BTreeMap::new(),
        tools: ToolSelection::default(),
        permissions: PermissionPolicy::default(),
        mcp_servers: Vec::new(),
        user_settings: false,
        fallback: None,
    }
}

/// `agent` on what a role says. Another harness leaves behind the model, the effort and the
/// command of the file: they mean nothing there.
pub fn put_on(agent: &mut ResolvedAgent, choice: &RunsOn) {
    if let Some(harness) = choice.harness.filter(|h| *h != agent.harness) {
        agent.harness = harness;
        agent.model = None;
        agent.effort = None;
        agent.command = None;
        // The names of the tools are those of the other harness.
        agent.tools = ToolSelection::default();
    }
    if choice.model.is_some() {
        agent.model.clone_from(&choice.model);
    }
    if let Some(effort) = choice.effort.as_deref() {
        agent.effort = Effort::new(effort).ok();
    }
}

/// The frozen configuration of a review of a run of `project`.
pub fn review_run(project: ResolvedProject, mut agent: ResolvedAgent) -> ResolvedOrchestration {
    let rule = |mode| Some(PermissionRule::Mode(mode));
    agent.permissions = PermissionPolicy {
        edit_files: rule(PermissionMode::Deny),
        run_commands: rule(PermissionMode::Ask),
        network: rule(PermissionMode::Deny),
        delete_files: rule(PermissionMode::Deny),
        git_push: rule(PermissionMode::Deny),
    };
    // A server or a setting of the person could write, out of HoneyPot's sight.
    agent.mcp_servers = Vec::new();
    agent.user_settings = false;
    agent.fallback = None;
    let denied = agent.tools.deny.get_or_insert_default();
    for tool in HIDDEN_TOOLS {
        if !denied.iter().any(|t| t == tool) {
            denied.push(tool.to_owned());
        }
    }
    let step = ResolvedAgentStep {
        id: REVIEW_RUN.to_owned(),
        agent,
        input: OneOrMany(Vec::new()),
        output: OneOrMany(vec![VERDICT.to_owned()]),
        workdir: None,
        on_error: OnError::default(),
    };
    let mut resolved = ResolvedOrchestration {
        format: RESOLVED_FORMAT,
        hash: String::new(),
        project,
        root: ResolvedScope {
            name: REVIEW_RUN.to_owned(),
            description: None,
            inputs: Vec::new(),
            outputs: vec![VERDICT.to_owned()],
            max_agents: Some(1),
            input_mapping: BTreeMap::new(),
            steps: vec![ResolvedStep::Agent(step)],
        },
        agents: Vec::new(),
        read_only: true,
    };
    resolved.hash = resolved.compute_hash();
    resolved
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whatever_the_file_says_the_reviewer_only_reads() {
        let mut agent = built_in_reviewer(HarnessKind::Codex);
        agent.model = Some("gpt-5".to_owned());
        agent.permissions.edit_files = Some(PermissionRule::Mode(PermissionMode::Allow));
        agent.user_settings = true;
        let choice = RunsOn {
            harness: Some(HarnessKind::Claude),
            model: None,
            effort: Some("high".to_owned()),
        };
        put_on(&mut agent, &choice);
        assert_eq!((agent.harness, &agent.model), (HarnessKind::Claude, &None));

        let project = ResolvedProject {
            key: "web".to_owned(),
            name: "Web".to_owned(),
            max_agents: None,
            repos: Vec::new(),
            permissions: PermissionPolicy::default(),
        };
        let run = review_run(project, agent);
        assert!(run.read_only && run.verify_hash());
        let ResolvedStep::Agent(step) = &run.root.steps[0] else {
            panic!("one agent step");
        };
        let agent = &step.agent;
        assert_eq!(
            agent.permissions.edit_files,
            Some(PermissionRule::Mode(PermissionMode::Deny))
        );
        assert!(!agent.user_settings);
        assert!(agent.tools.denied().iter().any(|t| t == "Write"));

        // The mark holds in the journal, and an older journal has none.
        let mut written = serde_json::to_value(&run).unwrap();
        assert_eq!(written["read_only"], true);
        written.as_object_mut().unwrap().remove("read_only");
        let read: ResolvedOrchestration = serde_json::from_value(written).unwrap();
        assert!(!read.read_only);
    }
}
