---
up:
related:
created: 2026-12-01
tags:
  - area
---
# HoneyPot — Specification

> Version 0.4 — 2026-12-01. Step completion and failure handling, deadlock-free scheduler, config frozen at launch, direct launch inside a repository, contradictions fixed, V1 / V1.1 / V1.2 scope, new ideas (JSON schema, run report, dependencies, scheduled launch…).

## 1. Vision

HoneyPot is a desktop application that acts as the **conductor of LLM coding agents**. The user does not supervise agents one by one: they supervise **tasks**, on a kanban board, and step in only at key moments (approving a plan, answering a question, reviewing a result).

Existing tools (T3 Code, Orca…) adapt the old workflows without rethinking them, and often impose worktrees and a view siloed on one directory or one git repo.
HoneyPot:
- rethinks the workflow around user-defined **orchestrations** (spec → approval → dev → review → PR);
- lets the user choose **worktree or current branch** for each run;
- is independent of the LLM provider, using the user's **existing subscriptions** through their official CLIs.



HoneyPot makes tasks the main unit of work and tracking, not agents or git repos.

&nbsp;

**Audience**: the author first, but published as open source on GitHub from the start (simple installation, docs, clean config).

**License**: MIT OR Apache-2.0 (the standard Rust dual license).

## 2. Glossary

| Term | Definition |
|---|---|
| **Harness** | CLI program that runs an LLM and gives it tools: Claude Code, Codex, Antigravity, OpenCode, Pi… |
| **Agent** | Reusable behavior: harness + model + instructions + skills + permission policy. |
| **Orchestration** | Workflow made of steps (YAML file), most often agents. |
| **Task** | A project's work card. The only object visible on the kanban. |
| **Group** | A named set of projects. A group can hold other groups. It arranges the projects and can be linked to a task; it has no configuration of its own. |
| **Run** | One launch of an orchestration on a task. A task can have several runs (e.g. a failed attempt, then a second one). Replaces the notion of "job". |
| **Chat** | Free conversation with an agent, inside a project, outside any orchestration. |
| **Root folder** | Configurable folder that holds all HoneyPot configuration (agents, orchestrations, projects). |
| **Home folder** | A project's folder, inside the root folder (config, prompt, skills). Each agent runs in an isolated session directory backed by this folder, except the free-chat agent, which starts in the home folder itself. |
| **Document** | What agents write for the human and for the other agents: audit, plan, report. Belongs to the task, has versions, and may track **items** with a status (§8). |
| **Note** | Working fact agents leave for each other, by topic (per task or per project). |
| **Memory** | **[Later]** Facts validated by the human, given to every agent of the project. |
| **Inbox** | Everything that waits for a human action (questions, approvals, proposed memory facts…). |
| **Concierge** | A small agent definition with two jobs: sorting the messages and questions of one task, and the daily digest over all tasks (§17). |

## 3. Architecture

```
┌──────────────────────┐      ┌──────────────────────┐
│ Desktop app          │      │ Mobile webapp         │
│ (Rust + GPUI, rich)  │      │ (light view, LAN)     │
└──────────┬───────────┘      └──────────┬────────────┘
           │   Local API (HTTP + WebSocket) │
           └──────────────┬────────────────┘
                ┌─────────▼─────────┐
                │ HoneyPot service  │  ← runs in background (tray icon)
                │ (Rust)            │
                │ - orchestration engine
                │ - harness connectors
                │ - internal MCP server
                │ - JSONL files (live state)
                └─────────┬─────────┘
                          │ launches / drives
        ┌─────────────────┼──────────────────┐
     claude CLI       codex (ACP)         agy (Antigravity)  …
```

