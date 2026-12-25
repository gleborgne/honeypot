[Documentation](README.md) / Workflows

# Workflows and configuration

A **task** describes what you want done. A **workflow** (called an orchestration in
HoneyPot) defines the steps. Each time you start a workflow on a task, you create a **run**.
You can use the same workflow on many tasks.

## The starter workflow

When you create a root folder, HoneyPot writes `orchestrations/dev-review.yaml`.
The first step asks the agent named `dev` to implement the task. The second pauses
for you to review the summary and the Git diff.

```yaml
name: dev-review
steps:
  - id: implementation
    type: agent
    agent: dev
    input: task.md
    output: summary.md
  - id: human-review
    type: human_gate
    kind: review
    show: [summary.md, execution.diff]
    on_reject: { goto: implementation }
```

If you request changes, `on_reject` sends the run back to `implementation` with
your feedback. Approval completes the run because review is the last step.

## More involved workflows

- The [feature workflow](../src/examples/root/orchestrations/feature-standard.yaml)
  asks an analyst for a plan and pauses for your approval. A supervisor can then split
  implementation among up to four agents. The workflow runs project checks and a review
  loop before asking you to review the diff. **Approval here leads to a push and a pull
  request.**
- The [review loop](../src/examples/root/orchestrations/adversarial-review.yaml)
  passes findings back for corrections. It stops on approval or after three iterations.

These examples use the [example agents](../src/examples/root/agents/). Check the CLI and
model for each agent and any step overrides before using them with your own accounts.

## A second opinion and teams

When the work is ready, **Ask for a review** has another agent read it before you do. It changes
no file, and you choose what gets fixed. You can also ask for it when you launch a task. An agent
file named `reviewer` gives it your instructions; without one, HoneyPot uses its own.

**Configuration → Team** sets the harness, model and effort of each role: supervisor, developers,
reviewer and small jobs.

When a plan has parts that can move at the same time, HoneyPot offers one agent for each. Nothing
starts until you accept.

## Where agents work

Choose a separate Git worktree to keep your checkout available, or choose **Current branch**
to edit it directly. A project can include multiple repositories. The
[example project](../src/examples/root/projects/demo/project.yaml) shows how to configure
a repository path, setup command and checks. Replace the sample path and commands with
your own.

## Configuration files

The desktop setup and `honeypot init` create the same starter files in your root folder.
The [example root](../src/examples/root/) shows a larger setup.

| Path in the root folder | Contents |
| --- | --- |
| `agents/` | CLI, model, instructions and permissions for each agent |
| `orchestrations/` | Reusable workflows |
| `projects/<id>/project.yaml` | Repositories and project settings |
| `skills/` | Optional reusable instructions |
| `schemas/` | JSON schemas for editor completion |

Tasks, runs, journals and worktrees live separately in the data folder. Run
`honeypot paths` to locate it. To check a configuration, substitute your root folder below.

```sh
honeypot validate --root "$HOME/HoneyPot"
```

For completion with Red Hat's YAML extension for VS Code, put this line at the top
of a workflow file in `orchestrations/`.

```yaml
# yaml-language-server: $schema=../schemas/orchestration.schema.json
```

See the [CLI guide](cli.md) for running a workflow from a terminal.
