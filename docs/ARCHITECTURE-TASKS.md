# Task-centric architecture

> **Status: proposal, not implemented.** Where it differs from [`SPEC.md`](SPEC.md) (§3, §8, §10,
> §17), the spec still describes the current code. Section 12 lists what changes.
>
> Decided with the user: one folder per task, files stay the source of truth, every agent may
> create agents (within limits), deleting a task shows what would be lost and then removes
> everything. The rest is proposed, numbers included.

## 1. Rules that always hold

1. **Everything belongs to a task.** An agent, a run or a worktree created from inside a task is
   attached to that task, at any depth. No tool takes a task as a parameter.
2. **Only the service creates.** Agents ask; the service checks, records, then acts.
3. **Record the intent first.** "Requested" is written to the journal before a process starts or a
   worktree is created. A crash can leave an unfinished line, never an unknown resource.
4. **One fact, one file.** An event is written once, in one journal.
5. **Code before LLM.** What can be decided by a rule never wakes a model.
6. **No harness is special.** The design only relies on what every connector can do. Extras (a
   message delivered mid-turn, for example) are optimisations.

## 2. Model

| Thing | What it is | Parent |
|---|---|---|
| **Task** | The unit of work the human follows. Has 0..n linked projects. | none |
| **Run** | One execution of a recipe (YAML orchestration). Optional: a task can be free-form. | task or agent |
| **Agent** | One harness session with a role. | task, run or agent |
| **Worktree** | A named set of git worktrees, one per repository. | task; remembers the agent that asked |

The linked projects give the task its **scope**: the folders and repositories its agents can use.
An agent that needs another project asks for it, and the human decides.

**Workstreams disappear as child tasks.** Work in another project becomes a run or an agent of the
same task, in that project's repositories. This removes the one-level limit and the
cross-project index, and makes deletion simple: there is only one task to delete.

## 3. Storage

```
<data>/
  global/events.jsonl            projects, devices, quotas, order of the to-do list
  projects/<project>/            free chats
  concierge/                     daily digest across all tasks
  tasks/<slug>-<short id>/
    events.jsonl                 journal of the task: structure, decisions, messages
    task.md                      readable copy of the description, generated
    files/                       specs, screenshots, documents
    runs/<run>/                  events.jsonl, artifacts/, frozen configuration
    agents/<agent>/              events.jsonl (transcript), session/, result.md
    worktrees/<name>/<repo>/     code
    concierge/notebook.md        notes of the task's concierge
    snapshots/                   disposable, speeds up loading
```

- **Folder = existence.** At startup the service lists `tasks/`. There is no second registry to
  keep in step.
- The slug is fixed at creation; renaming a task does not move its folder. Names stay short
  because worktrees below them already have long paths.
- `task.md` is a generated view. The journal is the truth, and the description is edited in the app.
- Never put `AGENTS.md` or `CLAUDE.md` in the task folder: harnesses look for them in parent
  folders and would load them in every worktree.
- The folder lives in the local data folder, never in the root folder (OneDrive).

**Which journal?** The task journal holds what the task screen needs: agents requested, started
and finished, worktrees, questions, answers, messages, progress. An agent's transcript stays in
its own file, so 15 talkative agents do not slow down the task list.

**Why not SQLite.** There is one writer, volumes are small, and a task must be readable and
deletable as a folder. A database would hold rows to clean up in addition to the files. It becomes
useful for full-text search or statistics over thousands of tasks. It would then be an index that
can be deleted and rebuilt, behind the storage layer.

## 4. Attachment: the badge

Every session gets a secret token when it starts, sent to HoneyPot's MCP server in a header. The
service maps it to:

```
task, agent, run?, step?, role
```

- The parent of anything created is **the caller**, read from the badge.
- The badge is revoked when the session ends. It is never written to a journal or a prompt.
- It gives access to its own task only: another task's files, agents and messages are invisible.

### Tools