- **Central service** in Rust, separate process. Tasks keep running when the desktop app is closed. The desktop app and the webapp are only clients.
- **Desktop app**: native, smooth, minimal CPU/memory footprint. **No webview** (Tauri/Electron ruled out).
  - Choice: **GPUI** (Zed's UI framework) + **gpui-component** (≈75 components: markdown, Tree-sitter highlighting, code editor, virtualized lists, tabbed dock).
  - **Main risk**: GPUI is pre-1.0, the crates.io version has been frozen since late 2025, docs are thin. Coding agents are likely to generate code for the wrong version.
  - **Mitigation**:
    - pin a single Git revision of GPUI, never mix lines;
    - keep the UI layer thin on top of a UI-independent core;
    - **throwaway prototype first** (2–3 days, on Windows): **live scrolling agent log** (thousands of lines arriving continuously: this is the most-watched screen) + read-only diff view + simple kanban. Measured **Go / No-Go** criteria: text selection and copy-paste, smooth scrolling/resizing, tray (systray) icon independent of the window, incremental build time and the ability of an LLM agent to write GPUI code without looping on errors, RAM use with 50 cards + a 1,000-line diff. If the trial fails, the framework is discussed again (still no webview).
  - To build ourselves on GPUI: kanban drag-and-drop, read-only diff view (V1) then inline comments on lines, and later the graphical orchestration editor.
- **Mobile webapp**: separate, simple web interface, served by the service. Local network access only.
- **Platforms**: Windows first (most of the audience), but cross-platform (macOS, Linux).
- **Storage**:
  - **Configuration** (agents, orchestrations, skills, memory) → text files in the **root folder**, versionable with git.
  - **Live state** (tasks, runs, agent logs, artifacts) → **files** (JSONL journal + snapshots, see below) in the application's data folder (e.g. `%LOCALAPPDATA%\HoneyPot`), **never** in the root folder (risk of corruption if the root is in OneDrive).
  - **No database** in the MVP: a single process writes (the service), and the event journal is naturally a file to which lines are appended.

> Legend: **[MVP]** = in V1; **[V1.1]** / **[V1.2]** = next versions already planned; **[Later]** = after that (see §15).

### Event journal **[MVP]**
The core of the service is an **append-only event journal** (we add, we never modify): agent message, tool call, permission request and answer, step state change, human approval, checkpoint… The visible state (kanban, run status) is **recomputed from the journal** (event sourcing).

What this brings:
- recovery after a crash (we re-read the journal);
- client synchronization (desktop, mobile): they subscribe to the event stream;
- "rewind": see what an agent did at a given moment;
- the basis of statistics (§14).

#### Three journal levels
- **Global journal, minimal**: only what depends on no project — projects added / removed, mobile devices paired / revoked, quota events per harness / account (quota exhausted, quota back), and the order of the to-do list.
- **Per-project journal**: its free chats.
- **Per-task journal**: the task itself (creation, change, linked projects, runs, closing), and one file per run.

Each task has **one folder** that holds everything about it. The folder is the task: at startup the service lists `tasks/`, there is no other registry. Deleting the folder deletes the task.

#### File storage
```
<app data>/
  global/events.jsonl                       ← minimal global journal
  projects/<project>/
    events.jsonl                            ← free chats (creation, title)
    chats/<id>/events.jsonl                 ← journal of a free chat
    snapshots/                              ← regular snapshots of the project state
  tasks/<slug>-<short id>/
    events.jsonl                            ← the task (creation, change, runs, status)
    snapshots/                              ← regular snapshots of the task state
    files/                                  ← screenshots and files given by the human
    documents/                              ← latest version of each document (<name>.md), older ones in .versions/
    notes/                                  ← notes of the agents, one file per topic
    runs/<id>/events.jsonl                  ← journal of one run
    runs/<id>/artifacts/                    ← artifacts of the run
    runs/<id>/sessions/<agent>/             ← ephemeral session directory of an agent
    worktrees/<name>/<repo>/                ← code
  global/snapshots/
```
- **JSONL format**: one line = one JSON event (timestamp, type, data).
- **Single writer**: the central service. Clients (desktop, mobile) only read through the API.
- **Durability vs streaming**: we distinguish two flows:
  - **Durable events** (state change, complete message at end of turn, tool call, permission, verdict, artifact) → written to the JSONL and forced to disk (`fsync`). On restart, a last line cut off by a crash is ignored.
  - **Streaming deltas** (tokens/chunks while being typed) → ephemeral, broadcast over WebSocket to connected clients but never individually `fsync`ed (avoids saturating IOPS on Windows NTFS and bloating the JSONL).
- **Atomicity**: design rule → one event = one line in a single file, which is the only source of truth. No update that touches several files at once.
- **Format version**: each event carries a schema version number (`v`). On load, old formats are converted on the fly. So a HoneyPot update can always re-read old journals.
- **Config frozen at launch**: when a run starts, the *resolved* orchestration (sub-orchestrations expanded, overrides applied, agent definitions, permission policy) is copied into the first event of the run's journal. Changing a YAML while a run is in progress has no effect on it, and rewind stays exact.
- **State computed in memory**: at startup, the service loads the latest snapshot then replays the later events.
- **Abstract "storage" layer** in the code: if statistics or search become heavy, an index (e.g. SQLite) can be added behind this layer **[Later]**, without changing the rest. The JSONL files remain the source of truth.

### Scheduler **[MVP]**
A "gate" limits the number of agents active at the same time, on **two levels**:
- **Global scheduler, minimal**: it protects what is shared between all projects, i.e. subscription quotas and the machine.
  - limit **per harness / account** (e.g. 4 Claude agents, 3 Codex, 2 Antigravity);
  - **total** limit of agents (RAM / CPU);
  - fair sharing between the waiting projects (each in turn).
- **Per-project scheduler**: it manages the project's queue.
  - agent limit specific to the project (e.g. max 3 for this project);
  - priority adjustable per task;
  - build/test guard on the current branch (§8).
- An agent only starts when **both levels** agree: the project chooses which step goes first, the global one says whether a slot is free.
- **No deadlock**: a slot is only held by an agent that is *working*. An agent that waits (supervisor in `wait_agent`, agent in `ask_human` or a permission request) **gives up its slot**, and takes it back with priority when the wait ends. The same goes for an agent that sleeps while the agents it created work (§10). Without this rule, supervisors waiting for their sub-agents could hold all the slots: the sub-agents would never start and everything would stay blocked.
- **Long human wait**: past a configurable delay (e.g. 15 min), the process of the waiting agent is stopped to free RAM. It is restarted with the harness's session resume when the human answers. The same goes for an agent that sleeps for as long while the agents it created work: its session is resumed with their results, or with a message of the human.
- Extra steps wait their turn (visible state: "queued", with the reason: project limit or global quota);
- the scheduler is also the main lever on RAM use: each agent process weighs ~150–400 MB (order of magnitude), far more than the interface.

## 4. Root folder and projects

The path of the root folder is configurable.

```
<HoneyPot root>/
  agents/            ← shared agent definitions (YAML)
  orchestrations/    ← shared orchestrations (YAML)
  skills/            ← shared skills (standard format: folder + SKILL.md)
  projects/
    my-project/      ← project home folder
      project.yaml    ← name, project repositories, settings
      AGENTS.md      ← project system prompt
      skills/
      agents/        ← local redefinitions (replace the shared version of the same name)
      orchestrations/
      memory/       ← one markdown file per validated fact [Later]
```

- A **project** = a home folder + a list of one or more directories / git repositories (GitHub and Azure DevOps supported).
- **Isolated session directory** (same behavior for single- and multi-repo): each agent starts in an **ephemeral session directory** created by HoneyPot in the application's data folder (`%LOCALAPPDATA%`), with access to the project's repositories (or worktrees) through the harnesses' "additional directories" options (and their paths injected into the context).
- **Direct launch inside a repository**: an `agent` step (option `workdir: <repo>`) or a supervisor (`repo` parameter of `spawn_agent`) can launch an agent **directly inside a repository or its worktree**. Harnesses are optimized to start in the repository: they read its `CLAUDE.md` / `AGENTS.md`, its relative paths and its own settings there. In this case, HoneyPot's config (prompt, skills, MCP, permissions) goes only through CLI options, without writing any file in the repository (feasibility to check per harness, especially for skills).
- **Prompt merge order**: project prompt (`AGENTS.md` of the home folder) + agent instructions, then the repository's own `AGENTS.md` / `CLAUDE.md`, which the harness reads itself if it finds it.
- **Worktree preparation**: `project.yaml` declares a `setup` command per repository (e.g. copy the `.env`, `npm install`), run when each worktree is created. Without it, a fresh worktree is often unusable.
- Dev agents **do not modify** the home folder, except through MCP tools (memory proposals). Only the free-chat agent starts in the home folder (see §9).
- An agent or orchestration defined in the project **replaces** the one of the same name at root level.

### Editing from the interface
The interface can create, modify and delete projects (`project.yaml`, `AGENTS.md`), agents and orchestrations, without opening the files. **The YAML files remain the source of truth**: the interface writes to these same files, and a hand edit stays possible at any time.
- Each write is **validated before replacing the file** (atomic write): invalid content is refused, with the errors and their position (line, column).
- **No silent overwrite**: if the file changed since it was read (hand edit, another window), the write is refused and the interface offers to reload.
- Comments are kept as far as possible (unchanged keys keep their text; the orchestration editor works on the raw text).
- Deleting an agent or orchestration that is still used asks for confirmation, with the list of what uses it. Deleting a project **never** touches its repositories; also erasing its home folder is an explicit choice.

### Models and effort
The forms (agent, concierge, new chat) ask **the harness itself** for its models and the effort levels of each: no list is written in HoneyPot.
- The CLI is run in the temporary folder, with **no LLM call**, and killed after its answer. The answer is kept for the life of the app; opening the list reads it again after 10 minutes, or at once after a failure.
- The model stays a free text: a name absent from the list is accepted. No list (harness not installed, no answer): the name is typed by hand and the usual levels are offered (low, medium, high, max).
- Changing the harness puts the model back to its default, and the effort too when the new model does not offer it.
- `effort` accepts any lowercase word. `honeypot validate` cannot tell a typo from a new level: the harness decides.

### System prompt and skills
HoneyPot **translates**: you write once (`AGENTS.md` + skills in `SKILL.md` format), and at launch HoneyPot generates the prompt and skills where each harness expects them (e.g. `CLAUDE.md` / `.claude/skills` for Claude, `AGENTS.md` for Codex…) **in the agent's session directory** (by copy or through dedicated CLI flags — no Windows symlinks, no write in the shared home folder nor in git repositories). So several agents with different skills can run in parallel on the same project without collision.

Implementation for Claude Code: only the skills listed by the agent are **copied** (whole folder) into `<task folder>/runs/<run>/sessions/<agent>/.claude/skills/<name>/`, and this session directory is passed with `--add-dir` (Claude Code loads the skills of the `.claude/skills/` of each added folder, see <https://code.claude.com/docs/en/skills>). The session directory is deleted at the end of the session. A project skill replaces the one of the same name at root level.

## 5. Agents

An agent is defined in YAML:

```yaml
# agents/dev.yaml
name: dev
harness: claude          # claude | codex | antigravity | opencode | pi
model: sonnet
effort: medium           # a level of the harness and model (low, high, xhigh…), if it has any
instructions: |
  You are a developer. You implement the part of the plan that is entrusted to you…
skills: [tdd, project-conventions]   # folders skills/<name>/SKILL.md (root or project)
permissions:
  edit_files: workspace  # free inside the workspace
  run_commands: ask      # allow | ask | deny, or list of allowed patterns
  network: ask
  delete_files: ask
  git_push: deny
tools:                   # built-in tools available (availability, not authorization)
  allow: [Read, Edit, Write, Glob, Grep, Bash, Skill]   # absent = all the harness's tools
  deny: [WebFetch]       # removed from the agent's context
mcp_servers:             # extra MCP servers (HoneyPot's is always plugged in)
  - name: github
    type: http           # stdio (default) | http | sse
    url: https://api.githubcopilot.com/mcp/
    headers: { X-Client: honeypot }   # HTTP headers (optional)
  - name: files
    command: npx         # stdio: command, args, env
    args: [-y, "@modelcontextprotocol/server-filesystem", "."]
    env: { LOG_LEVEL: warn }
fallback: dev-codex      # replacement agent if quota is exhausted (optional)
user_settings: true      # load the user's personal settings for the harness (default true)
```

- **Default policy**: free modification of workspace files; ask for the rest (network, deletion, git push).
- **Overrides**: a single priority order, rightmost wins → `agent definition` < `project rules` (in `project.yaml`, including the permissions learned "in this project") < `child orchestration` < `parent orchestration`. An orchestration can change an agent's harness, model, permission policy and tools (`tools`) for one step; for `tools`, each defined field (`allow`, `deny`) replaces the one of the lower level. `skills` and `mcp_servers` are part of the agent definition and are not overridden (use another agent). Nothing is redefined when a task is launched.
- **`tools`**: decides which built-in tools **exist** for the agent, not which are **authorized** (that is the role of `permissions`). Claude Code: `allow` → `--tools` (does not affect MCP tools; empty list = no built-in tool), `deny` → `--disallowedTools`. Never `--allowedTools`, which would pre-authorize. The tools of the HoneyPot MCP (`mcp__honeypot__*`) cannot be removed: `honeypot validate` refuses a `deny` that would hide them. With `skills` and an `allow` list, add `Skill` (warning otherwise).
- **`mcp_servers`**: `name` (unique, `honeypot` is reserved), `type` (`stdio` by default, `http`, `sse`), then `command`/`args`/`env` (stdio) or `url`/`headers` (http, sse). They are added to the HoneyPot server; their tools are **not** pre-authorized: each call goes through the permission policy (unknown tool = ask, except with full access).
- **`skills`**: names of `skills/<name>/` folders containing a `SKILL.md`, searched in the project then at root; an unknown name is a `honeypot validate` error. See §4 for installation.
- **`user_settings`** (default `true`): `true` = the harness behaves as when the user launches it by hand (personal settings loaded); `false` = they are set aside and only the repository's apply (Claude Code: `--setting-sources project,local`). No effect for harnesses with no equivalent; specific to the agent, an orchestration does not override it.
- **Safety modes**: the agent form offers four ready-made settings that fill the five rules at once. A mode is not stored: it is read back from the rules, and rules that match none show as a custom setting.

  | Mode | `edit_files` | `run_commands` | `network` | `delete_files` | `git_push` |
  |---|---|---|---|---|---|
  | Ask for approval | `ask` | `ask` | `ask` | `ask` | `deny` |
  | Accept edits (default) | `workspace` | `ask` | `ask` | `ask` | `deny` |
  | Work alone | `workspace` | `allow` | `allow` | `ask` | `deny` |
  | Full access | `allow` | `allow` | `allow` | `allow` | `allow` |

  `run_commands: allow` also lets the read-only tools read outside the workspace. Full access never asks, not even for a tool the policy does not know (extra MCP servers).
- Permission requests not covered by the policy go up to the **inbox**.

### Permissions that learn **[MVP, simple version]**
A permission request offers three positive answers:
- **Yes, once**;
- **Always in this project** → the rule is added to the project's policy;
- **Always for this agent** → the rule is added to the agent's definition.

When the request edits a file outside the working folder, the human also picks how far "always" goes: this file, its folder, or a wider one (the folder of temporary files, else the folder above). The rule is then a pattern such as `C:\Temp\*` in `edit_files`: the agents may edit **and read** everything in it. A drive, the home folder and what contains it are never offered, and are refused by the service. Commands are not covered: they keep their own rule.

Learning about a file elsewhere keeps the workspace free: in a list of patterns, `workspace` stands for it.

The inbox empties over time. Learned rules are written into the YAML files of the root folder (`learned_permissions` of `project.yaml` or of the agent), visible and revocable from the interface or by hand.

### What permissions protect (and what they do not)
- Permissions are a **guard against mistakes** by a well-meaning agent. They are **not a sandbox**: a `git_push: deny` rule can be bypassed (a script that pushes, a git alias…). The real protection of push is that it goes through the engine's deterministic action.
- **Prompt injection**: a ticket, web page or file may contain text that gives orders to the agent. Tasks created from external content (public ticket…) are marked "external content": their first launch asks for human approval, and no permission is relaxed automatically for them.
- A real sandbox (container, restricted system account) is an option **[Later]**.

## 6. Harness connectors

Principle: **no risk with the providers' terms of use**. HoneyPot drives the official CLIs, on which the user has logged in themselves with their subscription. HoneyPot never stores or handles credentials.

Internal model: HoneyPot speaks an internal format inspired by **ACP** (Agent Client Protocol: new session, send message, permission request, resume, MCP server injection). Each harness has a connector that translates.

| Harness | Connector | Mid-turn message | Permission request | Resume |
|---|---|---|---|---|
| **Claude Code** | **In-house connector** that drives the unmodified official `claude` binary (`-p --input-format stream-json --output-format stream-json`, `--permission-prompt-tool` pointing to the HoneyPot MCP, `--mcp-config`). **No third-party ACP adapter** (Anthropic's terms). | Yes | Yes | `--resume` |
| **Codex** | **ACP through `codex-acp`** in V1: first ACP connector, model for OpenCode and Pi. Fallback to `codex app-server` (bidirectional JSON-RPC) possible if ACP lacks a feature. | Yes | Yes | Yes (threads) |
| **Antigravity** (`agy`) | **ACP through `agy acp --process-per-session`**, run in the agent's session folder with a HoneyPot agent definition. | No: delivered at the end of the turn | Yes: a `PreToolUse` hook of the session folder makes it ask for every tool, whatever the user's settings are | `session/resume` |
| OpenCode (later) | native ACP or `opencode serve` | Yes | Yes | Yes |
| Pi (later) | `pi --mode rpc` or `pi-acp` | Yes | No (Pi does not ask) | Yes |

Gemini CLI is not targeted: it no longer serves consumer subscribers since June 2026 (replaced by Antigravity).

### Agent options per harness
An agent's YAML stays neutral; each connector translates what its harness can do and ignores the rest. `honeypot validate` emits a **warning** for each option ignored by the agent's harness.

| Option | Claude Code | Codex | Antigravity | OpenCode | Pi |
|---|---|---|---|---|---|
| `mcp_servers` | Yes (`--mcp-config`) | Yes (ACP `mcpServers`) | Yes (ACP `mcpServers`) | No (no connector; ACP allows it) | No (no connector; `mcp.json` only) |
| `skills` | Yes (copy + `--add-dir`) | No (only read in the repository and the home directory) | No | No (no connector) | No (no connector; `--skill` exists) |
| `tools.allow` | Yes (`--tools`) | No (no tool list) | Yes (`tools` of the agent definition) | No | No (no connector; `--tools` exists) |
| `tools.deny` | Yes (`--disallowedTools`) | Partly: `WebSearch`, `Bash`/`shell`, `view_image` (`-c` options) | Yes for built-in tools (removed from the definition), not for the tools of an MCP server | No | No (no connector; `--exclude-tools` exists) |
| `user_settings: false` | Yes (`--setting-sources project,local`) | No (moving `CODEX_HOME` would lose the login) | No | No | No |

The fake harness accepts everything (it records the session request for tests).

### Fake harness **[MVP]**
A `fake` harness that replays scripted or recorded conversations (messages, tool calls, permission requests, verdicts, quota errors, crashes).

Uses:
- test the engine (loops, sub-orchestrations, scheduler, resume) **without consuming quota** and without waiting for a real LLM;
- the project's automated tests: the agents that code HoneyPot have a reliable way to check their work;
- demos and screenshots.

Real sessions can be recorded from the event journal to become test scenarios: a **"Turn into a test"** button in a run's view (ideal to reproduce an engine bug).

**Chat mode**: any running agent (in a run or in a free chat) can be opened in chat view: follow its work live, answer it, give it an instruction mid-way.

- **Open**: in the cockpit, the "Conversations" section lists the run's agents (a green dot while the session runs). "Open the discussion" shows its conversation in a "Discussion · agent" tab: agent messages, actions (read, write, command, web, other tools), permission requests with "Allow" / "Deny" in place, errors. The message bar addresses this agent.
- **The conversation is read from the journal**: human messages, agent messages and tool calls, end of turns, errors. It stays readable after the agent ends, and you can still write to it (§8 "Thread of a task").
- **Mid-turn message**, depending on the harness:
  - Claude Code (JSON stream): the message is sent **right away**, the agent reads it during its turn;
  - ACP harnesses (Codex…): a turn receives nothing new; the message **waits for the end of the turn** then starts the next turn. The interface says so before sending and shows "waiting for end of turn" on the bubble until it is delivered.
- **Images**: paste a screenshot (clipboard) or choose files. png, jpeg, gif or webp; **at most 4 images per message, at most 5 MB per image**. They are kept in the data folder next to the journal, never in the root folder. A harness that cannot read images refuses the message (the interface warns before sending).
- **Limits**: an empty message is refused; refused messages are not journaled.

**To verify**: a secondary source says that using Claude in headless mode would draw on a separate monthly quota ("Agent SDK credit") since mid-2026. To verify **from milestone 1**: if true, the "I use my subscription" promise is weakened for Claude.

## 7. Orchestrations

YAML files.
- **[MVP]** **"Open in my editor"** button, automatic reload on save, clear validation errors in the app.
- **JSON schema** published with HoneyPot for the YAML files (agents, orchestrations, `project.yaml`): VS Code and other editors give autocompletion and flag errors, without coding anything in HoneyPot.
- **`honeypot validate`** command: checks the schema, the absence of recursion, valid `goto`s, and that each expected artifact is produced by an earlier step.
- **[Later]** Built-in YAML editing window, then a **graphical editor** (boxes and arrows) producing the same YAML.

"Mixed" model: the YAML fixes the big phases and the guardrails (which cannot be skipped); inside a supervised phase, a supervisor agent freely decides how to split the work.

### The 6 step types
1. **agent** — an agent does a piece of work and produces a result (e.g. `plan.md`).
2. **human_gate** — human approval: the run stops until approve / reject / comment. Attributes:
   - `kind`: `review` (review of a result → `To review` column) or `question` (decision → `Waiting for an answer` column, default value);
   - `on_reject`: `abort` by default, or `goto: <step_id>`. On refusal or comment with `goto`, the engine automatically generates a `human_feedback.md` artifact injected into the target step. A `goto` only targets a step of the same orchestration (no jump to the parent or to a child);
   - `rollback` (with `goto`): `false` by default → the target step restarts **from the current code**; `true` → the code first goes back to the checkpoint taken before the target step.
3. **supervised** — a supervisor agent launches the sub-agents of its choice (via MCP), within a fixed limit (e.g. max 4 agents, list of allowed agents). It can launch a sub-agent directly in a targeted repository (`repo` parameter of `spawn_agent`). The step ends when the supervisor calls `complete_step`.
4. **loop** — repeats a subset of steps until an exit condition.
5. **action** — step without LLM: `git_push`, `create_pr`, `run_command` (run the tests…), `run_checks` (run the `checks` declared in `project.yaml`, one at a time per repository, all executed even if one fails; optional `repo:` and `checks: [name, …]`, text report in `output:`), `notify`, `wait_ci` (wait for the CI result of a PR **[Later]**)… Git push thus stays a deterministic engine action while agents keep `git_push: deny`.
6. **orchestration** — runs another orchestration as a single step (reusable sub-orchestration, like a function).

### Step completion and failures **[MVP]**
- **Normal end**:
  - `agent` step → the agent finishes its turn **and** all artifacts declared in `output` exist;
  - `supervised` step → the supervisor calls the MCP tool `complete_step`. The engine refuses while a sub-agent is still running. More generally, a step is finished when the whole branch of its agent is;
  - `action` step → the command ends without error.
- **Writing an artifact**: the agent calls the MCP tool `write_artifact` (name + content, or path of a file). The engine stores the file in the run's folder and checks its schema if it has one.
- **Failure**: the step fails if the agent crashes, stops without producing a declared artifact, produces an invalid artifact, or if an action fails (e.g. `create_pr`).
- **`on_error` attribute** on each step:
  - `ask_human` (default) → the task goes to `Waiting for an answer`, with "Retry", "Skip the step" or "Abandon";
  - `retry: N` → restarts the step from its checkpoint, at most N times, then `ask_human`;
  - `goto: <step_id>`.

### Artifacts **[MVP]**
The result of a step is one or more **artifacts**: named files (e.g. `plan.md`, `review.findings.json`, `diff.patch`), stored in a folder specific to the run (in the application's data folder), and visible in the interface.
- A step declares its produced (`output`) and expected (`input`) artifacts.
- The next step receives the **path** of the artifacts, not their content (no prompt size limit, the agent reads what it needs).
- An artifact can be structured (JSON with schema), e.g. review verdicts and lists of points.
- Artifacts are part of the input/output contract of sub-orchestrations.
- A Markdown artifact is also **published as a document of the task** (§8), without the agent doing anything.
- **Virtual artifacts provided by the engine**: `task.md` (the task statement), `execution.diff` (current diff computed on the fly from the run's first git checkpoint), and `human_feedback.md` (latest human feedback on a `human_gate`). Usable directly in `input` or `show`.

### Run report **[MVP]**
Before each `review` `human_gate` and at the end of the run (successful or not), a small `reporter` agent (light model, can be disabled) produces the **`summary.md`** artifact: what was done, the choices made, the points to check, and the status of each of the task's success criteria.
- It is shown above the diff during human review.
- `create_pr` uses it for the PR description.
- It is the main view on mobile, where a big diff is unreadable.

### Sub-orchestrations
The engine is **recursive from V1**: an orchestration can call another.

Rules:
1. **Input / output contract**: an orchestration declares what it expects (`inputs`) and what it returns (`outputs`). Only this contract passes between parent and child.
2. **No recursion**: at load time, HoneyPot refuses an orchestration that calls itself (directly or through a detour). Maximum depth configurable (3 by default).
3. **Same run context**: the child shares the parent's workspace (worktree or current branch, ticked repositories) and the documents and notes of the task.
4. **Human approvals**: a `human_gate` step of the child arrives in the inbox like the others. The kanban shows **a single task**; the detail of the levels is visible by opening the run.
5. **Overrides**: the parent can override the harness, model and permission policy of the child's agents, by agent name. Priority order (same as §5): `agent` < `project rules` < `child orchestration` < `parent orchestration`.
6. **Cumulative limits**: the child's agent limits (`max_agents`) and turn limits (`max_iterations`) apply within its own scope; token consumption bubbles up into the parent run's.

```yaml
# orchestrations/adversarial-review.yaml
name: adversarial-review
inputs: [plan]
outputs: [verdict, findings]
steps:
  - id: review-loop
    type: loop
    max_iterations: 3
    exit: any
    until:
      - verdict: { from: reviewer, equals: approved }
    steps:
      - id: reviewer
        type: agent
        agent: reviewer
        input: [plan, execution.diff]
        output: findings
      - id: fix
        type: supervised
        supervisor: supervisor
        allowed_agents: [dev]
        input: findings
```

### `watch-ci` orchestration **[Later]**
No special mechanism: it is a reusable orchestration made of the existing building blocks.

```yaml
# orchestrations/watch-ci.yaml
name: watch-ci
inputs: [pr]
outputs: [ci_status]
steps:
  - id: ci-loop
    type: loop
    max_iterations: 3
    exit: any
    until:
      - artifact: { name: ci_logs, field: status, equals: success }
    steps:
      - id: ci-wait
        type: action
        action: wait_ci          # waits for the CI to finish, produces ci_logs (status + logs)
        output: ci_logs
      - id: ci-fix
        type: agent
        agent: dev
        input: ci_logs           # fixes what broke
      - id: push
        type: action
        action: git_push         # deterministic push by the engine
```

The task only moves to `Done` when the CI is green (if the parent orchestration uses `watch-ci`).

### Loop exit conditions
- **verdict**: an agent calls the MCP tool `submit_verdict` (`approved` / `changes_requested` + list of points);
- **command**: a command succeeds (exit code 0), e.g. `npm test`;
- **artifact**: a field of a structured artifact has a given value, e.g. `artifact: { name: ci_logs, field: status, equals: success }` (`verdict` is a shortcut for this case);
- **human**: the human says "that's enough";
- **max_iterations**: **mandatory**.

The YAML says whether we exit as soon as one condition is met (`any`) or when all are (`all`). The `until` conditions are **evaluated after each step** of the loop: as soon as an exit condition is satisfied (e.g. `reviewer` returns `approved` or `wait_ci` returns `success`), the loop ends immediately without running the remaining steps of the turn. If `max_iterations` is reached, the task goes to "Waiting for an answer", with three answers: **"One more turn"**, **"Accept as is"** (we move on to the next step), **"Abandon"**.

### Example

```yaml
# orchestrations/feature-standard.yaml
name: feature-standard
steps:
  - id: spec
    type: agent
    agent: analyst
    override: { harness: codex, model: gpt-5 }
    output: plan.md
  - id: plan-approval
    type: human_gate
    kind: review
    show: plan.md
    on_reject: { goto: spec }
  - id: implementation
    type: supervised
    supervisor: supervisor
    allowed_agents: [dev]
    max_agents: 4
    input: plan.md
  - id: review
    type: orchestration
    use: adversarial-review         # reusable sub-orchestration
    inputs: { plan: plan.md }
    override:
      reviewer: { model: opus }
  - id: human-review
    type: human_gate
    kind: review
    show: [summary.md, execution.diff]
    on_reject: { goto: implementation }   # rollback: false by default → we restart from the current code
  - id: push
    type: action
    action: git_push
  - id: pr
    type: action
    action: create_pr
```

## 8. Tasks, runs and kanban

- **Tasks** live in HoneyPot. A task is linked to **zero, one or several projects** (the first is the main one, which gives the orchestrations and agents). A run can work on the repositories of all the linked projects.
- **Groups of projects**: the projects are arranged in a tree of groups. The tree is kept in the global journal, not in the root folder. A task can be linked to a **group** instead of a project, or to both: it covers every project inside the group and its sub-groups, also those that join later. A run keeps the projects it was launched with. A task that covers no project (an empty group) cannot be launched. Undoing a group moves its content up one level; the tasks linked to it stay linked to the projects they covered.
- **A folder dropped on the app** is proposed as a project: HoneyPot asks for its name and its group, then creates the project with this folder as its only repository. The folder is neither moved nor copied.
- Creation:
  - by hand;
  - **from a GitHub or Azure DevOps ticket**: **[MVP]** you paste the link, the task keeps it (title and description copied by hand); **[Later]** automatic import of the ticket content;
  - **from a chat** (see §9).
  - Agents can **propose** tasks (via MCP); they arrive in the inbox.
  - Automatic triggering from tickets (e.g. `honeypot` label): later, with human approval before start.
- **Content of a task**: title, description, **success criteria** (list copied into `task.md`; the reviewer gives its verdict criterion by criterion), **attachments** (screenshots, files) passed to the agents as artifacts. The description is a **Markdown** document: images pasted into it (UI review feedback with screenshots) are saved as attachments of the task, in the data folder and never in the journal, and referenced as `attachments/<file>`. When a run is launched, then before each agent step, HoneyPot copies them into the `attachments/` folder next to `task.md` (relative links work) and adds a line to `task.md` so the agent goes to open the files that matter. Any file can be attached, not only images (a spec in Markdown, a PDF, a spreadsheet…).
- **Dependencies**: a task can wait for another to finish ("B waits for A"). It stays in `To do` with a "blocked" badge and cannot be launched before.
- **Scheduled launch**: "launch at such time" or "launch when the quota of such harness comes back" (e.g. at night). The global scheduler already knows the quotas.
- **Launching a run**: choose the orchestration, the mode (**worktree** or **current branch**), and tick the **repositories involved** (all ticked by default). In worktree mode: one worktree per ticked repository, one PR per modified repository.
- **Current branch**: no lock imposed on files. Agents coordinate themselves through MCP (messages, "I'm taking this file" announcements).
  - **[MVP]** Guard: only one **build / test** command at a time per repository (otherwise an agent sees tests fail because of another's half-done work and goes off to fix a false problem). The concerned commands are declared in `project.yaml` and run through the dedicated MCP tool `run_check`, which goes through the scheduler's lock (works on all harnesses, including Antigravity, regardless of permission rules).
  - **[Later]** "One writer at a time" option, if free coordination goes badly in practice.
  - **Known limit**: several runs modify the same files. A run's diff (`execution.diff`) therefore also contains the work of the other runs and of the developer. For a clean review, use worktree mode.

### Git checkpoints **[MVP]**
Before each step that may write, HoneyPot snapshots the code state of each concerned repository — tracked files **and** new untracked files, except files ignored by `.gitignore` — (commit on a **hidden git reference**, e.g. `refs/honeypot/<run>/<step>`, via a temporary `GIT_INDEX_FILE` + `write-tree` / `commit-tree` / `update-ref`, which touches neither `HEAD`, nor the current index, nor the history).
- **"Undo this step"** / **"Go back before step X"** button in a run's view.
- **Rollback safety**: before restoring a checkpoint, HoneyPot takes an automatic safety snapshot (making it possible to undo the undo). It **blocks** the rollback if other runs are running on the same current branch, because the rollback would also erase their work; the user can force it after explicit confirmation.
- Essential in current-branch mode; also useful in worktree mode.
- Hidden references are cleaned up when the task is finished (after a configurable delay).
- **Kanban columns** (derived from the current run):
  `To do` → `In progress` → `Waiting for an answer` → `To review` → `Done`, plus `Failed`, `Cancelled`, `Paused (quota)`, `Interrupted`.
- **Mapping**: `human_gate` of type `review` → `To review`; `human_gate` of type `question`, `ask_human`, permission request, loop at maximum, step failure → `Waiting for an answer`.
- **Drag-and-drop**: columns are computed from the state of the runs, so a card cannot be moved freely. Drag-and-drop is used to **sort priorities** within `To do`, and to **launch** a task (dragging to `In progress` opens the launch window).
- **Global** kanban (all projects) or **per project**.
- Each task keeps the history of its runs.

### Runs started by agents **[V1]**
Problem: a task often needs a second piece of work done with a full recipe (a plan, a review, checks), sometimes in another project (the `api` project and `site-web`, which consumes it). Rule: **the human follows a task, never agents**. So this work stays **inside the task**: there are no child tasks.

- A **supervisor** starts a recipe inside its task with the MCP tool `start_run` (§10). The run is one more **member of its team**: it sleeps while the run works, is woken up with its result, and stops it with the same tools (`wait_agent`, `read_result`, `stop_agent`, `send_message`). Other agents cannot: the agents of a recipe keep their own permissions, a right too wide to hand to any agent.
- **What the run gets**: the prompt of the supervisor as its statement, the whole task quoted as context, copies of the artifacts named in `inputs`, and **its own worktree**, starting from the last commits of the supervisor. Work that is not committed would be missing: the call is refused while there is some.
- **What comes back**: the state, `summary.md`, the folder of its artifacts and the name of its branch. The supervisor merges the branch.
- **Project**: the one of the caller by default. Another one must be **linked to the task** by the human; else the call is refused and the agent is told to ask.
- **Recipe**: `orchestration`, else `default_orchestration` of the project.
- **Key**: `key` is mandatory and unique in the calling run. The same key gives back the run when it works or succeeded, resumes it when it was interrupted, and starts a new one after a failure or a cancellation.
- **Limits**: 2 levels of runs below the one the human started, 10 runs in all.
- **Decisions** (question, permission, review, failure) of such a run go to the inbox of the human under the same task, with the title of the run and the agent that started it. A task whose main run works while a run below waits for the human is shown as waiting.
- **Stopping**: cancelling a run cancels those its agents started. Closing or deleting the task covers them too.
- **Going back** before a step ends the agents of the steps undone, and the runs they started.
- **Restart**: every run is `interrupted`. When the human resumes the main one, its supervisor is told the list of the runs it had started, with their keys and states; calling `start_run` with the same key goes on with them.
- **Journal**: the link is written only once, in the task's journal (`origin` of `execution_created`: run, agent, key, title and prompt).

### Documents, items and notes **[V1]**
Problem: an audit written in the middle of a conversation is lost, and nobody can tell whether each of its points was handled. Rule: **what matters is in a document of the task**, not in a chat.

- **Document**: Markdown, with a kind (`audit`, `plan`, `report`, `other`), a title and a summary of one or two sentences. Each change is a **version**; earlier ones are kept. `documents/<name>.md` in the folder of the task is the latest one: the human may edit it with any editor, HoneyPot sees it and makes it a version of the human.
- **Items**: a document may track points (`F1`, `F2`…): `todo → doing → done → verified`, or `dropped`. `done` needs a note (a short proof), `dropped` needs a reason. An item a new version leaves out stays.
- **Verified by someone else**: the human, or an agent that neither did the work nor was in charge of it. Whoever checks may send the item back to `todo`, with a reason.
- **Assignment**: `spawn_agent(items: [...])`. While the agent in charge works, only it and the agents above it change its items; once it is over, any agent of the task may.
- **Rewriting a text**: refused to other agents while its author works, except those above it. A text of the human is only replaced by an agent that says it read it (`based_on`).
- **Notes**: short signed entries by topic, only added to. Those of the task go with it; those of the project last.
- **Progress of an agent**: its current step and their number, from the to-do list of its harness, else from `report_progress`. A report does not replace a to-do list that has work left. An agent may report its steps with a short name that says what it works on ("Review screen"): the screens show that name instead of `dev-1`. A name given by its parent wins, and a name does not change. Once the agent has finished, its last step is no longer shown: it may be out of date. An agent is never asked for its progress: what it does is read from its events (next point). A step announced 10 minutes ago or more says its age. The progress of an agent is never added up into the progress of the task, which comes from the items of the `plan` documents, else from the steps of the recipe. One exception: a run of a single agent has no recipe, so while that agent is the only one of the task, its steps are the progress of the task.
- **What an agent does**: computed from the journal, without its help and without an LLM. For each agent: the tools that run and since when, the files changed, its last `run_check`, its last sign of life, and what it waits for when this is known (the human, a permission, other agents, a message, a sign-in, a slot, a quota, a pause). A change counts only once its result confirms it. A shell command is shown as a command: HoneyPot never guesses that it is a test. When nothing is visible, or when the harness does not say when an action ends, the screen says so. The last 10 files are kept.
- **No forgotten work**: every agent gets the rules and the list of documents in its first prompt. If its turn ends with an item still `doing`, an expected artifact missing or a step not completed, it is reminded **once**.
- **Comments of the human** on an item go to the agent in charge, else to the nearest agent above it that still works; else they stay in the item.

### Thread of a task **[V1]**

The human follows a task in one conversation, over all its runs. It keeps what a person reads or
writes: their messages and the answers, the last word of the agents in charge, questions,
documents, task proposals, and the start and end of the runs. Tool calls and what agents say while
they work stay in the transcript of each agent.

A message goes to the agent it names, else to the agent in charge: the root agent of the latest
run of the human that still works. When that agent waits on its own question, the message is the
answer. Rules decide this, never a model. A question keeps its answer, who gave it, and the source
when it was not the human.

**Writing to an agent that has finished**: it takes its conversation up again, in the same folder,
with the same rights, and answers; it may work again if the message asks for it.
- Neither the state of the agent, nor that of its step and of its run changes: a finished run stays
  finished, and its next steps are not run again.
- When nobody works, a message to the task goes to the agent in charge of the latest run.
- When its harness lost the conversation, a new session starts with what the agent had been asked
  and its last message.
- When its run was interrupted by a stop of the service, the message resumes the run.
- Refused when the task is closed (`task_closed`) or when the folder is gone (`workspace_gone`). A
  task cannot be closed while an agent answers (`agent_talking`).

### Closing a task **[MVP]**
- **"Close the task"** button (and `honeypot task close <id>`), possible only when no run is in progress (all finished, failed, cancelled or interrupted). The closing is journaled (`TaskClosed`); **"Reopen"** (`TaskReopened`, `honeypot task reopen <id>`) undoes it.
- **"Approve and close"**, next to "Review" on a task whose last review waits: approves without opening the review, waits for the end of the run, then closes, after the same confirmation. When steps are left after the review (push, PR…), the button is **"Approve"**: the run goes on and the task stays open.
- A closed task **leaves the kanban** and moves to a folded **"Closed"** group, last on the Board and in the task list. There it is reopened, or deleted for good. Its history, artifacts and journals are kept.
- Its changes can no longer be compared, since the checkpoints are gone: the service answers `diff_gone` and the Diff tab says so.
- Closing **frees the resources** of each run, on a best-effort basis (a failure is reported without blocking the rest): worktrees (then `git worktree prune`), hidden references `refs/honeypot/<run>/…`, session folders, and branch `hp/<task>/<run>` **only if it is merged** into the base branch. An unmerged branch, or a worktree with uncommitted changes, is **kept**: work is never destroyed.
- HoneyPot shows a **report**: what was freed, what was kept and why. Closing again retries the release. Reopening does not recreate the worktrees.

### Deleting a task **[MVP]**
- "Closed" keeps the history. **"Delete"** removes everything: runs, worktrees, branches `hp/<task>/…`, hidden references, files and the task folder.
- HoneyPot first shows **what would be lost**: runs still going, uncommitted files, commits merged nowhere. If something would be lost, the human confirms. The confirmation is only valid for what was shown: new work since then asks again.
- **Never touched**: branches already pushed and pull requests. What could not be removed is reported.
- A deletion cut off by a crash resumes at the next start.

### Reviewing the result
- **[MVP]** In HoneyPot: **`summary.md`** report above a **read-only diff view** (`execution.diff`), **global comment** field, **"Open in IDE / terminal"** button (on the right worktree or branch), and **"send back to the agents"** button that restarts the target step (via `on_reject` + `human_feedback.md`). The PR is only created at the end, when the human is satisfied.
- **[Later]** Inline comments on lines in the diff view, and automatic detection of changes made by hand in the IDE before resuming.

## 9. Free chat

- Open a chat in a project by choosing **harness + model** (the list of §4, "Models and effort"; fixed at creation: a conversation does not transfer from one harness to another).
- A chat always belongs to a project: its **home folder is the project's** (`AGENTS.md` prompt, skills).
- **Exception to the session-directory rule**: the chat agent **starts directly in the home folder**. It has access to the project's repositories (additional directories) and works on the **current branch**.
- As for direct launch inside a repository, the harness-specific config (prompt, skills, MCP, permissions) goes through CLI options: HoneyPot writes no generated file (`CLAUDE.md`, `.claude/skills`…) in the home folder.
- What the chat agent may modify in the home folder (e.g. `AGENTS.md`, the project's orchestrations) follows the permission policy of the `chat` agent.
- Uses a default `chat` agent (permission policy editable).
- Visible and usable **from the mobile webapp too**.
- **"Create a task"**: the chat agent drafts the task (title, description, success criteria); the human reviews, corrects, saves. The task keeps a link to the originating chat.

Implementation notes:
- The chat is declared in the project's journal (harness, model, agent, title); its conversation has its own journal in the data folder (`chats/<id>/events.jsonl`), images next to it.
- Without a `chat` agent in the root folder, the harness must be chosen at creation (`harness_required`); the desktop app then takes Claude.
- Without a title, the chat takes the first line of its first message.
- The session starts at the first message and stays open between messages until it is stopped; the next message restarts it (with the harness's session id when it allows).
- The chat's permission requests are answered in the chat, not in the inbox.
- Desktop app: at creation, choice of the agent (default `chat`), harness and model; stop button and chat state (working, waiting, stopped); image thumbnails (click to enlarge); "Create a task" opens the new-task dialog pre-filled from the conversation (title = first line of the first message, description = your messages + the agent's last answer); the human reviews and saves.
- **Commands of HoneyPot**: in every message box, `/` lists first the commands HoneyPot does itself, then those of the harness. `/model` and `/effort` list the values of the harness and change the conversation from its next turn; `/clear` (free chats only) opens a new chat with the same agent, harness and settings, and keeps the old one. They replace the commands of the harness with the same names and never reach the agent as a message; where one does nothing, it is not listed, and writing it says why.
- Not done yet: the drafting of the task by the agent itself (MCP tools), the link from the task to its originating chat (the task journal has no such field), the files modified by the chat (the engine does not track them); the chat takes no slot in the scheduler and its MCP tools (outside permissions) are not plugged in.

## 10. Internal MCP server

Always plugged into every agent launched by HoneyPot. **Per-session authentication**: each agent receives a unique session token (header / env variable) letting the MCP server identify the run, the step and the caller's role (e.g. reserve `complete_step` for supervisors, make the caller the parent of the agents it creates, sign what it publishes). Planned tools:

| Tool | Role |
|---|---|
| `ask_human` | Ask the human a question (→ inbox, notification). |
| `request_permission` | Target of `--permission-prompt-tool` for Claude, and equivalents. |
| `run_check` | Runs a build/test command declared in `project.yaml` behind the scheduler's lock (guard on the current branch). |
| `publish_document` | Publishes an audit, a plan or a report in the task (§8, "Documents"). Parameters: `name`, `kind`, `title`, `summary`, `path` (preferred: a file in the agent's own folders) or `content`, `items`, `based_on`. |
| `read_document` | Without `name`: the list. With `section` or `item`: only that part. |
| `update_item` | `item` (`audit#F1`), `status`, `note`. |
| `write_note` / `read_notes` | Notes by topic, of the **task** or of the **project** (durable). |
| `report_progress` | A new stage or a new plan of the agent: `current`, `step`, `total`, `name`. Not needed for each action, nor when its harness gives its to-do list. |
| `send_message` / `read_messages` | Messages between agents of the same run, or to a run of the same task. By default it is news: the reader gets it when it next stops, and it holds nobody back. With `needs_reply` it is a request: it wakes its reader up, which does not finish before it has received it. The answer names the request in `reply_to` and arrives by itself while the author still works; no need to poll. With `wait_seconds` (120 at most) the call waits for the answer, its slot free meanwhile; it is refused when the two agents would wait for each other. `wait_agent` ends early when an agent asks something of the caller. A request that never reached its reader is told to its author. Address an agent by its id; a name works when only one live agent has it. |
| `list_agents` | See the other agents of the run and what they are doing. |
| `claim_file` / `release_file` | "I'm working on this file" announcements (indicative, not a lock). |
| `spawn_agent` / `wait_agent` | For **every agent**. The new agent is a child of the caller. A supervisor picks from the agents allowed by its step; any other agent picks from the project's agents, and its child never has more rights than itself. `items` puts the new agent in charge of items of a document. Limits: 3 levels below the step's agent, 40 agents created per run, `max_agents` at once. Optional `key` (a second call with the same key returns the existing agent) `repo` (default: the caller's) and `worktree`: `same` (default, the caller's), `new` (its own copy and branch, from the caller's last commit) or the name of an existing one. `new` is refused while the caller has uncommitted changes. The caller may end its turn instead of calling `wait_agent`: it sleeps without a slot and is woken up with the results. During `wait_agent` it also gives up its slot. **A failure does not wait**: when an agent it created fails, a sleeping caller is woken up at once and a `wait_agent` on another agent returns early (`running`, with `failed_meanwhile`). The other agents go on; the caller decides. `optional: true` says that the caller can finish without the new agent: its failure is then told with the other results. |
| `read_result` / `stop_agent` | On the caller's own descendants only: status and full report of an agent; stop an agent and everything below it. |
| `complete_step` | Reserved for supervisors: declares the `supervised` step finished (refused while a sub-agent is running). |
| `write_artifact` | Writes an artifact of the step (name + content or path), checked against its schema. |
| `submit_verdict` | Structured verdict of a reviewer (loop exit condition), success criterion by criterion. |
| `propose_task` | Propose a new task (→ inbox). |
| `create_worktree` | For **every agent**: a named copy of the code, one git worktree per repository, on its own branch. Parameters: `name`, `repos` (default: all), `base` (default: the caller's last commit). An existing name is returned as it is. Limit: 20 per run. They are freed or deleted with the task, like the run's own worktrees. |
| `integrate_worktree` | For **every agent**: merges a named worktree into the caller's files, once the agents working in it have finished, then removes its folder. Refused while the caller has uncommitted changes. On a conflict nothing changes in that repository and the files to resolve are listed. |
| `start_run` | Reserved for supervisors: starts a recipe inside the task (§8, "Runs started by agents"). Parameters: `key` (mandatory), `prompt`, `title`, `orchestration` (default: the project's), `project` (default: the caller's; must be linked to the task), `repos` (default: the caller's), `inputs` (artifacts to copy). Returns `run_id`, `orchestration`, `branch` and `existing`. The run is a member of the caller's team: it sleeps, waits for it, reads its result and stops it like an agent. |
| `propose_memory` | **[Later]** Propose a memory fact (→ inbox). |
| `search_memory` | **[Later]** Search the project's memory. |

## 11. Project memory

- **Project notes** = free draft. **Memory** = facts **validated by the human**.
- Agents **propose** a fact (`propose_memory`); the human approves, replaces or refuses in the inbox. The validation screen shows nearby facts (full-text search + simple similarity) and offers: add, replace, ignore.
- Simple V1, with no external library:
  - one markdown file per fact in `memory/` (readable, hand-editable, versionable);
  - metadata: id, scope (paths concerned), originating agent and session, validation date, `replaced_by` link (we do not delete, we mark as replaced);
  - all validated facts are injected at the start of each agent, within a size limit;
  - `search_memory` does a simple search in the text of the files (enough for a few dozen facts). Full-text index (e.g. `tantivy` or SQLite FTS5) **[Later]** if needed.
- Later, optionally: semantic search (local embeddings, e.g. `fastembed`). The existing Rust "agent memory" crates (`rustmem`, `memrust`, `meme`, `memvid-core`) are young: to re-evaluate.
- **To refine.**

## 12. Mobile webapp **[V1.2]** and security

- **Local API**: mandatory authentication even on `localhost` (local token stored in `%LOCALAPPDATA%`, or named pipe / Unix socket for the desktop app) and strict checking of the `Origin` header on WebSockets (protection against CSRF and DNS rebinding from the browser).
- **Mobile webapp**: follow tasks, answer questions and approvals, use chats, from the phone, **on the local network**.
- **Disabled by default.**
- **QR code pairing**: the desktop app shows a QR code, the phone scans it and receives an access token. Devices revocable at any time. On the LAN, plain HTTP exposes the token on the Wi-Fi: plan an explicit warning in the UI (and self-signed local TLS or Tailscale **[Later]**).
- Later, optionally: access outside the local network via Tailscale.

## 13. Notifications

Via **ntfy** **[V1.2]**, with the mobile: agent question, approval awaited, run finished / failed, quota exhausted. In V1, the desktop app also shows a **system notification** (Windows toast; macOS and Linux through the same library) for each new inbox item (permission, approval, agent question) and when a run finishes or fails, according to the `notify_waiting` and `notify_finished` settings; the inbox remains the source of truth. Native web push possibly later (requires HTTPS, constraining on iPhone).

## 14. Quotas, consumption and robustness

- Display of consumption (tokens) per run and per agent.
- **Subscription quota exhausted**: if the agent has a `fallback`, switch to that agent, which **restarts the step** from its checkpoint (a conversation does not pass from one harness to another), with the documents and notes of the task; otherwise the run goes to `Paused (quota)` and resumes automatically when the quota comes back. Detection strategy for the return: read the reset time if the harness gives it in the error, otherwise periodic polling with exponential backoff + manual **"Retry now"** button.
- **Service crash / PC restart**: runs go to `Interrupted`, with a **Resume** button (uses the harnesses' session resume and the event journal). No automatic resume, with one exception: when the latest run of an open task was only waiting for the human at a top-level `human_gate`, the service asks again at start (no agent starts). The interrupted step **goes on in place**: its agents come back with the same ids and files, those that worked resume their session, those that slept keep sleeping, finished results are kept. When the session of the step's first agent is unknown, the step restarts from its checkpoint.
- **Zero orphan processes**: each agent process tree (CLI + build/test subprocesses) is attached to a **Windows Job Object** (`JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`) on Windows and to a process group (`setpgid`) on Unix, to guarantee that no zombie agent keeps modifying files or consuming quota if the service crashes.

### Statistics **[Later]**
Computed from the event journal, per orchestration, per agent and per model:
- run success rate;
- tokens consumed, duration;
- number of loop turns (review, CI);
- number of human corrections (plan rejections, review comments).

Goal: objectively compare variants (e.g. "Codex for the spec + Claude for dev" vs the reverse).

## 15. Scope

### V1 (MVP)
- Harnesses: **Claude Code** (in-house connector) and **Codex** (through ACP: first ACP connector), plus the test **fake harness**.
- Central service + file storage (versioned JSONL + snapshots, no database) + configurable root folder + isolated session directories + **direct launch inside a repository** (`workdir`, `spawn_agent` with `repo`) + worktree `setup` command.
- **Event journal** as the core of the system (durable `fsync` events + ephemeral streaming deltas), **config frozen at launch**; two-level **scheduler** (global + per project), deadlock-free (a waiting agent gives up its slot), limits per harness / account.
- **Artifacts** between steps (`write_artifact`, virtual artifacts `task.md`, `execution.diff`, `human_feedback.md`) and **`summary.md` report**; **step completion** (`complete_step`) and **failure handling** (`on_error`); **git checkpoints** (untracked files included, safety snapshot, rollback blocked if another run is running on the branch); build/test guard via MCP `run_check`.
- **Permissions that learn** (simple version: once / project / agent), "external content" marking.
- Agents and orchestrations in YAML: **JSON schema** + `honeypot validate`, "Open in my editor" + reload; the 6 step types, including sub-orchestrations, `human_gate` with `kind` / `on_reject` / `rollback`, loop conditions (including `artifact`), and `action: git_push`.
- Tasks: success criteria, attachments, **dependencies**, **scheduled launch**, link to a hand-pasted ticket.
- Quotas: `Paused (quota)`, return detection, replacement (`fallback`) that restarts the step.
- GPUI desktop app: kanban (global / per project; drag-and-drop to prioritize and launch), an agent's chat view (live log), inbox, `summary.md` + **read-only diff view** + global comment + "Open in IDE / terminal", free chat + "create a task", "Turn into a test" button.
- Session-authenticated internal MCP: documents, notes, messages between agents, `ask_human`, permissions, `run_check`, `spawn_agent`, `complete_step`, `write_artifact`, `submit_verdict`, `propose_task`.
- Worktree or current branch at launch; choice of repositories.

### V1.1
- **Antigravity** through `agy acp`.

### V1.2
- **Mobile webapp**: see tasks and their `summary.md`, answer questions and approvals, chats. QR code pairing + local API authentication + HTTP-on-LAN warning.
- **ntfy notifications**.

### Later (Next steps)
- **Validated memory** (§11).
- **Built-in YAML editing window**.
- Optional **sandbox** for agents (container, restricted system account).
- **Richer diff view**: inline comments on lines, and automatic detection of changes made by hand in the IDE before resuming a `human_gate`.
- **Parallel "A/B" runs** on the same task: launch 2 orchestrations or 2 harnesses in parallel in 2 worktrees, compare their diffs side by side and keep only the best PR.
- **Budget guard / per-step "circuit breaker"**: wall-clock timeout and/or cap on turns/tokens that puts the run in `Waiting for an answer` rather than letting an agent go in circles and drain a subscription.
- **"Dry-run" preview before launch**: visualize the resolved graph (sub-orchestrations expanded, effective harnesses/models after overrides, targeted repositories, alert if a harness is paused on quota).
- **`honeypot doctor` command / screen**: one-click diagnosis of the installed CLIs (`claude`, `codex`, `agy`), supported versions, login state, `git`, and `ntfy`.
- **Task presets / templates**: quick buttons ("Bugfix", "Feature", "Exploration") tied to a default orchestration and mode (worktree / current branch).
- Automatic import of the content of a GitHub / Azure DevOps ticket (title, description, comments).
- OpenCode, Pi and other harnesses.
- Graphical orchestration editor.
- Automatic triggering from tickets.
- Remote access via Tailscale, self-signed local TLS, web push.
- `wait_ci` action and `watch-ci` orchestration.
- Statistics per orchestration / agent / model.
- "One writer" option on the current branch.
- **Concierge** (§17): daily digest, "stuck task" alerts, notes on inbox decisions, task drafting.
- **Shared orchestration gallery**: a public GitHub repository of ready-to-use agents and orchestrations ("standard feature", "bugfix with reproduction first", "adversarial review", "watch-ci"…), importable from the app.

### Milestones (each milestone is usable on its own)
The desktop interface stays GPUI; the web page is only for the phone.
1. **Throwaway GPUI prototype** on Windows (live agent log + read-only diff view + simple kanban + Go/No-Go criteria §3) → validates the framework. **In parallel**: check whether `claude -p` draws on a separate quota (one hour of testing).
2. **Engine without interface**: versioned event journal, frozen config, fake harness, YAML orchestrations (6 step types, `on_reject` + `rollback`, `on_error`, `complete_step`, `until` evaluation after each step), artifacts, JSON schema + `honeypot validate`, scheduler (global + per-project limit, deadlock-free). Fully tested with the fake harness, driven by a small interactive CLI (which lets you answer `human_gate` and `ask_human` in the terminal).
3. **First real harness**: Claude Code connector + authenticated internal MCP (`ask_human`, permissions, `run_check`, documents, notes, messages, `submit_verdict`, `spawn_agent`) + isolated session directories **and** direct launch inside a repository (compare the quality of both) + git checkpoints + Windows Job Objects + `summary.md` report. → The engine becomes **usable for dogfooding** from this milestone through the CLI.
4. **GPUI desktop app**: kanban, inbox, `summary.md` + read-only diff view (+ "Open in IDE"), an agent's chat view, free chat, "Open in my editor" for the YAML files. → HoneyPot becomes usable daily in the GUI (and can be used to build itself).
5. **Codex via ACP**, per harness/account limits in the global scheduler, quota handling (pause / return detection / replacement), scheduled launch. → **End of V1.**
6. **Antigravity** → done, through `agy acp`.
7. **Mobile**: light web page, QR code pairing, API/LAN security, ntfy notifications → V1.2.

### First concrete step
Milestone 1: throwaway GPUI prototype on Windows, to validate the framework choice before the rest.

## 16. Open points and risks

- **GPUI**: API instability, thin docs, code generation by agents for the wrong version. Decision to confirm after the prototype.
- **MVP size**: reduced (V1 = milestones 1 to 5: Claude + Codex, without Antigravity or mobile); milestones exist to get a usable tool early (milestone 3 in CLI, milestone 4 in GUI).
- **Isolated session directory**: harnesses are optimized to start in the repository. Measure at milestone 3 whether agents are worse from a session directory; direct launch inside a repository (`workdir`, `repo`) is the way out.
- **Current branch**: a run's diff mixes the work of other runs; accepted limit, worktree mode is the answer.
- **Prompt injection** via tickets and external content: permissions are not a sandbox (see §5).
- **RAM**: unmeasured orders of magnitude — Tauri ~70–250 MB, light GPUI app ~50–100 MB (estimated), each agent process ~150–400 MB. To measure during the prototype.
- **Antigravity**: a hook that fails lets the tool run (`agy` 1.6.2). HoneyPot's hook only prints a file; check it again at each `agy` version.
- **Claude**: check the possible separate quota for headless use, **from milestone 1**.
- **Coordination on the current branch** without a lock: to observe in practice; add a "one writer" mode if agents step on each other.
- **Memory**: exact file format and injection rules to refine.
- **Translation of skills/prompts** per harness: check the locations expected by Antigravity.
- **Concierge**: a small model can be confidently wrong. Measure the human / suggestion agreement rate before opening the `act` mode (§17).

## 17. Concierge

### One concierge per task
A task with several agents has its own concierge. It uses the definition `agents/concierge.yaml`, wakes for a few seconds, and remembers through a notebook in the task folder (`concierge.md`). It **sorts**, it does not work:

| Event | What it does |
|---|---|
| The human writes to the task, not to a named agent | Answers from the state of the task, or hands the message to the agent it concerns. Each message has its own outcome: one it does nothing with, or whose delivery failed, goes to the agent in charge, even when it handled the others. |
| An agent asks the human a question (`ask_human`) | Answers **only with a source**, or leaves the question to the human. |
| A blocking rule triggers | Explains the blockage in the thread of the task. |

- **Source.** The description or success criteria, a document of the task, or something the human wrote. The concierge gives the passage word for word; the **service** checks that it exists, and refuses the answer otherwise. The thread shows the answer, its author and the passage.
- **The human is never blocked.** The question is visible at once, marked as being read by the concierge, and the human can answer it first. It is fully theirs after 2 minutes, or as soon as the concierge fails or passes.
- **It does not read conversations.** It gets a state computed by the service, with what was seen of each agent (running actions, wait, last check, last sign), and may read documents and results of agents. A stuck agent is the exception: the service adds a short excerpt of its log.
- **Never**: permissions, reviews, merges, deletions, new agents or runs. It is off on a task marked "external content".
- **Cost guards**: events grouped over 30 s (a human message and a question wake it at once), one wake-up at a time per task, 3 minutes and 10 messages per wake-up, `max_task_wakeups_per_day` for all tasks (200 by default, 0 = off).
- **Optional.** Without the definition, with the setting at 0, or on a task with one agent, messages go straight to the agent in charge and questions to the human.

The rest of this section describes the concierge of the whole installation: daily digest and alerts are done, the other parts are **[Later]**.

### The concierge of the whole installation

**Problem**: the human follows tasks, not agents (§8). But with 10 tasks in 4 projects, they still have to open each task to know where it stands, spot alone the one going in circles, and re-read the whole context before each answer. The reporter (§7) only sees one run; a supervisor only sees its task. Nobody sees **everything**.

**Principle**: the **concierge** is a single small agent, for the whole installation. It **sees** the state of all projects, it **talks** to the human, and it **proposes**; the human **decides**. It is an executive assistant: it prepares the files, it does not sign in place of the boss.

### Definition
- The concierge is a YAML agent like the others: `agents/concierge.yaml` in the root folder (harness + light model + instructions). It therefore stays neutral regarding the provider (Haiku, a small GPT model…).
- **Configurable harness and model**: `harness`, `model` and `effort` are chosen by hand in the YAML **or** from the Settings › Concierge page, which writes to this same file (§4, "Editing from the interface": validation before writing, no silent overwrite). All harnesses driven by HoneyPot are allowed. The change applies at the **next wake-up**: a wake-up in progress keeps its harness and model.
- **Replacement**: the `fallback` field (§5) also works for the concierge. If its harness's quota is exhausted and it has no replacement, the concierge goes to `inform` mode without LLM until the quota returns (as for the daily budget).
- **Absent = disabled.** Without an `agents/concierge.yaml` file, no concierge function calls an LLM. The detection rules (below) still work. On the Settings page, "Enable the concierge" creates the file with the chosen harness and model, and default instructions supplied by HoneyPot.
- **No built-in tool**: it does not read repositories, does not run commands, does not write files. It only has the MCP tools of its role (`concierge`, dedicated session token, §10). `honeypot validate` refuses a `concierge` agent whose `tools.allow` is not empty.
- **Short sessions**: each wake-up opens a new session, which ends after its answer. No permanently running process. Continuity goes through a **notebook** (a short notes file the concierge re-reads and rewrites at each wake-up).

### What it sees
The concierge does **not** read raw journals: they are too big for a small model. The service prepares short **cards** for it, computed from the journal (state, step k/n, decisions, last activity):
- per open task: project, state, step k/n, time since last progress, pending decisions, loop turns, tokens consumed, last error and number of repetitions, path of `summary.md`, last progress note;
- per pending decision: type, question asked, options, waiting time;
- quotas (harnesses paused, return time).

MCP tools of the `concierge` role (read-only except the last two):

| Tool | Role |
|---|---|
| `overview` | All cards of open tasks, sorted by urgency. |
| `task_digest` | The detailed card of one task, with its runs, those started by agents included. |
| `read_artifact` | Read an artifact of a run (`summary.md`, `plan.md`…), with a maximum size. |
| `read_log_excerpt` | The last N events of a run, as short text (to understand a blockage). |
| `notebook_read` / `notebook_write` | Read and rewrite the concierge's notebook. |
| `post_note` | Publish a production (digest, note on a decision, alert, task draft). |
| `act` | Perform an action from the closed list of the `act` mode (see "Autonomy levels"). Refused in other modes. |

### When it wakes up
The concierge never polls in a loop. The service wakes it on an **event**:
- a new item arrives in the inbox;
- a run finishes or fails;
- a **blocking rule** triggers (see below);
- the time of the **daily digest** comes, or the human clicks "Take stock";
- the human asks it a question.

Cost guards:
- **Grouping**: events arriving within 30 s give a single wake-up.
- **One wake-up at a time.** The following events wait for the current wake-up to end.
- **Scheduler**: the concierge takes a slot of its harness in the global scheduler, with the **lowest priority**. A coding agent always goes before it.
- **Daily token budget** (`daily_token_budget`). Once the budget is used up, the concierge goes to `inform` mode without LLM: the rule alerts still arrive, without explanation. Its consumption is shown separately (§14).

### Blocking rules (no LLM)
The service itself detects signs of blockage, with simple rules and adjustable thresholds:
- **no progress**: a running agent has given no sign for N minutes (default 20). Each agent has its own clock: a busy agent does not hide a silent one. An agent known to wait (for the human, other agents, a slot, a quota…) is not stuck;
- **long action**: a tool of an agent has run for N minutes (same threshold). It may be fine: nothing is stopped;
- **repeated error**: the same tool or command error N times in the same step (default 3), even if other actions succeed in between (typical case: the agent fixes, reruns the tests, and the same test fails again);
- **loop almost at maximum**: a loop (`max_iterations` ≥ 2) starts its **last allowed turn** without an `approved` verdict;
- **abnormal consumption**: a step exceeds N times the average consumption of that step in this project (default 3). *Waits for tokens consumed to be recorded in the journal (§14): not in the first version.*;
- **long human wait**: a decision has been waiting for more than N hours (default 4). It does not create a second card: the inbox item becomes "overdue" and a reminder notification goes out **once**.

A rule that triggers creates an **alert**: a "Stuck task" card in the inbox, with a notification. The human can **dismiss** it: it disappears until the situation changes (e.g. the run progresses, then blocks again). The dismissal is journaled in the task journal. An alert disappears by itself when its cause disappears (the agent resumes, the run ends).

Thresholds are set in `settings.json`, `stall_alerts` block (`enabled`, `no_progress_minutes`, `repeated_error_count`, `loop_near_max`, `human_wait_hours`), **independent of the concierge**: the rules work without it. If the concierge is active, it reads the alert with the card and adds an explanation; it can also dismiss it as "no worry" (e.g. a normal long compilation): the alert stays visible, but without notification.

### What it produces
1. **The daily digest**: a short text at the top of Home, every day at the chosen time (default 9 am) and on the "Take stock" button. Example: "Since last night: 3 tasks finished (2 PRs ready). 2 decisions are waiting for you, one for 6 h. *PDF export* is going in circles: same test error 4 times. Codex is paused until 2 pm." Each sentence links to the task concerned.
2. **Alerts**: a "Stuck task" card in the inbox, with the rule triggered, the concierge's explanation and buttons that already exist elsewhere (Open, Send a message to the agent, Cancel the run). The concierge presses none of these buttons.
3. **Notes on decisions**: on each inbox item (agent question, `ask_human`, loop at maximum, step failure, review), a **concierge note** is shown above: the context in 3 lines, the options, the **recommendation** with its reason, and a confidence level (low / medium / high). The "Take this answer" button fills in the answer; the human reads it and sends it. For a **permission**, the note only explains what the command does and what it risks: never a recommendation.
4. **Task drafts**: the human writes a vague idea ("the PDF cuts the tables"). The concierge proposes the project, a title, a description, success criteria and an orchestration. The button opens the new-task dialog pre-filled; the human reviews and saves (same path as the chat's "Create a task", §9).
5. **Answers to questions**: an "Ask the concierge" panel (e.g. "Where is the website at?", "What failed last night?"). It only answers from the cards and artifacts: it does not see the code.

### Autonomy levels
`autonomy` setting, on the machine, and restrictable per project:
- **`inform`**: daily digest, alerts, answers to questions. No notes on decisions.
- **`suggest`** (default): `inform` + notes on decisions + task drafts. The human always decides.
- **`act`**: `suggest` + actions done alone, **only** from a closed list, each enabled separately (`act_actions`):
  - `retry_transient`: restart **once** a step that failed on a transient error (network, harness timeout, process crash), from its checkpoint;
  - `extra_loop_turn`: answer "One more turn" **once** to a loop at maximum, if the last verdict has fewer points than the previous one.

  The list only grows through a new version of this spec.

**Never**, in any mode: answer a permission, approve a review (`human_gate` of type `review`), answer an agent question (`ask_human`; only the concierge of the task may, with a source), push code, create a PR, cancel, roll back, close a task, launch a task. These are human decisions.

Rules of the `act` mode:
- each action is journaled with the actor `concierge` and its reason, visible in the task's activity with a dedicated icon;
- it triggers a notification ("The concierge restarted the *tests* step of *PDF export*: network error");
- a task marked "external content" (§5) never gets an automatic action: the concierge stays in `suggest` there.

### Security
- **Prompt injection**: the concierge reads texts written by agents, and tasks that sometimes come from a public ticket. Its instructions treat these texts as **data**, never as orders. The real guard is elsewhere: its only possible effects are notes shown to the human and the closed list of the `act` mode, checked by the service (not by the model).
- `act` is refused by the MCP server if the mode is not `act`, if the action is not ticked, or if the target does not meet the condition (e.g. `retry_transient` on a test error, or already restarted once).
- General switch "Turn off the concierge" in the settings and in the Home bar.

### Storage
- The concierge lives in the **data folder**, never in the root folder: `<data>/concierge/events.jsonl` (wake-ups, daily digests, alerts, actions, consumption) and `<data>/concierge/notebook.md` (notebook).
- A note on a project's decision is written **only once**, in **that project's** journal (`ConciergeNoteAdded` event, with the targeted inbox item). An `act` action too (with the actor `concierge`). No line in two files.
- When the human answers a decision that had a note, the answer event says whether the answer **follows** the recommendation. This gives the **agreement rate** per decision type and per model (§14, statistics).

### Settings
- Machine (`settings.json`, `concierge` block): `max_task_wakeups_per_day` (concierge of a task), `autonomy`, `act_actions`, `digest_time`, `daily_token_budget`. The thresholds of the blocking rules are in the `stall_alerts` block (see "Blocking rules").
- Project (`project.yaml`, `concierge` block): can only **restrict** (e.g. `autonomy: inform` on a sensitive project, or `enabled: false`). Never widen.
- The agent itself (harness, model, effort, replacement, instructions): `agents/concierge.yaml`, editable by hand or from the Settings › Concierge page. A single concierge for the whole installation: a project cannot change its harness or model.

### Interface
- **Home**: the daily digest at the top, collapsible, with the date it was produced and the "Take stock" button.
- **Inbox**: the concierge's note above each decision, with "Take this answer"; the "Stuck task" alerts.
- **"Ask the concierge" panel**: a question field and the answers, modeled on the free chat (§9).
- **Task activity**: the concierge's actions, with their icon and reason.
- **Settings**: a Concierge page: enable / turn off, **harness and model** (lists, as when creating a chat, §9), effort (the levels of that model), replacement, level, actions, digest time, budget, thresholds, today's consumption. An "Open in my editor" link opens `agents/concierge.yaml` for the instructions.
- **Mobile [V1.2]**: the daily digest becomes the first view.

### Breakdown (each step is usable on its own)
**First version of the concierge = steps 1 to 3**: tracking (daily digest, stuck tasks) and preparation of decisions, delivered together.

1. **Blocking rules + alerts, no LLM.** Useful even without a concierge.
2. **Daily digest** (`inform` mode): cards, scheduled wake-up, notebook, budget.
3. **Notes on decisions** (`suggest` mode) + measurement of the agreement rate.

Then:

4. **Task drafts and questions.**
5. **`act` mode**, only when the agreement rate measured at step 3 is good.

### Open points
- What agreement rate makes the `act` mode reasonable? To set after a few weeks of measurements.
- The concierge consumes the same subscription as the coding agents. Does it need a reserved harness / account, or is low priority enough?
- Maximum size of a card and of `overview` so a small model stays precise with 30 open tasks.
- Language of the daily digest: that of the interface (`language`), to check for each light model.
