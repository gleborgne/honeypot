# Task-centric architecture

> **Status: approved, being implemented** in the order of section 13. Done: step 1 (task folder,
> linked projects, complete deletion). For the other steps, [`SPEC.md`](SPEC.md) (§7, §8, §10, §17)
> still describes the current code.
>
> Decided with the user: one folder per task, files stay the source of truth, every agent may
> create agents (within limits), deleting a task shows what would be lost and then removes
> everything, documents live on the task and not in agent chats, Antigravity is a priority, OpenCode
> and other harnesses wait. The rest is proposed, numbers included.

## 1. Rules that always hold

1. **Everything belongs to a task.** An agent, a run or a worktree created from inside a task is
   attached to that task, at any depth. No tool takes a task as a parameter.
2. **Only the service creates.** Agents ask; the service checks, records, then acts.
3. **Record the intent first.** "Requested" is written to the journal before a process starts or a
   worktree is created. A crash can leave an unfinished line, never an unknown resource.
4. **One fact, one file.** An event is written once, in one journal.
5. **Code before LLM.** What can be decided by a rule never wakes a model.
6. **Agents push, nobody digs.** Information worth keeping is published by the agent that has it, at
   the moment it has it. Neither the user nor the concierge reads transcripts to find it.
7. **No harness is special.** The design only relies on what every connector can do. Extras (a
   message delivered mid-turn, for example) are optimisations.

## 2. Model

| Thing | What it is | Parent |
|---|---|---|
| **Task** | The unit of work the user follows. Has 0..n linked projects and groups of projects. | none |
| **Run** | One execution of a recipe (YAML orchestration). Optional: a task can be free-form. | task or agent |
| **Agent** | One harness session with a role. | task, run or agent |
| **Worktree** | A named set of git worktrees, one per repository. | task; remembers the agent that asked |

The linked projects, and the projects inside the linked groups, give the task its **scope**: the
folders and repositories its agents can use.
An agent that needs another project asks for it, and the user decides.

**Free-form task.** Launching `agent:<name>` instead of a recipe starts that agent alone, the chief.
It creates the agents it needs. When it is done, the user reviews; a refusal sends it back to work.
Inside, it is a run of two built-in steps (`work`, `review`), so pause, restart and history behave as
in any run.

**Workstreams disappear as child tasks.** Work in another project becomes a run or an agent of the
same task, in that project's repositories. This removes the one-level limit and the
cross-project index, and makes deletion simple: there is only one task to delete.

## 3. Storage