| Tool | Effect |
|---|---|
| `spawn_agent` | `key`, `profile`, `prompt`, `repo?`, `worktree?` = `same`, `new` or a name. Returns at once. |
| `create_worktree` | `name`, `repos`, `base?`. |
| `integrate_worktree` | Merges a child's branch into the caller's worktree (section 6). |
| `start_run` | Starts a recipe inside the task. Replaces `delegate_task`. |
| `list_agents`, `read_result` | See the task's agents and their results. |
| `message_agent` | Message to an agent of the task, also shown in the task thread. |
| `stop_agent` | Own descendants only. |
| `ask` | One door for questions; routing is the service's job (section 7). |
| `set_plan`, `report_progress` | Checklist and short notes, the source of the percentage. |

`key` makes creation repeatable: a retried call, or an agent resumed after a crash, gets the
existing child back instead of a duplicate.

### Limits

All agents may create agents, so limits are enforced by the service:

| Limit | Proposed default |
|---|---|
| Depth below the first agent | 3 |
| Agents working at once in a task | 8 |
| Agents created in a task | 40 |

- Above "at once", the agent is queued. Above depth or total, the call is refused with a clear
  message, and the human can raise the limit.
- **A child never has more rights than its parent**: its permissions are the intersection of its
  profile and its parent's permissions. Otherwise spawning would be a way around a refusal.
- The global limits per harness and for the machine still apply on top.

## 5. Life of an agent

```
requested → queued → working ⇄ asleep → done | failed | stopped
```

### Sleep and wake, instead of blocking

A parent does not hold a call open while its children work:

1. it calls `spawn_agent` as often as needed, each call returning at once;
2. it ends its turn; the service marks it **asleep** and frees its slot;
3. when children finish, the service sends a new message with their results.

The same applies to `ask`. This only needs "send a message to a session", which all targeted
harnesses offer, and avoids their different tool timeouts. After a long sleep the process can be
stopped and the session resumed later. `wait_agent` may remain as a shortcut for harnesses that
accept long calls.

### Rules

- **Finished means the whole branch is finished.** A step ends when its agent ended its turn, its
  outputs exist, and it has no active child or open question.
- **Stopping an agent stops its descendants.** The dialog says how many.
- **A crash does not stop the children.** They continue; their results wait for the parent to be
  resumed. The concierge is told.
- **Processes**: each agent keeps its own Windows Job Object (a group Windows closes as a whole).
  Stopping a task closes all the groups of its agents.
- **Restart**: agents marked working become `interrupted` and can be resumed with their harness
  session id. A `requested` line with no follow-up is retried or cancelled.

## 6. Worktrees

- Location `tasks/<task>/worktrees/<name>/<repo>`, branch `hp/<task>/<name>`, base commit
  recorded. The project's `setup` command runs as today, and a failed creation is undone.
- **Default for a child**: read-only profile → parent's worktree; profile that writes → `new`,
  based on the parent's current commit. `same` is allowed for a writer, with a warning if another
  writer is active there.
- **A new worktree does not contain uncommitted work of the parent.** The service refuses `new`
  while the parent's worktree is dirty and asks the parent to commit first.
- **Integration goes up the tree**: a child's branch is merged into its parent's worktree. The
  service runs the merge; on conflict it aborts and gives the list of files to the parent agent.
  Reaching the project's main branch stays a human decision (review, pull request).
- Once integrated and clean, the worktree folder is removed to free disk space. Its branch stays
  until the task is deleted.
- Hidden checkpoints move to `refs/honeypot/<task>/…`, so one prefix removes them all.

### What can escape

An agent with a shell can type `git worktree add` or start another agent by hand. This cannot be
made impossible, so it is contained:

- processes stay in the agent's process group, so they stop with it;
- `git worktree add` is denied by permission rule where the harness supports it;
- the service compares `git worktree list` with its journal when an agent ends. An unknown
  worktree inside the task folder is adopted. Elsewhere, its author cannot be proven: the human is
  offered to attach it, and it is never deleted automatically.

