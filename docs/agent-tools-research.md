# How four coding tools help people supervise agents

Reviewed on 23 December 2026. These findings come from the projects' own documentation.
They describe documented behavior, which can vary by version and platform. The final
section contains design proposals for HoneyPot.

## T3 Code

[T3 Code (MIT)](https://github.com/pingdotgg/t3code) lets people attach selected
terminal output, review comments and thread references to a draft. They can inspect
the source before sending. While an agent works, the sender can queue a follow-up
for the next turn or steer the current one when the provider supports it.
[Composer guide](https://github.com/pingdotgg/t3code/blob/main/docs/user/composer.md)

An optional review guide orders a pull request's changes, calls out areas worth a
closer look and groups mechanical edits at the end. A separate watch option wakes an
agent on events such as a failed check, a new review or a merge conflict. Repeated
comment-only wakes and read failures have explicit stop conditions.
[Pull request workflows](https://github.com/pingdotgg/t3code/blob/main/docs/user/source-control.md)

## Orca

[Orca (orca.dev, MIT)](https://orca.dev/) collects blocking questions and recent
responses across worktrees. Selecting an event opens the relevant pane. The unified
Activity inbox is marked experimental in the [Agents feed guide](https://orca.dev/docs/activity).
[Muting a workspace](https://orca.dev/docs/notifications) leaves its unread marker visible.

Reviewers can [send several line or range comments in one batch](https://orca.dev/docs/review/annotate-ai-diff).
Orca also documents a [manual comparison workflow](https://orca.dev/docs/recipes/parallel-agents)
where the user gives several agents the same prompt in separate worktrees and compares their diffs.

## Vibe Kanban

[Vibe Kanban (Apache-2.0)](https://github.com/BloopAI/vibe-kanban) supports
[multiple repositories and agent sessions in a workspace](https://vibekanban.com/docs/workspaces/index).
Its [preview browser](https://vibekanban.com/docs/browser-testing) can simulate different
viewport sizes and pass a selected UI component to chat. When framework information
is missing, it falls back to the HTML element. These examples concern local workspaces.
The [maintainers' announcement](https://www.vibekanban.com/blog/shutdown) describes
the retirement of hosted services and the move to community maintenance.

## Paradev

[Paradev (MIT)](https://github.com/ParadevAI/Paradev) lets projects
[define setup, run and teardown scripts](https://docs.paradev.com/superset-model).
It [detects listening ports per workspace](https://docs.paradev.com/ports) and supports
project-defined labels and browser shortcuts. Worktrees share host ports. The guide
describes using lifecycle scripts to reserve and release dedicated port ranges.

## Ideas to test in HoneyPot

The [design guide](../DESIGN.md) prioritizes quick decisions. The
[specification](SPEC.md) already discusses inline comments, run reports and CI monitoring.
Three small experiments would help test how well these ideas fit the existing UI.

1. **Board.** Offer “Next decision” after an answer. Keep the project filter, skip
   requests already answered elsewhere and never submit the next answer automatically.
2. **Thread.** Let the user attach a terminal selection to an unsent message, showing
   the task, folder and exact excerpt. Check whether people can send a failure to
   the right agent without copying a full log.
3. **Review.** Pair each success criterion with a test result and a link to the relevant
   change. Mark missing evidence explicitly. After a retry, flag evidence from an older
   revision so a reviewer can see what still needs verification.