```
<data>/
  global/events.jsonl            projects and their groups, devices, quotas, to-do order
  projects/<project>/            free chats
  concierge/                     daily digest across all tasks
  visit.json                     until when the user saw what the tasks did
  tasks/<slug>-<short id>/
    events.jsonl                 journal of the task: structure, decisions, messages
    task.md                      readable copy of the description, generated
    files/                       what the user brings: specs, screenshots
    documents/                   what agents publish: audit.md, plan.md, report.md, and their pictures/
      .versions/<name>/<n>.md    every version
    notes/                       working notes between agents
    private-notes.json           private notes of the user, never given to an agent
    ignored-files.json           unpublished files the user chose to ignore
    private/                     points "for me" and the review being written, never read by an agent
    runs/<run>/                  events.jsonl, structured outputs (JSON), frozen configuration
    agents/<agent>/              events.jsonl (transcript), session/
    worktrees/<name>/<repo>/     code
    concierge.md                 notes of the task's concierge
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
and finished, worktrees, questions, answers, messages, document versions, item statuses. An agent's transcript stays in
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
| `spawn_agent` | `key`, `profile`, `prompt`, `items?`, `repo?`, `worktree?` = `same`, `new` or a name, `worker?` (leaves the list once it succeeds). Returns at once. |
| `create_worktree` | `name`, `repos`, `base?`. |
| `integrate_worktree` | Merges a child's branch into the caller's worktree (section 6). |
| `start_run` | Starts a recipe inside the task. Replaces `delegate_task`. |
| `list_agents`, `read_result` | See the task's agents and their results. |
| `message_agent` | Message to an agent of the task, also shown in the task thread. |
| `stop_agent` | Own descendants only. |
| `ask` | One door for questions; routing is the service's job (section 8). |
| `publish_document`, `read_document`, `update_item`, `update_items`, `write_note`, `read_notes` | Documents and notes (section 7). |
| `report_progress` | `current`, `step?`, `total?`, `steps?`, `name?`: where the caller is in its own work, and the name the user sees (section 7). |

`key` makes creation repeatable: a retried call, or an agent resumed after a crash, gets the
existing child back instead of a duplicate.

### Limits

All agents may create agents, so limits are enforced by the service:

| Limit | Proposed default |
|---|---|
| Depth below the first agent | 3 |
| Agents working at once in a task | 8 |
| Agents created by agents in a run | 40 |

- Above "at once", the agent is queued. Above depth or total, the call is refused with a clear
  message, and the user can raise the limit.
- **A child never has more rights than its parent**: its permissions are the intersection of its
  profile and its parent's permissions. Otherwise spawning would be a way around a refusal.
  One exception: in a `supervised` step the user wrote the list of allowed agents in the recipe,
  so those agents keep their own permissions.
- The global limits per harness and for the machine still apply on top.

## 5. Life of an agent

```
requested → queued → working ⇄ asleep → done | failed | stopped
```

### Sleep and wake, instead of blocking

A parent does not hold a call open while its children work:

1. it calls `spawn_agent` as often as needed, each call returning at once;
2. it ends its turn; the service marks it **asleep** and frees its slot;
3. when **all** its children have finished, the service sends one new message with their results.
   A message from the user, a request of another agent or the answer to one wakes it up earlier.
   Mere news of another agent waits for its next turn.

The same applies to `ask`. This only needs "send a message to a session", which all targeted
harnesses offer, and avoids their different tool timeouts. After a long sleep (the same delay as a
long human wait) the process is stopped; the session is resumed when there is something to tell
it. The user can still write to it meanwhile. `wait_agent` may remain as a shortcut for harnesses that
accept long calls.

### Rules

- **Finished means the whole branch is finished.** A step ends when its agent ended its turn, its
  outputs exist, and it has no active child or open question.
- **Stopping an agent stops its descendants.** The dialog says how many.
- **A crash does not stop the children.** They continue; their results wait for the parent to be
  resumed. The concierge is told.
- **Processes**: each agent keeps its own Windows Job Object (a group Windows closes as a whole).
  Stopping a task closes all the groups of its agents.
- **Restart**: the run becomes `interrupted`. When the user resumes it, the step **goes on in
  place**: every agent comes back with the same id, parent and worktree, and the files are not
  touched. A working agent resumes its harness session and is told what happened; a sleeping one
  keeps sleeping; the results of the finished ones are still there. An agent whose conversation is
  lost starts again with its whole prompt and the state of its agents. If the first agent of the
  step has no known session, the step restarts from its checkpoint as before. Kept in memory only,
  so lost: file claims, unread messages between agents, permissions learned for the run.

## 6. Worktrees

- Location `tasks/<task>/worktrees/<name>/<repo>`, branch `hp/<task>/<name>`, base commit
  recorded. The project's `setup` command runs as today, and a failed creation is undone.
- **Default for a child**: the parent's worktree, with a warning advising `new` when another
  writer is active there. `new` starts from the parent's current commit.
- **Names** are short (24 characters: lowercase letters, digits, `-`), so paths stay short.
  Limit: 20 named worktrees per run. Asking for an existing name returns it.
- **A new worktree does not contain uncommitted work of the parent.** The service refuses `new`
  while the parent's worktree is dirty and asks the parent to commit first.
- **Integration goes up the tree**: a child's branch is merged into its parent's worktree. The
  service runs the merge; on conflict it aborts and gives the list of files to the parent agent.
  Reaching the project's main branch stays the user decision (review, pull request).
- Once integrated and clean, the worktree folder is removed to free disk space. Its branch stays
  until the task is deleted.
- Hidden checkpoints move to `refs/honeypot/<task>/…`, so one prefix removes them all.

### What can escape

An agent with a shell can type `git worktree add` or start another agent by hand. This cannot be
made impossible, so it is contained:

- processes stay in the agent's process group, so they stop with it;
- `git worktree add` is denied by permission rule where the harness supports it;
- the service compares `git worktree list` with its journal when an agent ends. An unknown
  worktree inside the task folder is adopted. Elsewhere, its author cannot be proven: the user is
  offered to attach it, and it is never deleted automatically.

## 7. Documents: information that comes up by itself

Today an audit is a file lost in the middle of an agent's conversation. Here it belongs to the
task, whoever wrote it, and survives the agent.

### Three kinds of writing

| | Document | Tracked item | Note |
|---|---|---|---|
| For | the user, and the agents | both | the agents |
| Example | audit, plan, report | "F3: images are not compressed" | "the cache key is built in `x`" |
| Shown | on the task page, at the top | inside its document, with a status | folded, on demand |
| Written by | its author; the user can edit it | the agent in charge, or the user | any agent of the task |

This replaces the scratchpad of a run (now `notes/`) and the Markdown artifacts of recipes (now
documents). JSON outputs that only feed the next step stay in the run.

### Tracked items

A document may declare items when it is published: `F1`, `F2`… each with a title and, if useful, a
severity. They are what makes it possible to check that **everything** in an audit was handled.

```
todo → doing → done → verified
          ↘ dropped (reason required)