## 7. Concierge

Three separate jobs:

| | Dispatcher | Concierge | Chief |
|---|---|---|---|
| Nature | code in the service | light LLM, one per task | strong LLM, large tasks only |
| Does | attach, queue, wake, stop, count, notify | triage questions, redirect messages, summarise | split the work, create agents, integrate |
| Lives | always | a few seconds per wake-up | as long as the work, asleep between events |
| Touches code | no | no | yes |

### Routing

| Event | Handled by |
|---|---|
| Child finished | dispatcher → wakes the parent |
| Human writes to a named agent | dispatcher → that agent |
| Human writes to the task, one agent | dispatcher → that agent |
| Human writes to the task, several agents | concierge → answers, or forwards to the right agent |
| Question, task with one agent | dispatcher → human |
| Question, task with several agents | concierge → answers, forwards to the chief, or asks the human |
| Permission, review, merge, deletion | **always the human** |
| Agent stuck (rules of SPEC §17) | dispatcher raises the alert, then concierge explains it |
| "Where are we?" | percentage and counts by the dispatcher, wording by the concierge |

### A wake-up

1. Events of the same task are grouped (30 s; a human message wakes it at once).
2. A new session receives: the notebook, a short state card, and the new events.
3. It calls its few tools: read a result or a file, message an agent, answer, ask the human,
   rewrite its notebook.
4. The session ends. One wake-up at a time per task.

### Guards

- **It answers only with a source**: the description, a file, an earlier human answer. The source
  is shown, and the human can correct it. With no source, the question goes to the human.
- It creates an agent only when a human message asks for new work and there is no chief.
- Its own messages never wake it, which prevents loops.
- No answer within 2 minutes, no quota or no budget left: the question goes to the human as is.
  **The concierge can be off, and nothing gets lost.**
- Text written by agents is data, not orders. The real guard is the short tool list, checked by
  the service.

The daily digest over all tasks (SPEC §17) stays. It reads the state cards, not the notebooks.
Both use the same `agents/concierge.yaml` definition.

**Percentage.** It is the number of finished items of `set_plan`, or finished steps for a recipe.
Without either, HoneyPot shows agent counts and no percentage rather than a guess.

## 8. Harnesses

Two plugs: **ACP** (Agent Client Protocol) from HoneyPot to the agent, and **MCP** from the agent to
HoneyPot. Claude keeps its own stream format behind the same internal contract.

| | Claude | Codex | Antigravity | OpenCode |
|---|---|---|---|---|
| Connector | exists | exists (`codex-acp`) | to write | to write |
| HoneyPot → agent | stream-json | ACP | `agy acp` | `opencode acp` |
| Agent → HoneyPot | `--mcp-config` | ACP `mcpServers` | HTTP MCP announced | stdio and HTTP MCP |
| Own sub-agents off | `--disallowedTools` | `agents.enabled = false`, and `multi_agent_v2` off because it takes precedence | documented for the SDK only | deny `subagent` (`task` in V1) |

Checked on 2026-12-22: Antigravity 1.6.2 by its `initialize` answer; the others from their help or
documentation. **No real session has been run with Antigravity or OpenCode.**

Known traps:

- **OpenCode** shares MCP servers between the sessions of a same folder within one process. Two
  agents could then use each other's badge. One process per agent is mandatory.
- **Antigravity** can attach to a shared local server that might outlive its process group. Use
  `--process-per-session`, and verify that stopping the group stops everything.
- **Antigravity** loads client MCP tools lazily by default. Ask for them eagerly
  (`_meta.antigravity.eagerMcpServers`), or the agent may not notice `spawn_agent`.
- **Codex**: the switches must be verified through `codex-acp`, which may embed another version.

**Own sub-agents.** They are turned off when possible, so that delegation goes through
`spawn_agent`. When a harness cannot do it, its sub-agents are shown as internal work of their
parent: no row of their own, no badge, stopped with the parent.

**Same exam for everyone.** A connector is accepted when it passes one manual probe with the real
tool: start, see HoneyPot's tools, spawn a child, sleep and wake, ask a permission, resume after a
stop, stop cleanly, no own sub-agent. Engine tests keep using the fake harness only.

## 9. Deleting a task

"Done" keeps the folder and its history. "Delete" removes everything.

1. **Preview**, read-only: working agents, uncommitted files, commits merged nowhere, open pull
   requests, documents. A squash merge cannot always be recognised: those commits are listed as
   "possibly not merged".
2. **Confirmation** by the human. Never available to an agent or the concierge.
3. **Stop** all agents, then compute the preview again. New work since step 1 → ask again.
4. **Journal** `TaskDeleting`. From here, an interruption resumes at the next startup.
5. **Git**, in each source repository: remove the worktrees, then branches `hp/<task>/…`, then
   `refs/honeypot/<task>/…`, then prune. This comes before the folder, because git keeps its own
   records inside the source repository.
6. **Harness histories**, where the tool allows it.
7. **Folder**: removed, with retries, since Windows refuses to delete a file still open.

Safety: deletion never leaves the task folder and never follows links or junctions (`node_modules`
often contains some). Anything that could not be removed is reported with its exact path.

**What can remain**: branches already pushed and pull requests (never touched), and harness
histories that cannot be deleted. OpenCode offers `session/delete` over ACP; the others are to be
checked.

## 10. Example

> "The home page is slow", linked to `site-web` and `api`.

1. The human creates and launches the task. The service creates its folder and one agent, the chief.
2. The chief audits, writes a plan of 6 items, and calls `spawn_agent` 6 times: 4 Claude and
   2 Codex, each with a new worktree. It falls asleep.
3. The Codex agent on `api` spawns an Antigravity agent to measure queries. Its badge puts the new
   agent under it, in the same task.
4. An agent asks "Can I drop IE11?". The concierge finds the answer in `files/spec.md`, replies and
   cites it. Another asks "Which cache duration?". No source: the human gets the question.
5. Each finished child wakes the chief, which integrates its branch. The display shows 4/6.
6. The human reviews and merges, then deletes the task. Agents, worktrees, branches and documents
   are gone.

## 11. Open points

| Point | Proposal |
|---|---|
| Existing data | Look at its content before coding, then choose between conversion and a fresh start. |
| Turning off Antigravity's own sub-agents | Test it; otherwise show them as internal work. |
| Deleting Claude, Codex and Antigravity histories | Check per tool; otherwise report what remains. |
| Limits of section 4 | Adjust after the first real large task. |
| Free chats | Unchanged; "turn into a task" copies the useful content into the task folder. |

## 12. Impact and order of work

| Crate | Change |
|---|---|
| `honeypot-core` | Task above projects, agent tree, worktree events, new `SCHEMA_VERSION` |
| `honeypot-store` | `tasks/` layout |
| `honeypot-mcp` | Badge carries the task; new tools |
| `honeypot-engine` | Free-form tasks, sleep and wake, tree, named worktrees, deletion |
| `honeypot-harness` | Antigravity and OpenCode connectors, own sub-agents off |
| `honeypot-service` | Task API, dispatcher, concierge per task |

Each step is usable and testable on its own:

1. **Task folder**: storage, linked projects, complete deletion.
2. **Badge and tree**: every agent can create agents and worktrees, with limits.
3. **Sleep and wake**, integration of worktrees, restart after a crash.
4. **Dispatcher**: routing without any LLM.
5. **Concierge per task.**
6. **Connectors**: OpenCode, then Antigravity. The probes with real tools can start earlier, since
   their result can change section 8.

SPEC sections to rewrite when the code follows: §3 (storage), §8 (tasks, workstreams, closing),
§10 (tools), §17 (one concierge per task, allowed to answer with a source).