```

- **Assignment is a link, not a sentence**: `spawn_agent(items: ["audit#F1", "audit#F4"])`. The
  service sets them to `doing`, and shows which agent has them. While that agent works, only it and
  the agents above it change them.
- **`done` carries evidence**: a short note from the agent. The service knows who and when; adding
  the commits and changed files by itself is not done yet.
- **`verified` is given by someone else**: the user, or an agent that did not do the work. The
  service refuses self-verification.
- **Nothing is forgotten**: items without an agent and items not finished are counted on the task.
  Marking the task as done lists them first.
- Items are updated one by one, so 15 agents can report at once without rewriting the same file.
- A plan is a document with items. The percentage of the task comes from there; there is no
  separate checklist. Without a plan, it comes from the steps of the running recipe.

### Progress of one agent

Items say what is handled **in the task**. Progress says where **one agent** is in its own work:
"step 3 of 5, choose the cache duration". The two are never added together.

| Source, in this order | Cost |
|---|---|
| The harness's own to-do list: ACP `plan` updates (steps with a status), or Claude's to-do tool calls, read by the connector | none |
| `report_progress(current, step?, total?, steps?)`, when the harness gives no list with work left | one short call per stage |

- An agent that works without saying where it is gets a short message in its running turn
  (`honeypot-engine/src/execution/agent/silence.rs`). What it does right now (`AgentPulse`,
  `honeypot-core/src/projection/pulse.rs`) is computed from its events.
- `total` is optional: an agent that does not know must not invent one. The interface then shows
  the current step without a bar.
- The latest value replaces the previous one. The number of steps may change on the way.
- Shown in the agents column and at the top of the agent's chat, with the full list of steps when
  the harness or the agent (`steps`) gives it.
- It wakes nobody. The concierge sees it in the state card.
- A step that has not moved for a long time is one more sign of a stuck agent, never a proof.
- The percentage of the task does not use it: ten agents at "3 of 5" do not mean 60 %.
- What a card says of the whole task (`TaskGlance`, `honeypot-core/src/projection/task_glance.rs`):
  the last tests, the files, the points, each plan on its own. Computed from memory; the files are
  counted with Git in the background (`honeypot-service/src/file_count.rs`).

**To check** for each connector: ACP defines `plan` updates, but no trial has shown yet that Codex
and Antigravity send them. HoneyPot reads the ACP updates and Claude's to-do tools.

### Tools made to be cheap

- `publish_document(name, kind, title, summary, path | content, items?, questions?)`. **`path` is preferred**:
  the agent writes its file once and the service copies it, instead of the model producing the
  whole text a second time. The path must be inside the agent's own folders.
- `summary` is one or two sentences. It feeds the task page, the other agents and the concierge.
- `read_document(name, section? | item?)` returns only the part needed.
- `update_item(item: "audit#F1", status, note?)`, or `update_items(items: [{id, status, note?}])`.
- Each agent starts with an **index** of the task's documents (name, summary, item counts), never
  with their full text.

A version file is written first, then the event that names it; `documents/<name>.md` is the copy of
the latest version. An edit by the user in an editor is detected and becomes a new version. While
its author works, only the author, its ancestors and the user can rewrite a document's body; later,
any agent of the task can. An agent replaces a text of the user only if it says which version it
read (`based_on`).

### Making sure agents do it

Instructions alone are not reliable, so there are four layers:

1. **Injected rules**, short and identical for every harness, sent in the starting prompt and in the
   MCP server's instructions: publish every audit, plan or report; update your items as you go; use
   notes for other agents; never leave a result only in the chat.
2. **Automatic by the service, no LLM**: the last message of an agent is sent to its parent and
   stays in the journal. Markdown artifacts become documents. Statuses, durations and counts are
   recorded without asking anyone.
3. **A reminder during the work, no other LLM**: 15 actions, or 5 minutes, without news → a message in
   the running turn. Ignored, it comes less and less often. What each agent said is counted
   (`Tracking`, `honeypot-core/src/projection/tracking.rs`), to see whether the rule is followed.
4. **A check at the end of the turn, no LLM**: item still `doing`, or expected document missing →
   **one** reminder to that agent, which still has its context. After that, the gap is shown to the
   human. Not done yet: offering to publish the new Markdown files left in the worktree.

Safety net: on any message or file in an agent's chat, the user has a **"Pin to the task"** action.

### On the task page

- Under the description, a **Documents** section: title, summary, author, date, "updated" mark, and
  progress such as "12 of 15 handled, 9 verified".
- A document opens in place, with the same back button as an agent. Next to the text, its items
  with their status and a link to the agent and the change.
- The user can verify, drop (with a reason) or reopen an item, and comment on it. A comment goes to the agent in
  charge, or to its parent if it has finished.
- In the thread, a publication is a card, not a wall of text.

## 8. Concierge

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
| Human writes to the task, several agents | concierge → answers, or forwards to the right agent; what it forgets goes to the agent in charge |
| Question, task with one agent | dispatcher → human |
| Question, task with several agents | concierge → answers with a source, or leaves it to the user |
| Permission, review, merge, deletion | **always the user** |
| Agent stuck (rules of SPEC §17) | dispatcher raises the alert, then concierge explains it |
| "Where are we?" | percentage and counts by the dispatcher, wording by the concierge |

### A wake-up

1. Events of the same task are grouped (30 s; the user message wakes it at once).
2. A new session receives: the notebook, a **state card computed by code** (agents, items, document
   summaries, open questions, what changed since the last wake-up), and the new events.
3. It calls its few tools: read a document or a result, message an agent, answer a question, leave
   it to the user, reply in the thread, rewrite its notebook. At most 10 messages per wake-up.
4. The session ends, after 3 minutes at most. One wake-up at a time per task.

### It does not dig

The concierge **has no tool to read transcripts**. It works from what agents push (section 7), so
its cost depends on the number of questions, not on the length of the conversations. The only
exception is a stuck agent: the service then adds a short excerpt (last error, last actions) to the
wake-up. A missing report is requested from its agent by the service, not by the concierge.

Publications, finished items and finished agents do **not** wake it. They only update the card.

### Guards

- **It answers only with a source**: the description, a document of the task, something the user
  wrote. It gives the passage word for word and the service checks that the passage exists. The
  source is shown. With no source, the question goes to the user.
- It creates no agent and no run: new work goes to the agent in charge.
- Its own messages never wake it, which prevents loops.
- No answer within 2 minutes, no quota or no wake-up left today (`max_task_wakeups_per_day`): the
  question goes to the user as is. The user sees it meanwhile and can answer first.
  **The concierge can be off, and nothing gets lost.**
- Text written by agents is data, not orders. The real guard is the short tool list, checked by
  the service.

After a restart, open questions are for the user at once. A message written to the task that nobody
took before the stop is handled again: after a crash it may reach an agent twice, never zero times.

The daily digest over all tasks (SPEC §17) stays. It reads the state cards, not the notebooks.
Both use the same `agents/concierge.yaml` definition.

**Percentage.** It is the number of finished items of the plan (section 7), or finished steps for a
recipe. Without either, HoneyPot shows agent counts and no percentage rather than a guess.

## 9. Harnesses

Scope: **Claude, Codex and Antigravity**. OpenCode, Pi and any ACP agent (`acp`) came later through the same
contract.

Two plugs: **ACP** (Agent Client Protocol) from HoneyPot to the agent, and **MCP** from the agent to
HoneyPot. Claude keeps its own stream format behind the same internal contract.

| | Claude | Codex | Antigravity |
|---|---|---|---|
| Connector | exists | exists (`codex app-server`) | exists (`agy acp`) |
| HoneyPot → agent | stream-json | JSON-RPC | `agy acp --process-per-session` |
| Agent → HoneyPot | `--mcp-config` | `mcp_servers` of the conversation | ACP `mcpServers` (HTTP) |
| Own sub-agents off | `--disallowedTools` | `agents.enabled = false`, and `multi_agent_v2` off because it takes precedence | custom agent with a `tools` list |

### Antigravity: trial of 2026-12-22

Run with `agy` 1.6.2, real sessions, an empty folder and a throwaway MCP server.

| Checked | Result |
|---|---|
| Sees HoneyPot's tools, badge received in the header on every call | yes |
| Publishes a document, updates an item, asks for a child agent | yes |
| Ends its turn, then continues when told the child's result | yes |
| Process killed, new process, `session/resume`: remembers the child's result | yes |
| No `agy` process left after stopping the process tree | yes |
| Own sub-agents by default | present: `define_subagent`, `invoke_subagent`, `run_workflow`, `swarm` |
| Own sub-agents with a custom agent (`--agent`, `tools` = read, write, edit, run) | absent from the tool list the agent gives |

Consequences for the connector:

- Always launch with a HoneyPot agent definition whose `tools` list is explicit and has no
  delegation tool. An unknown tool name makes every turn fail while `stopReason` still says
  `end_turn`: the connector must treat this as an error, and the names must be checked at startup.
- The definition is read from `.agents/agents/` in the working folder. Start the session in the
  agent's own `session/` folder and give the worktree as an additional directory, so nothing is
  added to the user's repository. Verified with the real tool.
- The user's own settings may approve everything (`toolPermission: always-proceed`), and then no
  permission request arrives. The connector writes a `PreToolUse` hook in the session folder that
  answers `force_ask`: every tool call asks again, and the user's settings are not touched. A hook
  that fails lets the tool run, so ours only prints a file.
- Model and effort are set per session with `session/set_config_option`.
- It opened HoneyPot's MCP instructions by itself before the first call in both trials, so layer 1 of section 7 has a
  natural place there.

Not tested: long sessions, several agents in parallel, real code changes.

### Others

- **OpenCode** shares MCP servers between the sessions of a same folder within one process, so two
  agents could use each other's badge. HoneyPot starts one process per agent.
- When a harness cannot turn off its own sub-agents, they are shown as internal work of their
  parent: no row of their own, no badge, stopped with the parent.

**Same exam for everyone.** A connector is accepted when it passes one manual probe with the real
tool: see HoneyPot's tools, publish a document, spawn a child, sleep and wake, ask a permission,
resume after a stop, stop cleanly, no own sub-agent, own to-do list readable or not. Engine tests keep using the fake harness only.

## 10. Deleting a task

"Done" keeps the folder and its history. "Delete" removes everything.

1. **Preview**, read-only: working agents, uncommitted files, commits merged nowhere, open pull
   requests, documents with an **Export** action. A squash merge cannot always be recognised: those commits are listed as
   "possibly not merged".
2. **Confirmation** by the user. Never available to an agent or the concierge.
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
histories that cannot be deleted (to be checked per tool).

## 11. Example

> "The home page is slow", linked to `site-web` and `api`.

1. The user creates and launches the task. The service creates its folder and one agent, the chief.
2. The chief audits and publishes `audit.md` with 15 items, F1 to F15. It appears on the task page.
3. It calls `spawn_agent` 6 times, with Claude, Codex and Antigravity agents. Each gets its items and
   a new worktree. The chief falls asleep.
4. The Codex agent on `api` spawns an Antigravity agent to measure queries. Its badge puts the new
   agent under it, in the same task.
5. An agent asks "Can I drop IE11?". The concierge finds the answer in the description, replies and
   cites it. Another asks "Which cache duration?". No source: the user gets the question.
6. Agents mark their items as done. The page shows "11 of 15 handled" without waking any model.
7. Children finish; the chief wakes, integrates their branches, and starts an agent that did none of
   the fixes to verify the items one by one.
8. The user opens the audit: 14 verified, 1 dropped with its reason. They review, merge, export the
   audit if wanted, then delete the task. Agents, worktrees, branches and documents are gone.

## 12. Open points

| Point | Proposal |
|---|---|
| Existing data | Look at its content before coding, then choose between conversion and a fresh start. |
| Deleting Claude, Codex and Antigravity histories | Check per tool; otherwise report what remains. |
| Limits of section 4 | Adjust after the first real large task. |
| Free chats | Unchanged; "turn into a task" copies the useful content into the task folder. |

## 13. Impact and order of work

| Crate | Change |
|---|---|
| `honeypot-core` | Task above projects, agent tree, worktree, document and item events, new `SCHEMA_VERSION` |
| `honeypot-store` | `tasks/` layout |
| `honeypot-mcp` | Badge carries the task; new tools |
| `honeypot-engine` | Free-form tasks, sleep and wake, tree, named worktrees, deletion |
| `honeypot-harness` | Antigravity connector, own sub-agents off for the three harnesses |
| `honeypot-service` | Task API, dispatcher, concierge per task |

Each step is usable and testable on its own:

1. **Task folder**: storage, linked projects, complete deletion.
2. **Badge and tree**: every agent can create agents and worktrees, with limits. Done:
   the agent tree, its limits, sleep and wake, named worktrees, `start_run`.
3. **Documents and items**: publication, tracking, injected rules, end-of-turn check. Done.
4. **Antigravity connector.** Done.
5. **Integration of worktrees**, long sleeps without a process, restart after a crash. Done.
6. **Dispatcher**: routing without any LLM. Done: thread of the task, message to the task or to
   a named agent, answer to a waiting question.
7. **Concierge per task**, last: by then most of the tracking works without it. Done.

SPEC sections to rewrite when the code follows: §3 (storage), §7 (artifacts), §8 (tasks, workstreams, closing),
§10 (tools), §17 (one concierge per task, allowed to answer with a source).

## 14. Follow, understand, act

What the product does is in [`SPEC.md`](SPEC.md) §8 and §17. Here: what is written, what is
computed from it, and where it lives.

### Events

The journals stay the only record. What is private is never a line of one: what is made from a
journal (threads, prompts, digests, small jobs) cannot leak it.

| Journal | Version | Events of these subjects |
|---|---|---|
| Task (`TaskEvent`) | 3 (2: the logbook, 3: the review by an agent) | points (`PointAdded`, `PointChanged`, `PointsOrdered`, `PointsPromised`, `PointsReceived`, `PointsSubmitted`, `TaskFollows`), documents (`DocumentQuestionAnswered`, `DocumentAnswerDelivery`), `BatchClosed`, `BatchNoted`, `AgentReview` (asked, started, done, failed, stopped, handled), `TeamAnswered` |
| Run (`ExecutionEvent`) | 3 (3: `point_marked`) | `PointMarked` (start and end of a point), `Team` (same file, hand-back, agent down, choice, two versions, choice between them), `GateAnswered` with what the user had seen and chose for the open points |
| Project (`ProjectEvent`) | 2 | free chats only |
| Global (`GlobalEvent`) | 1 | |

The intention to send points is written **before** they go, in optional fields of
`PointsSubmitted` and not in an event of its own: an older HoneyPot cannot open a journal with
an unknown event, and skips an unknown field.

### Projections

`STATE_VERSION` (a snapshot of another version is rebuilt): run 15, task 13, project 5, global 3.
All in `honeypot-core/src/projection/`.

| Question | Module |
|---|---|
| Where is a point, what did each sending give | `point_state` (the only word), `point_rounds`, `task_sending`, `entrusted` (which agents have a say), `point_words` (as an agent reads it) |
| Which code belongs to a point | `point_marks` |
| What the Board says of a task | `task_glance`, `work_seen` (tests, files, last words, tries), `said` |
| What a run produced | `result_facts` |
| The logbook, the review by an agent | `logbook`, `agent_review` |
| The team | `team_seen`, `team_lanes`, `shared_files` |
| An earlier version of a document | `task_versions` |

Rules without state, beside them in `honeypot-core/src/`: `batch` (where a batch begins and ends),
`stall` (the alerts, going in circles included), `visit`, `review_guide`, `team_plan`,
`team_view`, `roles`, `orphans`, `private_draft`, `private_note`.

### Where it lives

| Subject | Service | Elsewhere |
|---|---|---|
| Points | `api/points/`, `api/private_drafts.rs` | store `private_drafts.rs` |
| Documents, questions, reactions | `api/documents/`, `api/private_notes.rs`, `api/orphans.rs`, `orphans.rs` | store `private_notes.rs`, `ignored_files.rs` |
| Guided review | `api/review/` | workspace `point_marks.rs`, engine `execution/ctx/point_marks.rs` |
| Review by an agent | `api/agent_review/` | config `review_run.rs`, engine `tools/read_only.rs`, `tools/remarks.rs` |
| Teams | `api/team/` | engine `execution/planned/`, `execution/hand_back.rs` |
| Logbook, concierge notes, small jobs | `batches.rs`, `api/logbook.rs`, `task_concierge/` | |
| Visit, result, roles | `api/visit.rs`, `api/result.rs`, `api/roles.rs`, `roles.rs` | store `visit.rs`, `settings.rs` |

The words and counts of the screens are pure functions of `honeypot-view`, shared by the app and
the phone (through `honeypot-mobile`). The routes are in
[`API.md`](../src/crates/honeypot-service/API.md).

### In the background

Nothing below is waited for by a request, and a screen works without it.

| Work | When | If it is lost |
|---|---|---|
| Files changed per task (`file_count.rs`) | once the agents are quiet | kept in memory: what the agents said they wrote shows |
| Closing a batch (`batches.rs`) | after each event of a run, once nothing moved for 30 s | made again from the journals, never twice; at start, for a batch cut by a stop |
| Files changed by commands (`folder_marks.rs`) | when a batch begins and ends | the batch shows what its agents said |
| Note of a batch (`task_concierge/jobs/`) | after it is closed | the entry shows the facts |
| Code of a point (workspace, hidden refs) | when an agent starts and ends it, one at a time per folder | the review says the code of that time is gone |
| Following a review by an agent (`api/agent_review/follow.rs`) | while it runs | not resumed after a stop of the service |
