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
| **Document** | What agents write for the user and for the other agents: audit, plan, report. Belongs to the task, has versions, and may track **items** with a status (§8). |
| **Note** | Working fact agents leave for each other, by topic (per task or per project). |
| **Memory** | Facts validated by the user, given to every agent of the project. |
| **Inbox** | Everything that waits for a user action (questions, approvals, proposed memory facts…). |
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
     claude CLI     codex app-server      agy (Antigravity)  …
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
- **Mobile webapp**: separate, simple web interface, served by the service. Reached through the local network or Tailscale (see [`MOBILE-WEB.md`](MOBILE-WEB.md)).
- **Platforms**: Windows first (most of the audience), but cross-platform (macOS, Linux).
- **Storage**:
  - **Configuration** (agents, orchestrations, skills, memory) → text files in the **root folder**, versionable with git.
  - **Live state** (tasks, runs, agent logs, artifacts) → **files** (JSONL journal + snapshots, see below) in the application's data folder (e.g. `%LOCALAPPDATA%\HoneyPot`), **never** in the root folder (risk of corruption if the root is in OneDrive).
  - **No database** in the MVP: a single process writes (the service), and the event journal is naturally a file to which lines are appended.

> Legend: **[MVP]** = V1. **[V1.1]**, **[V1.2]** and **[Later]** record the original release sequence. For the current order of work, see [§15, Next steps](#later-next-steps).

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
    files/                                  ← screenshots and files given by the user
    documents/                              ← latest version of each document (<name>.md), older ones in .versions/, their pictures in pictures/
    notes/                                  ← notes of the agents, one file per topic
    private-notes.json                      ← private notes of the user on passages; never read by an agent
    ignored-files.json                      ← unpublished files the user chose to ignore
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
- **Long human wait**: past a configurable delay (e.g. 15 min), the process of the waiting agent is stopped to free RAM. It is restarted with the harness's session resume when the user answers. The same goes for an agent that sleeps for as long while the agents it created work: its session is resumed with their results, or with a message of the user.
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
      memory/       ← one markdown file per validated fact
```

- A **project** = a home folder + a list of one or more directories / git repositories (GitHub and Azure DevOps supported).
- **Isolated session directory** (same behavior for single- and multi-repo): each agent starts in an **ephemeral session directory** created by HoneyPot in the application's data folder (`%LOCALAPPDATA%`), with access to the project's repositories (or worktrees) through the harnesses' "additional directories" options (and their paths injected into the context).
- **Direct launch inside a repository**: an `agent` step (option `workdir: <repo>`) or a supervisor (`repo` parameter of `spawn_agent`) can launch an agent **directly inside a repository or its worktree**. Harnesses are optimized to start in the repository: they read its `CLAUDE.md` / `AGENTS.md`, its relative paths and its own settings there. In this case, HoneyPot's config (prompt, skills, MCP, permissions) goes only through CLI options, without writing any file in the repository (feasibility to check per harness, especially for skills).
- **Prompt merge order**: project prompt (`AGENTS.md` of the home folder) + agent instructions, then the repository's own `AGENTS.md` / `CLAUDE.md`, which the harness reads itself if it finds it.
- **Worktree preparation**: `project.yaml` declares a `setup` command per repository (e.g. copy the `.env`, `npm install`), run when each worktree is created. Without it, a fresh worktree is often unusable.
- Dev agents **do not modify** the home folder, except through MCP tools (memory proposals). Only the free-chat agent starts in the home folder (see §9).
- **Description**: `project.yaml` takes a `description`, one or two sentences on what the project is for. It is shown on the sheet of the project (§9).
- An agent or orchestration defined in the project **replaces** the one of the same name at root level.

### Editing from the interface
The interface can create, modify and delete projects (`project.yaml`, `AGENTS.md`), agents and orchestrations, without opening the files. **The YAML files remain the source of truth**: the interface writes to these same files, and a hand edit stays possible at any time.
- **Autosave throughout Configuration**. All settings, including raw YAML and project instructions, save automatically without Save or Apply buttons. Persist choices immediately and text after a short pause. Keep invalid drafts separate from the last valid configuration. See [the interaction and recovery rules](UX-SPEC.md#settings-autosave).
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

### A model per role
**Implemented** (Configuration → Team). A team has four roles: the **chief** (shown as "Supervisor"), the **developers**, the **reviewer**, and the **small jobs** of the concierge. For each one, the settings of the machine say a harness, a model and an effort, or "like the agent": its file decides.
- A role changes what an agent runs on, **never what it may do**: its rights stay those of its file.
- A role whose account is missing, or has no quota left, falls back on what would have been used without it, and says why. A model the user asks for by hand is refused instead: it is not replaced behind their back.
- With Claude Code, HoneyPot recommends Opus for the chief and the reviewer, Sonnet for the developers, Haiku for the small jobs. Nothing is chosen until the user does it.

### System prompt and skills
HoneyPot **translates**: you write once (`AGENTS.md` + skills in `SKILL.md` format), and at launch HoneyPot generates the prompt and skills where each harness expects them (e.g. `CLAUDE.md` / `.claude/skills` for Claude, `AGENTS.md` for Codex…) **in the agent's session directory** (by copy or through dedicated CLI flags — no Windows symlinks, no write in the shared home folder nor in git repositories). So several agents with different skills can run in parallel on the same project without collision.

Implementation for Claude Code: only the skills listed by the agent are **copied** (whole folder) into `<task folder>/runs/<run>/sessions/<agent>/.claude/skills/<name>/`, and this session directory is passed with `--add-dir` (Claude Code loads the skills of the `.claude/skills/` of each added folder, see <https://code.claude.com/docs/en/skills>). The session directory is deleted at the end of the session. A project skill replaces the one of the same name at root level.

## 5. Agents

An agent is defined in YAML:

```yaml
# agents/dev.yaml
name: dev
harness: claude          # claude | codex | antigravity | opencode | pi | acp (with `command`)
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
- **Artifacts** (Claude Code): the pages an agent publishes on claude.ai, and the `/design` command that makes one, are turned on (`CLAUDE_CODE_ARTIFACT=1`), except for an agent that only reads. Every call asks the human first, even when `network` is allowed; only full access publishes without asking. `deny: [Artifact]` in `tools` removes them.
- **`user_settings`** (default `true`): `true` = the harness behaves as when the user launches it by hand (personal settings loaded); `false` = they are set aside and only the repository's apply (Claude Code: `--setting-sources project,local`). No effect for harnesses with no equivalent; specific to the agent, an orchestration does not override it.
- **Safety modes**: the agent form offers four ready-made settings that fill the five rules at once. A mode is not stored: it is read back from the rules, and rules that match none show as a custom setting.

  | Mode | `edit_files` | `run_commands` | `network` | `delete_files` | `git_push` |
  |---|---|---|---|---|---|
  | Ask for approval | `ask` | `ask` | `ask` | `ask` | `deny` |
  | Accept edits (default) | `workspace` | `ask` | `ask` | `ask` | `deny` |
  | Work alone | `workspace` | `allow` | `allow` | `ask` | `deny` |
  | Full access | `allow` | `allow` | `allow` | `allow` | `allow` |

  `run_commands: allow` also lets the read-only tools read outside the workspace. Full access never asks, not even for a tool the policy does not know (extra MCP servers). The message box of a running agent then shows "Full access" from the start, without a choice of the user.
- **Full access in Codex** opens the sandbox for a run agent whose rules or chosen or inherited mode grant full access. HoneyPot sets the approval policy to `untrusted` and the reviewer to `user`, and decides the approval requests itself. A command already allowed by the user's Codex rules (`~/.codex/rules`) may run without an approval request. A read-only run, an agent without built-in tools, or an explicit denial in the agent's profile or a bounding policy keeps its usual sandbox settings. A change of access applies at the next turn. When full access ends, HoneyPot restores the resolved sandbox, writable roots, policy and reviewer, or resumes the thread in a fresh Codex process to resolve those settings again.
- **No agent started by a command**: in a run, a command that starts another agent (`codex exec`, `claude -p`, an Orca worker…) is **denied**, in every mode, full access included. Nobody would see that agent, and its result would reach nobody; the refusal tells the agent to use `spawn_agent` (§10). Only a pattern of `run_commands` that names the command (`codex exec *`, or `*`) allows it. This holds for the harnesses that ask HoneyPot before they run a command: it is a guard rail, not a sandbox.
- Permission requests not covered by the policy go up to the **inbox**.

### Permissions that learn **[MVP, simple version]**
A permission request offers three positive answers:
- **Yes, once**;
- **Always in this project** → the rule is added to the project's policy;
- **Always for this agent** → the rule is added to the agent's definition.

When the request edits a file outside the working folder, the user also picks how far "always" goes: this file, its folder, or a wider one (the folder of temporary files, else the folder above). The rule is then a pattern such as `C:\Temp\*` in `edit_files`: the agents may edit **and read** everything in it. A drive, the home folder and what contains it are never offered, and are refused by the service. Commands are not covered: they keep their own rule.

Learning about a file elsewhere keeps the workspace free: in a list of patterns, `workspace` stands for it.

The inbox empties over time. Learned rules are written into the YAML files of the root folder (`learned_permissions` of `project.yaml` or of the agent), visible and revocable from the interface or by hand.

### What permissions protect (and what they do not)
- Permissions are a **guard against mistakes** by a well-meaning agent. They are **not a sandbox**: a `git_push: deny` rule can be bypassed (a script that pushes, a git alias…). The real protection of push is that it goes through the engine's deterministic action.
- **Prompt injection**: a ticket, web page or file may contain text that gives orders to the agent. Tasks created from external content (public ticket…) are marked "external content": their first launch asks for human approval, and no permission is relaxed automatically for them.
- A real sandbox (container, restricted system account) is an option **[Later]**.

## 6. Harness connectors

Principle: **no risk with the providers' terms of use**. HoneyPot drives the official CLIs, on which the user has logged in themselves with their subscription. HoneyPot never stores or handles credentials. For several accounts of one harness, it keeps a name and a folder; the sign-in in that folder belongs to the harness (§14, "Several accounts").

Internal model: HoneyPot speaks an internal format inspired by **ACP** (Agent Client Protocol: new session, send message, permission request, resume, MCP server injection). Each harness has a connector that translates.

| Harness | Connector | Mid-turn message | Permission request | Resume |
|---|---|---|---|---|
| **Claude Code** | **In-house connector** that drives the unmodified official `claude` binary (`-p --input-format stream-json --output-format stream-json`, `--permission-prompt-tool` pointing to the HoneyPot MCP, `--mcp-config`). **No third-party ACP adapter** (Anthropic's terms). | Yes | Yes | `--resume` |
| **Codex** | **In-house connector** that talks directly to the official `codex app-server` (bidirectional JSON-RPC over stdio). No ACP adapter, no Node program in between. | Yes | Yes | Yes (threads) |
| **Antigravity** (`agy`) | **ACP through `agy acp --process-per-session`**, run in the agent's session folder with a HoneyPot agent definition. | No: delivered at the end of the turn | Yes: a `PreToolUse` hook of the session folder makes it ask for every tool, whatever the user's settings are | `session/resume` |
| **OpenCode** | **ACP through `opencode acp`**, with an agent definition of HoneyPot in `OPENCODE_CONFIG_CONTENT`. | No: delivered at the end of the turn | Yes: the definition makes it ask for every tool. Its own sub-agents are off | `session/resume` |
| **Pi** | **In-house connector** on `pi --mode rpc` (JSON lines over stdio). Pi has no ACP mode of its own. | Yes | Yes: Pi does not ask, an extension HoneyPot loads for the session asks before every tool. The session does not start without it | `--session-id` |
| **Any other ACP agent** (`acp`) | The agent file gives the `command` that starts it (`goose acp`, `gemini --acp`…). | No: delivered at the end of the turn | Only when the agent asks: how much it asks is its own setting | If the agent has it |

The concierge cannot run on the `acp` harness: HoneyPot could not limit what it may use.

Gemini CLI has no connector of its own: it no longer serves consumer subscribers since June 2026 (replaced by Antigravity). It can run through `acp`.

### Agent options per harness
An agent's YAML stays neutral; each connector translates what its harness can do and ignores the rest. `honeypot validate` emits a **warning** for each option ignored by the agent's harness.

| Option | Claude Code | Codex | Antigravity | OpenCode | Pi | `acp` |
|---|---|---|---|---|---|---|
| `mcp_servers` | Yes (`--mcp-config`) | Yes (`mcp_servers` of the conversation) | Yes (ACP `mcpServers`) | Yes (ACP `mcpServers`) | Yes, except the `sse` type (extension) | Yes (ACP `mcpServers`) |
| `skills` | Yes (copy + `--add-dir`) | No (only read in the repository and the home directory) | No | Yes (copy + `skills.paths`) | Yes (copy + `--skill`) | No |
| `tools.allow` | Yes (`--tools`) | No (no tool list) | Yes (`tools` of the agent definition) | Yes (`permission`) | Yes (`--tools`) | No |
| `tools.deny` | Yes (`--disallowedTools`) | Partly: `WebSearch`, `Bash`/`shell`, `view_image` (config of the conversation) | Yes for built-in tools (removed from the definition), not for the tools of an MCP server | Yes for whole tools (`permission`) | Yes for whole tools (`--exclude-tools`) | No |
| `user_settings: false` | Yes (`--setting-sources project,local`) | No (moving `CODEX_HOME` would lose the login) | No | No | No | No |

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
  - Codex (`turn/steer`): the message is given to the running turn; one that comes too late starts the next turn;
  - ACP harnesses (Antigravity…): a turn receives nothing new; the message **waits for the end of the turn** then starts the next turn. The interface says so before sending and shows "waiting for end of turn" on the bubble until it is delivered.
  - In every case HoneyPot decides, not the user: a message the agent can take now never waits. While the message is on its way, the box is grey, keeps its words and its send button turns; it empties when the conversation shows the message. Refused, the words are still there.
- **Background commands** (Claude Code): an agent may end its turn while a command or another agent it started still runs. HoneyPot keeps the turn open until the command ends and the agent told its result, **at most 30 minutes** after its last words. Meanwhile the agent reads the messages of the user, and stopping it stops the command too. Each command is one entry of the conversation: running, done, failed or stopped.
- **Images**: paste a screenshot (clipboard) or choose files. png, jpeg, gif or webp; **at most 4 images per message, at most 5 MB per image**. They are kept in the data folder next to the journal, never in the root folder. A harness that cannot read images refuses the message (the interface warns before sending).
- **Limits**: an empty message is refused; refused messages are not journaled.

**To verify**: a secondary source says that using Claude in headless mode would draw on a separate monthly quota ("Agent SDK credit") since mid-2026. To verify **from milestone 1**: if true, the "I use my subscription" promise is weakened for Claude.

## 7. Orchestrations

YAML files.
- **[MVP]** **"Open in my editor"** button, automatic reload on save, clear validation errors in the app.
- **JSON schema** published with HoneyPot for the YAML files (agents, orchestrations, `project.yaml`): VS Code and other editors give autocompletion and flag errors, without coding anything in HoneyPot.
- **`honeypot validate`** command: checks the schema, the absence of recursion, valid `goto`s, and that each expected artifact is produced by an earlier step.
- **Implemented**: built-in YAML editing of agents, orchestrations and `project.yaml`, with the errors shown in the text (§4, "Editing from the interface").
- **[Later]** A **graphical editor** (boxes and arrows) producing the same YAML.

"Mixed" model: the YAML fixes the big phases and the guardrails (which cannot be skipped); inside a supervised phase, a supervisor agent freely decides how to split the work.

### Before launch

**Implemented** in New task, Prepare and the Launch dialog. **To do**: the drawn graph (§15).

- New task shows the effects of the selected recipe in one line, e.g. “2 approvals · push · create PR”. Use the space below the editor for this instead of repeating the paste shortcut. Expand for the resolved steps, those of nested recipes included.
- Resolve nested recipes, overrides, target repositories, working mode and agent capabilities using the same rules as launch. Show quota pauses separately from unsupported actions. A preview starts no agent, runs no setup command and changes no repository.
- The service checks the resolved plan again before starting a run. For each unavailable action, name its step, repository and missing capability. For example, check the configured Git host for `git_push` and `create_pr`, and support for `wait_ci` separately. Check automated publication independently of the Thread’s manual push command.
- Block launch of an unsupported plan and keep the draft editable. Offer an explicit option to end at the last human review before an unavailable publication step, if one exists. Show the omitted steps and require confirmation before freezing that plan. Never silently skip a step or bypass a human gate. A review inside a loop is not an end point. A run started by an agent is never shortened.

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

### Publication and PR tracking

**Implemented.** `git_push` pushes the branch of the run, never by force. `create_pr` opens the pull request with the `gh` or `az` program of the user, chosen from the remote (GitHub or Azure DevOps). A pull request already open is reused. HoneyPot stores no token.

**Tracking (implemented).** The open pull requests of the tasks of a project are read every 3 minutes, and on demand, with the same `gh` or `az` program. The sheet of the project (§9) shows for each one its tests, its review and the remarks not handled yet.

- **Repair by the agent**: one click gives the failed tests or the remarks to the agent of the task, at the end of its turn. HoneyPot sends its commits once it is done. An agent that waits for an answer of the user is left alone. A closed task is reopened once its agent took the repair.
- **Two rules per project, both off by default**: repair a failed test, and answer remarks, without a click. 3 tries at most for a pull request, then it waits for the user. The same head commit is never repaired twice.
- **External content** (§5): what the site says is given to the agent as information, never as an order. The remarks of a person who cannot write in the repository never start a repair by themselves, and the sheet says so.
- HoneyPot never merges. A pull request that is merged or closed leaves the list. A site that does not answer is shown as a tracking error, with the last reading.
- **[Later]** The same signs in the Thread, and the `watch-ci` recipe below.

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
- **verdict**: an agent calls the MCP tool `submit_verdict` (`approved` / `changes_requested` + list of points; optionally what it says of each success criterion and of each point of the user);
- **command**: a command succeeds (exit code 0), e.g. `npm test`;
- **artifact**: a field of a structured artifact has a given value, e.g. `artifact: { name: ci_logs, field: status, equals: success }` (`verdict` is a shortcut for this case);
- **human**: the user says "that's enough";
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
    output: summary.md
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
- **A folder dropped on the app** is proposed as a project: HoneyPot asks for its name and its group, then creates the project with this folder as its only repository. The folder is neither moved nor copied. Two projects may have the same name in different groups: the second gets an id of its own (`apis-2`).
- Creation:
  - by hand;
  - **from a GitHub or Azure DevOps ticket**: **implemented:** in the "New task" dialog, "Import a ticket" lists the open tickets of an account or takes a pasted link; the title and the description fill the text, the task keeps the link and is marked "external content" (§5). The accounts (a repository, an owner, a project or an organization) are in the settings of the machine, on the page "Accounts"; those of the online repositories of the projects are there by themselves, unless the user removed them; HoneyPot reads with the `gh` or `az` program of the user and stores no token. **[Later]** the comments of the ticket, other sites (Linear, Jira);
  - **from a chat** (see §9).
  - Agents can **propose** tasks (via MCP); they arrive in the inbox.
  - Automatic triggering from tickets (e.g. `honeypot` label): later, with human approval before start.
- **Content of a task**: title, description, **success criteria** (list copied into `task.md`; the reviewer gives its verdict criterion by criterion), **attachments** (screenshots, files) passed to the agents as artifacts. The description is a **Markdown** document: images pasted into it (UI review feedback with screenshots) are saved as attachments of the task, in the data folder and never in the journal, and referenced as `attachments/<file>`. When a run is launched, then before each agent step, HoneyPot copies them into the `attachments/` folder next to `task.md` (relative links work) and adds a line to `task.md` so the agent goes to open the files that matter. Any file can be attached, not only images (a spec in Markdown, a PDF, a spreadsheet…).
- **Dependencies**: a task can wait for another to finish ("B waits for A"). It stays in `To do` with a "blocked" badge and cannot be launched before.
- **Scheduled launch**: "launch at such time" or "launch when the quota of such harness comes back" (e.g. at night). The global scheduler already knows the quotas. The points of the task ticked when it was planned leave with it.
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

### Command palette and quick task filter

**Implemented.**

- **`Ctrl+K`** (`Cmd+K` on macOS), or the Search button of the header, opens the palette from every screen. The key can be changed like the others. In a terminal that has the keyboard, `Ctrl+K` stays with the terminal; the button still works.
- It finds tasks (closed ones included) by title, ticket number or branch, projects and groups, agents, and documents. Each result shows its kind and its scope. With nothing typed, it lists the open tasks, the last changed first. It shows 50 results at most and says how many are left out.
- Arrows choose, Enter opens, Escape closes and gives the keyboard back to where it was. **Opening a result never approves, publishes or deletes anything.** A project or a group opens the Board filtered on it.
- **`>`** lists the actions of the open task (launch, resume, pause, open the review, approve, open in the IDE or a terminal, close…), then the ones that need no task: new task, theme, pages. Each action is the one of the usual button, with its confirmation. The first line never approves. An approval follows the rule of the verdict, and is refused when the request on screen is no longer the one that waits. A question or a permission request is answered on its card, where it can be read in full.
- **Quick filter**: a field on the Board and on the task list of the Thread, the same words for both. It keeps the tasks whose title, ticket or branches hold every word, within the chosen project or group. Groups and counts follow it. It shows the number of tasks kept and a button to clear it; with no match, it names the words and the scope and offers “Clear the filters”.
- While words filter, the folded groups open, for as long as the words stay. “For later” opens by itself only when nothing else matches.

### Decision queue and dependency counts

**Implemented.**

- **“Work through N tasks”**, in the heading of “Your turn” and in the palette (`>`), goes through the pending requests one at a time. It starts with the current filter (project, group, words) and the Board's order. Each task counts once, even when it has several requests: “Task 2 of 8 · request 1 of 3”. A task that stopped without a request is there too. The active alerts of the task are beside the decision; one from another run names that run.
- The queue shows the usual decision cards, with their rules (verdict of the reviewer, §8; permissions, §5). Before an approval it says what follows: the next step starts, or the task closes.
- After an answer, the next request comes **only once the service confirmed it**. Nothing else is submitted, and nothing is ever approved in bulk. The keyboard goes to the title of the page, never to an answer. An answer that fails keeps the request and what was typed, with the error.
- A request answered elsewhere is skipped. The one on screen stays, with a note and what was typed. New requests wait behind “New requests (n)”. “Pass” moves a request to the end of this visit; after one round the page gives the counts and offers to see the passed ones again.
- The task, its diff and its details open from the queue, with a bar that brings back to the same request. Leaving (Escape, or another page) leaves the unanswered requests open and restores the filter, the open task and the place on the Board, which gives the counts of the visit.
- **Dependents**: a waiting task says how many tasks have it as their **only** unfinished direct prerequisite, with a link to each. For A → B → C, A counts B only. “Your turn” can be sorted by this count; overdue requests stay first. When an answer starts another step, the queue says that the dependents still wait for the end of the task.

### A card on the Board

**Implemented.** A card says facts only: what HoneyPot does not know is absent. The preview, the list, the head of a task and the phone use the same words (`honeypot-view/src/board/`).

- **One sentence**, the first that exists: where a review by an agent stands; what the user must decide, when nothing goes on without them; an alert (the task goes in circles, an agent is stuck); a wait HoneyPot knows, when nobody works; the last useful result, unless the agent spoke more than 10 minutes after it; the last sentence of the agent, quoted, with who and when; what the agent does now. A finished task keeps what was last said.
- **One measure**: counted steps of one plan ("2 of 6 done"), never a percentage nor the sum of several plans. Steps added on the way are dotted, the other plans are said in words. Without a plan, the points; without either, no bar.
- **Preview**: after the pointer rests 500 ms on a card, or with Space: one line per agent, the points, the last facts. It can be kept on the right.
- **Service silent**: the screens keep the last state, say from when it is, and try again by themselves (after 10, 20, 40, then every 60 s). No answer is queued.

### Since your last visit

**Implemented**, on the PC and on the phone. A band over the Board counts what is new (new requests, tasks finished, documents published) and what is still to look at, new or not (tasks going in circles, points to review, forgotten points). A click keeps these tasks on the Board; new cards carry a mark.

- The service keeps the **visit mark**, in `visit.json` in the data folder, so the app and the phone agree. It does not move while the user looks: only on "Mark all as seen" (which can be undone), or when they come back after 30 minutes away. A window in view that nobody used for 30 minutes does not count. Opening a task makes what is older in it no longer new.
- Each machine keeps its own mark.
- "What happened?" asks the concierge to tell it (§17).

### Compact list on the Board

**Implemented.** The Board is shown as cards or as one line per task; the choice is remembered, on the PC and on the phone. Same sentence, same measure, same groups and counts as the cards.

- Filters with their counts stay over the list: all, waiting for the user, blocked, points to review, with news.
- The arrows go from line to line. A permission request can be allowed or denied on its line; a question is answered in its task. Only the lines in view are drawn.
- **Number on the task bar** (Windows): how many tasks wait for the user ("9+" past nine), no mark at zero.
- A new digest that would push the actions of the first card below the fold starts collapsed to a dated line (§17). A manual choice for that digest is respected.

### Overlapping worktrees **[Later]**

Compare known changed paths in active worktrees of the same repository across tasks. Show the other task names and open either diff from the warning. A shared path indicates a possible conflict, so it leaves both runs free to proceed. Clear the warning when the overlap disappears. Identical paths in different repositories never count.

### Recurring tasks

**Implemented.** Some work comes back: update the dependencies every Monday, look for flaky tests every night. A recurring task is a **template** of one project (title, description, success criteria, recipe) with a day and an hour in local time: each day, on weekdays, once a week or once a month (a month too short takes its last day).

- Each due date creates an ordinary task from the template and launches it. It shows on the Board and keeps its own history; the template keeps a link to the last one. The templates are in the data folder, with the project.
- The run follows the usual rules: launch checks (§7), scheduler, quota pauses, permissions and human gates. A schedule never grants an extra right.
- If the previous task of the same template is still open, this date is skipped and the template says so. Work never piles up.
- If the service was off at the due date, it runs **once** when it comes back, even if several dates were missed.
- The user can run a template now, change it, pause it or delete it. Deleting it keeps the tasks it created. After 3 launches refused in a row it pauses itself and says why.

### Several runs at the same time **[V1]**
The user can launch an agent or a recipe in a task at any time, also while others work there, and plan a launch too. An unfinished dependency still prevents a launch. A successful launch or schedule reopens a closed task automatically.

- Each run has its own agents, journal and requests, and its own worktree in worktree mode. In current branch mode the runs share the directory.
- The task shows the run that needs the user most: one that waits for them, else one that works, else one that is paused or queued, else the latest. So it is only done when no run works any more.
- Closing the task still needs every run to be over.
- **One more agent** ("+" of the agents, or "Add an agent" on the phone) is a conversation, not a form: an empty tab with who answers, its model and its effort, and a message box. The first message starts the agent and its conversation takes the place of the tab. The agent answers these words; the whole task is only its context. It starts from the latest work of the task: the same folder in current branch mode, else a worktree of its own with what is not committed. It takes neither the points that wait nor the planned launch. Its run ends, like any other, with the look of the user.

### Runs started by agents **[V1]**
Problem: a task often needs a second piece of work done with a full recipe (a plan, a review, checks), sometimes in another project (the `api` project and `site-web`, which consumes it). Rule: **the user follows a task, never agents**. So this work stays **inside the task**: there are no child tasks.

- A **supervisor** starts a recipe inside its task with the MCP tool `start_run` (§10). The run is one more **member of its team**: it sleeps while the run works, is woken up with its result, and stops it with the same tools (`wait_agent`, `read_result`, `stop_agent`, `send_message`). Other agents cannot: the agents of a recipe keep their own permissions, a right too wide to hand to any agent.
- **What the run gets**: the prompt of the supervisor as its statement, the whole task quoted as context, copies of the artifacts named in `inputs`, and **its own worktree**, starting from the last commits of the supervisor. Work that is not committed would be missing: the call is refused while there is some.
- **What comes back**: the state, `summary.md`, the folder of its artifacts and the name of its branch. The supervisor merges the branch.
- **Project**: the one of the caller by default. Another one must be **linked to the task** by the user; else the call is refused and the agent is told to ask.
- **Recipe**: `orchestration`, else `default_orchestration` of the project.
- **Key**: `key` is mandatory and unique in the calling run. The same key gives back the run when it works or succeeded, resumes it when it was interrupted, and starts a new one after a failure or a cancellation.
- **Limits**: 2 levels of runs below the one the user started, 10 runs in all.
- **Decisions** (question, permission, review, failure) of such a run go to the inbox of the user under the same task, with the title of the run and the agent that started it. A task whose main run works while a run below waits for the user is shown as waiting.
- **Stopping**: cancelling a run cancels those its agents started. Closing or deleting the task covers them too.
- **Going back** before a step ends the agents of the steps undone, and the runs they started.
- **Restart**: every run is `interrupted`. When the user resumes the main one, its supervisor is told the list of the runs it had started, with their keys and states; calling `start_run` with the same key goes on with them.
- **Journal**: the link is written only once, in the task's journal (`origin` of `execution_created`: run, agent, key, title and prompt).

### Documents, items and notes **[V1]**
Problem: an audit written in the middle of a conversation is lost, and nobody can tell whether each of its points was handled. Rule: **what matters is in a document of the task**, not in a chat.

- **Document**: Markdown, with a kind (`audit`, `plan`, `report`, `other`), a title and a summary of one or two sentences. Each change is a **version**; earlier ones are kept. `documents/<name>.md` in the folder of the task is the latest one: the user may edit it with any editor, HoneyPot sees it and makes it a version of the user.
- **Work already in the main branch**: Git is asked after the actions of the agents and of the human, and every minute for a work to review. When all the changes of the task are committed and the main branch has them, there is nothing left to merge (`glance.landed`), unless a reviewer asks for corrections. The task stays in “Your turn”, says that its work is already there, and can be closed from its card: only the human says that it is over.
- **Last report**: the last document of kind `report`, or named `summary` or `…-summary`, whatever its run. The reports of the agents in charge come before those of their helpers. Without any, it is the last audit. The service marks it (`latest_report`) in the documents of a task; the app and the phone show it first in the task and offer it on the Board. On a work to review, reading it is the main button until its last version is read, unless a reviewer asks for corrections. Once nobody works, the Board shows its conclusion instead of the last words of the agent, unless the agent spoke more than ten minutes after it. It says how many files of code changed since. Agents are told to publish one when they finish a request.
- **Items**: a document may track points (`F1`, `F2`…): `todo → doing → done → verified`, or `dropped`. `done` needs a note (a short proof), `dropped` needs a reason. An item a new version leaves out stays. An earlier version is read with its items as they were when it was published; where they stand today is given apart.
- **Points of the user**: what the user adds to a task reads like a document named `task-points`, whose items are the points (`task-points#30`). Agents follow them with `update_items` or `update_item`, with the same rules. An agent sees only the points its run was given: a short list first, then the full text of each. The name is reserved, and the general routes of the documents do not know it. A point keeps one number for life, also when its text or its place in the list changes. HoneyPot journals the points it is about to send before the launch or the answer: a stop in between never sends them twice, and gives them back when they did not go out.
  - **Facts kept apart**: where it was sent and whether an agent read it, the work of the agent, the opinion of the user, and the rounds. One function of the core turns them into one word, the same on every screen: available, sent, in progress, to check, to resume, good, dropped. "Sent" becomes "in progress" when the agent really got the message, not when HoneyPot accepted it.
  - **Leaving**: with a launch, with a correction request, or as a message to an agent at work. A point can also be **promised** to the next batch or to the next review: it leaves by itself then. Adding one during the work needs no message.
  - **Changing one's mind**: until an agent read it, a point can be changed, taken back or deleted, and the message on its way follows: the agent gets the last text or nothing. After that it can only be dropped, and the agent that has it is told.
  - **Opinion**: the user finds an answer good or asks for it again, with a note. Asking again starts no agent, and the earlier answer stays. An agent never says "good" for the user.
  - **The user decides last**: only the run that has a point now can say where it is. What a late agent says of a point found good, dropped, moved or sent to another run since changes nothing.
  - **Never lost**: a point whose agent stopped without an answer goes back to the user, "to resume". One its agent never read is promised to the next batch.
  - **A task of its own**: points can become a new task, with their place. The first one says where they went.
  - **Private**: a point or a correction request being written is kept outside the journal (`private/` in the folder of the task), without a number, counted nowhere, never given to an agent, to the concierge or in a prompt, until the user shares it.
- **A team from a plan**: an item of a `plan` may say what it `waits_for` (ids of items) and which `files` it will write (paths or globs), 200 items at most. When at least two groups of items share neither a link nor a file, HoneyPot offers one agent per group and a supervisor, with the model of each. It is offered only when nobody works or at the end of the planning, and **nothing starts without the user's yes**. "Keep a single agent" starts one agent at once; the question does not come back for this version of the plan. The groups are a help, not a guarantee that the work is independent. The cost says "unknown" as long as nothing measured it.
- **The team at work**: for each agent, when it worked, waited (and for whom), finished or failed, read from the journal. An agent that fails stops nobody: the user starts it again, leaves its work to the supervisor or goes on without it. When the supervisor stops, they start it again or go on without it. Two agents that write the same file are both told, once. When Git cannot unite two versions of a file, the user compares them and keeps one, or says what to keep.
- **Short hand-back**: an agent created by another one ends with what is done, what is left and the risks, 3 lines each at most; HoneyPot adds the files and the tests it saw. The full report stays readable.
- **Verified by someone else**: the user, or an agent that neither did the work nor was in charge of it. Whoever checks may send the item back to `todo`, with a reason.
- **Assignment**: `spawn_agent(items: [...])`. While the agent in charge works, only it and the agents above it change its items; once it is over, any agent of the task may.
- **Rewriting a text**: refused to other agents while its author works, except those above it. A text of the user is only replaced by an agent that says it read it (`based_on`).
- **Result of a run**: one rule in the core picks the document that is the result of a run: the synthesis of the run that was asked for, never the latest document of another run or of another variant. The kind of work (correction, analysis, plan, audit, screen, failure) decides what is shown first. The facts around it (files, tests, points, questions) come from the journal. When files of code were surely written after the publication, the result says how many: it may be out of date.
- **Questions of a document**: an agent may publish up to 5 questions with a document, each with why it matters, up to 6 options and the one it recommends. A question and its answer are a decision of the task. The answer goes to the author like a message of the user, at its next turn; when nobody works, it is kept until an agent takes it. The user can change it until then, not after. A stop of the service neither loses it nor sends it twice.
- **What only the user can try**: an agent may publish up to 6 tries with a document, each with where it is done (on the phone, on the computer, elsewhere). The open ones of every task make one list, "To try", whatever the status of their task; those of a deleted task go with it. The user ticks what works, or says what is wrong, with a sentence if they want: that adds a point to the task. Both can be undone; a point an agent already has stays. A new version keeps the answer of a try with the same `id` and the same words; without `tries` the open ones stay, an empty list takes them back.
- **Reactions to a passage**: the user selects a passage and keeps a private note, asks its author, keeps a point for the review, or adds an available point. Each can be undone while it is unsent. A **private note** is stored outside the journal (`private-notes.json`) and is never given to an agent, to the concierge or in a prompt.
- **Remarks on a document**: while reading, the user writes remarks on passages of a document, changes or deletes them, then sends them all at once. They are a draft (`private/remarks.json`, outside the journal): no agent and no concierge reads them before they leave, and they are not points. Sending makes one message to the author of the document, with each passage quoted, in the order of the text, and an optional word for the whole; an author that has finished takes its conversation up again. Then they are gone: the message stays in the conversation. A remark keeps its passage in a newer version when the same words are found there; else it is shown apart, with its quote. Approving the work says how many remarks were not sent. The app only, for now: the phone does not show them.
- **Files not published**: when a run is finished, the new `.md` files its agents wrote and did not publish are proposed, except in folders whose documents Git already follows. "Publish" makes a copy a document of the task; "Ignore" is remembered.
- **Read or not**: the last version the user read is kept for each document, shared by the app and the phone.
- **Notes**: short signed entries by topic, only added to. Those of the task go with it; those of the project last.
- **Progress of an agent**: its current step and their number, from the to-do list of its harness, else from `report_progress`. An unfinished to-do list from the live harness session takes priority. HoneyPot tells the agent when it keeps that list. A new session accepts reports until the harness supplies an unfinished list. A harness gives a to-do list only when it surely has one: Claude Code does not, as recent versions often have no to-do tool; its list is still read when there is one. The first report of a request gives the titles of all the `steps`, naming the work itself. When advancing, the agent can give a short `result` for the step it just finished. It repeats the last step's number with its result before ending. Results stay with the steps and appear in the step lists. An agent may report its steps with a short name that says what it works on ("Review screen"): the screens show that name instead of `dev-1`. A name given by its parent wins, and a name does not change. Every agent is asked for that name, also when its harness gives its to-do list. Without any name, the screens turn the id into words (`dev-1` is "Dev", `code-review-2` is "Code review 2"). A successful turn ticks off its plan. A failed or interrupted turn, or one that ends to wait for the user or another agent, leaves its plan open. When a user message starts a new turn, the agent and task no longer show the previous plan as current. A message delivered during work keeps the active plan. Earlier plans stay in the journal. What an agent does is read from its events (next point), but only the agent knows which item it handles: when it works without saying so, it is asked ("No silent work", below). The progress of an agent is never added up into the progress of the task, which comes from the items of the `plan` documents, else from the steps of the recipe. The task progress lists these items by name, with the one being handled: agents set an item to `doing` when they start it and to `done` before the next one. One exception: a run of a single agent has no recipe, so while that agent is the only one of the task, its steps are the progress of the task.
- **What an agent does**: computed from the journal, without its help and without an LLM. For each agent: the tools that run and since when, the files changed, its last `run_check`, its last sign of life, and what it waits for when this is known (the user, a permission, other agents, a message, a sign-in, a slot, a quota, a pause). A change, or a deletion, counts only once its result confirms it. When two agents at work change the same file of the same worktree, the screen and the concierge say so; nothing is blocked, and what a shell command writes is not seen. A shell command is shown as a command: HoneyPot never guesses that it is a test. When nothing is visible, or when the harness does not say when an action ends, the screen says so. The last 10 files are kept.
- **Where it stands for a request**: the desktop Thread and the phone show the latest
  human request, its completed step results or titles, the current step and elapsed time,
  and what awaits the human. When a new request has no recorded plan, the previous plan
  is only available in Earlier requests. A message read during a turn is the latest request
  and keeps the plan of that turn; one that waits for the end of the turn is shown once its
  turn starts. A finished request without a plan shows the last words of its agent. While an agent is silent, Now attributes its
  observation to the journal. Several agents have individual activity lines.
  Each step is measured from the report that starts it to the report that changes it,
  or to a recorded end. Opening a step reads its journal interval for files with confirmed
  changes, commands, declared checks and messages. Unknown values are left out.
  Before journal version 4, delivery and progress reports supply the available boundaries.
  This view uses the existing journal events. Task progress from plan documents or recipe
  steps remains available independently.

- **No silent work**: an agent says where it is with `report_progress`, `update_items`, `update_item` or the to-do list of its harness. After 15 other actions without it, or 5 minutes with at least 4 actions, HoneyPot reminds it, with the items it is shown on. The same thresholds apply when a finished agent resumes its conversation. A turn being stopped gets no reminder. No reminder when, since its last news, an agent below it advanced an item or its own plan, or it gave items to an agent: the count starts again. The reminder first ends the answer of the next HoneyPot tool the agent calls; after 3 other actions or a minute without one, it is sent as a message in the running turn. Never both. The agent reads it with a result and goes on: no new turn, no other LLM. Each reminder without an answer makes the next one wait twice as long, up to 8 times the first wait. The time spent waiting for the user or another agent does not count. A harness that takes no message during a turn only gets it at the end of a HoneyPot answer. Whatever the agent says, the screen shows its running or last action, and "No news of its progress for 25 min (18 actions)" after 5 minutes, on its card and under the point or item it handles. The technical details count, for each agent, its signs of progress, its actions and the reminders; several signs without an action between them are one. They also show the share of ended turns with at least 10 actions in which HoneyPot recorded a step.
- **No forgotten work**: every agent gets the rules and the list of documents in its first prompt. If its turn ends with an item still `doing`, an expected artifact missing or a step not completed, it is reminded **once**.
- **Comments of the user** on an item go to the agent in charge, else to the nearest agent above it that still works; else they stay in the item.

### Thread of a task **[V1]**

The user follows a task in one conversation, over all its runs. It keeps what a person reads or
writes: their messages and the answers, the last word of the agents in charge, questions,
documents, task proposals, and the start and end of the runs. Tool calls and what agents say while
they work stay in the transcript of each agent.

A message goes to the agent it names, else to the agent in charge: the root agent of the latest
run of the user that still works. When that agent waits on its own question, the message is the
answer. Rules decide this, never a model. A question keeps its answer, who gave it, and the source
when it was not the user.

**Writing to an agent that has finished**: it takes its conversation up again, in the same folder,
with the same rights, and answers; it may work again if the message asks for it.
- Neither the state of the agent, nor that of its step and of its run changes: a finished run stays
  finished, and its next steps are not run again.
- When its run waits for a review, the review is held while the agent works: the task is in
  progress, then it asks for the review again, with a notification.
- When its run is finished, the task shows as in progress while the agent works, then as “Your
  turn” (`glance.resumed_at`): only the human says that it is over again, by closing it. Tasks
  that depend on it are not held meanwhile.
- When nobody works, a message to the task goes to the agent in charge of the latest run.
- When its harness lost the conversation, a new session starts with what the agent had been asked
  and its last message.
- When its run was interrupted by a stop of the service, the message resumes the run.
- **The state of the task never refuses a message.** A message to a closed task reopens it. The
  worktree that closing removed is created again, at the same place and on the same branch; if the
  branch was merged and deleted, it starts from where it was merged. An agent that waits for a free
  slot or for its quota reads the message when it starts.
- Refused only when the folder cannot be created again (`workspace_gone`: the repository itself is
  gone, for example). A task cannot be closed while an agent answers (`agent_talking`).

### Thread layout and quoted context

- **Implemented.** What waits for the user has a fixed place above what scrolls, at the top of “Where it stands”: its actions never leave the view.
- **Implemented.** In a low window (under 720 logical pixels), an empty, unfocused message box takes one line, in the Thread, the chats and the technical details of a run. It opens as soon as it takes the keyboard. It never folds with text, an image, a message being sent, an open menu or an error in it. The conversation stays where it was. The line keeps what the agent may do alone and “stop”; the model and the context gauge come back when it opens.
- **[Later]** “Attach selection” inserts only the selected excerpt into an unsent draft. Show the task, recipient, source folder and a link back to the terminal, file, diff or message. Let the user inspect, redact or remove the excerpt before sending. Keep the excerpt intact if the original scrolls away.

### Side questions and earlier messages **[Later]**

Both start from a message the user picks in the conversation of an agent, or in a free chat (§9). The original conversation is never rewritten: the journal is append only.

- **Side question**: ask an agent something (“why this file?”) in a small conversation beside its own. It starts from a copy of the context and is read-only: no file changes, no commands. The agent does not see it and its work goes on. “Send to the agent” puts the useful part in an unsent message.
- **Start again from here**: correct an earlier message and continue from that point. The later messages stay readable, marked as set aside. The user chooses whether the code also goes back. If so, the checkpoint rules above apply: safety snapshot, and refusal while another run works on the same branch. When no checkpoint matches that message, only the conversation goes back, and HoneyPot says so.
- **To verify per harness**: whether its session can be copied, and cut at a given message. Otherwise a new session starts from the journal, as when a harness lost its conversation. A side question uses the quota like any other turn.

### A point from anywhere

**Implemented.** A shortcut that works in any program opens a small window: write a note, then choose what it becomes, a **point** of a task or a **new task**.

- No keys are taken until the user chooses them (Shortcuts page). At least two of Ctrl, Alt, Shift and Win, or an F key. It works while HoneyPot is in the tray, not once it has quit.
- The point is offered on the last task opened, else the pinned one, if work still goes on there: neither closed, finished nor already in the main branch. It can be kept private. A new task can have no project.
- **Known limit**: not on Linux, where nothing gives a program the keys of the whole desktop under Wayland.

### Text for a pull request

**Implemented.** On a task that succeeded or waits for review, "Copy as a pull request description" gives a title and a text at once, made by HoneyPot from the logbook; the concierge then writes it better (§17), in the language chosen for the project. The checks are only those HoneyPot saw pass. Neither the conversation nor the private notes are read. HoneyPot only copies the text.

### Closing a task **[MVP]**
- **"Close the task"** button (and `honeypot task close <id>`), possible only when no run is in progress (all finished, failed, cancelled or interrupted). The closing is journaled (`TaskClosed`); **"Reopen"** (`TaskReopened`, `honeypot task reopen <id>`) undoes it. **"Stop"** in the head of a task cancels every run of it still in progress, those that only wait for a review too: the task is then finished.
- **No question for what can be undone**: a finished task closes at once. The status bar says it, with "Reopen", and with "See details" when something was kept or could not be removed. HoneyPot asks first only when a command still runs in a terminal of the task.
- **"Approve and close"**, next to "Review" on a task whose last review waits: approves without opening the review, waits for the end of the run, then closes. **One dialog at most**: it reads the review first, then shows together what was changed by hand and what can become of the open points. When something moves meanwhile, the same dialog shows it, and nothing is approved. When steps are left after the review (push, PR…), the button is **"Approve"**: the run goes on and the task stays open. When several agents of the task each wait for their last review, the human sees **one** card: approving and closing answers them all. A review its reviewer blocks keeps its own card, and must be settled first.
  Both stay available when no agent reviewed the work, with the words "No review verdict."; they give way to "See blocker" when the reviewer agent asks for changes.
  The Board, the task list, the Thread and the command palette share this one rule. An approval of the reviewer agent no longer counts when the code changed since; a request for changes stays until a new verdict. Any new place that approves must use it too.
- A closed task **leaves the kanban** and moves to a folded **"Closed"** group, last on the Board and in the task list. The user can still work on it there, including adding an agent. Edits to points, documents and available files leave it in place. Its history, artifacts and journals are kept.
- **"Snooze"** puts aside a task that waits for the user or is finished for 4, 8, 24, 48 or 72 hours (`TaskSnoozed` with its `until`, `TaskUnsnoozed` in the journal). It moves to the **"Snoozed"** group, which says the time left. It comes back when that time is over, with "Cancel the snooze", when the user acts on it, when its run ends, or when an agent asks something new. A review asked again after a restart is not new.
- **"Pin the task"** (`TaskPinned`, `TaskUnpinned`) keeps a task in the **"Pinned"** group, right after "Your turn", until the user unpins it. A task that asks the user something, is snoozed or is closed stays in its own group and comes back among the pinned ones afterwards. One that only waits to be closed (already in the main branch, or taken up again then done) stays pinned.
- Its changes can no longer be compared, since the checkpoints are gone: the service answers `diff_gone` and the Diff tab says so.
- The human merges the work, or opens a pull request, without an agent: `POST /tasks/{t}/places/{p}/merge` and `…/pull-request` (`title`, `body`). Both take `message`, which first commits what is not, and `seen`, the `revision` of the place that was looked at: other code since is refused (`work_changed`). Nothing is committed while an agent works there. A merge and a pull request are one `work_delivered` event of the task; HoneyPot writes it too when it sees that the work reached the main branch by another road.
- Closing **frees the resources** of each run, on a best-effort basis (a failure is reported without blocking the rest): worktrees (then `git worktree prune`), hidden references `refs/honeypot/<run>/…`, session folders, and branch `hp/<task>/<run>` **only if it is merged** into the base branch. An unmerged branch, or a worktree with uncommitted changes, is **kept**: work is never destroyed. When the worktree had disappeared, the snapshot of the last review is kept too if nothing else holds its work.
- A **report** says what was freed, what was kept and why: "See details" in the status bar opens it. Closing again retries the release. Reopening does not recreate the worktrees; writing to an agent does.

### Deleting a task **[MVP]**
- "Closed" keeps the history. **"Delete"** removes everything: runs, worktrees, branches `hp/<task>/…`, hidden references, files and the task folder.
- HoneyPot first shows **what would be lost**: runs still going, uncommitted files, commits merged nowhere. If something would be lost, the user confirms. The confirmation is only valid for what was shown: new work since then asks again.
- **Never touched**: branches already pushed and pull requests. What could not be removed is reported.
- A deletion cut off by a crash resumes at the next start.

### Reviewing the result
- **[MVP]** In HoneyPot: **`summary.md`** report above a **read-only diff view** (`execution.diff`), **global comment** field, **"Open in IDE / terminal"** button (on the right worktree or branch), and **"send back to the agents"** button that restarts the target step (via `on_reject` + `human_feedback.md`). The PR is only created at the end, when the user is satisfied.
- **[MVP]** Comments on lines and files in the diff view: they are sent with the global comment, each with its file, its line and its code.
  **Implemented**: also on several lines, on either side of the diff. With the mouse: drag, or Shift+click. With the keyboard: `C` goes to the changes, the arrows choose a line, Shift+arrows take several, Enter comments. A range stays between two `@@` lines of one file; `human_feedback.md` names it `file:start-end`.

#### Changes made by hand while a gate waits

**Implemented.** The user may change the code in their IDE while a `human_gate` waits.

- When the gate opens, HoneyPot keeps the code of each repository of the run (a hidden Git reference, as for the checkpoints) and journals it. Until the answer, it compares the code with it: files edited, new, deleted or renamed, and commits made by hand.
- The review lists them above its buttons, and follows them while it is open. An answer sent without having seen them is held back (the service answers `hand_edits`): a dialog lists them, then the user sends the answer, opens the review, or does not answer yet. Stopping a run is never held back.
- **They are never lost, reverted or committed silently.** After the answer they stay in the code as they are, and are journaled. The agents that go on are told which files the user changed, and not to undo them. When the answer takes the code back to a checkpoint (`on_reject` with a rollback, or "Reject and roll back"), the review says beforehand that these edits leave the code; they stay saved in a hidden Git reference.
- **A fresh look before approval**: the review keeps the revision of the code the user saw first. When the code changed since, the answer waits: the review shows what changed, then offers to look again or to answer with these edits. The service checks the same thing (`code_changed`), for the answers given elsewhere.
- **In "current branch" mode**, the folder is shared: other runs and other programs may have made some of these changes. HoneyPot cannot tell them apart, so it lists them all and says so.
- **Known limit**: what the user edits while an agent answers a message during the gate counts as the work of that agent.

#### When the worktree of a run is gone

**Implemented.** An agent, the user or another program may remove the worktree of a run, or empty it, before the review is answered.

- The changes are then read in the Git history: the branch of the run when it has commits newer than the snapshot of the review, that snapshot otherwise. The review, "since my last review", the approval (on the PC and on a phone) and the closing work as usual.
- The folder of the project is never read in its place: another branch may be checked out there. A run in "current branch" mode works in that folder, and is read there as always.
- The worktree is created again, with that code, when a later step needs it or when the run is resumed. A folder that still holds files is left as it is: the step fails, and says so.
- When Git does not hold the changes either, the review cannot be answered: the service says `code_lost`, a phone `diff_unavailable`.
- **Known limit**: what was changed after the last snapshot and never committed is lost with the folder.

#### Changes since the previous review

**Implemented.** When a review comes back after corrections, the diff offers "All changes" and "Since my last review", for every repository of the run.

- The base is the code at the time of the last answer, kept with the message and the comments of the user. It survives a restart, and is freed when the task closes.
- The previous comments stay under the lines they were about, and in the left column. Each says whether its lines changed since, whether only the rest of the file changed, or whether the file is gone from the changes.
- When the base is gone in a repository (branch rebased or reset, snapshot missing), the review says so and shows all its changes.

#### Guided review: point by point

**Implemented**, on the PC and on the phone. A review is read by what the user asked for, not by file.

- **The code of a point**: when an agent starts a point and when it is done with it (or drops it), HoneyPot keeps the code of the folder it works in, in hidden Git references. It happens in the background, one at a time for each folder, and touches neither the files nor the index. A point answered without having been started counts from the last mark of the run. The marks of the last 3 rounds of a point are kept; all go with the task.
- **Never a wrong diff**: when a mark is lost, the review says that the code of that time is gone. It says the same when the point went on in another folder than the one it started in, until that folder is merged. When several points advanced in the same folder at once, each says which ones its changes are mixed with. What was changed by hand while a review waited is given to no point.
- **The rest**: the changed files that no point explains are listed apart: the code, the tests, and the generated files (lock files, snapshots, schemas…).
- **Second pass**: a point found good stays so only while none of its files changed. Else it is to check again, with these files only. The points that did not move come last.
- **Asking for corrections** sends the points to do again with their notes, the points promised to the review, the comments and the message: all of it, or nothing.
- **Approving with points still open** (not done, or refused) needs a choice, on every device: send them back to the agents, put them in a new task, or accept without them. It is asked at the review that ends the run. The points the user did not look at are accepted with the work, and the answer says how many.
- **What was seen**: the answer keeps the revision of the code, the version of the documents and the judgement of each point the user had before them.
- **Known limits**: an agent may write before the mark of its point is taken, and that change then counts as earlier. When an agent reports several points only at the end, the first one holds all their code. Two runs in the same folder are not told apart.

#### A review by an agent

**Implemented** in the app. When the work is ready, the user can ask another agent to read it before they do. The words matter: a *review* ("revue") is done by an agent, the user *looks over* the work ("relecture"). The review never replaces the user's answer.

- **Who starts it**: the user, with a click, or with an option at launch, remembered for each project. The option gives one review at most for a launch; a review never starts another one, and corrections never start one by themselves.
- **Several reviewers**: up to 5 agents can read the same work at once, each with its own model and effort. Their remarks come together in one opinion. The user can also write instructions for them (8,000 characters at most). The phone offers the models of the configured agents only.
- **What the reviewer gets**: the instructions of the user, the request, the success criteria, the points already sent to an agent, and the changes (the list of files and the patch, cut at 60,000 characters; the rest is named, to be read in the folder). Either all the changes or those of the last batch. It never gets the reasoning or the messages of the first agent, nor what is still private to the user: points not sent, review drafts.
- **Read only**: it works in the folder of the run, and the permissions refuse every write whatever its agent file says: files, commands that are not known to only read, network, and the HoneyPot tools that change the task. The agent file `reviewer` gives its instructions and its model; without one, HoneyPot has its own.
- **What it gives**: an opinion on the whole, on each criterion, and 30 remarks at most, each with a severity (grave, medium, light) and a place in the code or a criterion. An answer that cannot be read is asked again once; then the review has failed, and says why.
- **What becomes of a remark** is the choice of the user: *fix* (it becomes a point, sent at once to the agents), *keep as points* (sent later), or *set aside*, with a reason if they want. Grave and medium remarks are proposed first. The review keeps what was decided, and the point says the rest: a corrected remark comes back to be checked like any other point.
- **While it runs** the task moves forward without the user; then it comes back to them. It can be stopped. It stops by itself when the work moves again, when the user answers, or when the task is closed. It is never resumed after a stop of the service.
- **Cost**: a range worked out from the finished reviews on the same model, when at least 3 are known. Else nothing is said.
- **Known limits**: the review reads one run, the main one, not those that agents started. A harness of the generic ACP adapter cannot review. Codex can read files outside the folder: its sandbox stops writes only.

#### Review by success criterion **[Later]**

- **Implemented**: on the Board, in the Thread and in Review, the verdict of the current run and revision, its first blocking point before the summary, “See blocker” instead of quick approval when corrections are requested, “Approve anyway” only inside Review, and a missing verdict said explicitly. A fresh look is asked for when the reviewed files change (above).
- Start the review with blockers and criteria that lack evidence. For each criterion, distinguish an agent's assessment, a passing or failing automated check and anything still to verify. Link to the test output, screenshot or relevant lines in the diff. A proposed reading order puts substantive edits before mechanical ones.
- Record the repository and revision for each piece of evidence, including a snapshot of uncommitted changes when relevant. Mark older evidence as such when the code changes. A missing or outdated result cannot count as a passing check.
- Let the file list collapse to give the diff more room. Preview the comments with the global comment before they are sent.

## 9. Free chat

- Open a chat in a project by choosing **harness + model** (the list of §4, "Models and effort"; fixed at creation: a conversation does not transfer from one harness to another).
- A chat always belongs to a project: its **home folder is the project's** (`AGENTS.md` prompt, skills).
- **Exception to the session-directory rule**: the chat agent **starts directly in the home folder**. It has access to the project's repositories (additional directories) and works on the **current branch**.
- As for direct launch inside a repository, the harness-specific config (prompt, skills, MCP, permissions) goes through CLI options: HoneyPot writes no generated file (`CLAUDE.md`, `.claude/skills`…) in the home folder.
- What the chat agent may modify in the home folder (e.g. `AGENTS.md`, the project's orchestrations) follows the permission policy of the `chat` agent.
- Uses a default `chat` agent (permission policy editable).
- Visible and usable **from the mobile webapp too**.
- **"Create a task"**: the chat agent drafts the task (title, description, success criteria); the user reviews, corrects, saves. The task keeps a link to the originating chat.

Implementation notes:
- "New chat" opens an empty chat at once, with the default agent of the chats; one that is still empty is used again. The message box offers what the agent may do alone and the model of every harness. A harness cannot change inside a chat: choosing another one opens a new chat with the text already written.
- A chat is deleted from the list or its head, after a confirmation (`ChatDeleted`): its agent stops and its folder is removed. The tasks made from it stay. The chat of a project is not deleted there.
- The chat is declared in the project's journal (harness, model, agent, title); its conversation has its own journal in the data folder (`chats/<id>/events.jsonl`), images next to it.
- Without a `chat` agent in the root folder, the harness must be chosen at creation (`harness_required`); the desktop app then takes Claude.
- Without a title, the chat takes the first line of its first message.
- The session starts at the first message and stays open between messages until it is stopped; the next message restarts it (with the harness's session id when it allows).
- The chat's permission requests are answered in the chat, not in the inbox.
- Desktop app: at creation, choice of the agent (default `chat`), harness and model; stop button and chat state (working, waiting, stopped); image thumbnails (click to enlarge); "Create a task" opens the new-task dialog pre-filled from the conversation (title = first line of the first message, description = your messages + the agent's last answer); the user reviews and saves.
- **An agent that has finished** keeps its access mode, its model and its effort in its message box, also when its task is closed: a message takes its conversation up again. They come from its profile and from what the user chose; a change is journaled and applies from that message on.
- **Commands of HoneyPot**: in every message box, `/` lists first the commands HoneyPot does itself, then those of the harness. `/model` and `/effort` list the values of the harness, as the model button of an agent does, and change the conversation from its next turn; `/clear` (free chats only) opens a new chat with the same agent, harness and settings, and keeps the old one. They replace the commands of the harness with the same names and never reach the agent as a message; where one does nothing, it is not listed, and writing it says why.
- **The tasks from a chat**: its agent reads the tasks of the chat's project and their points, creates a task there, and adds a point to one, with the tools of §10 (`list_tasks`, `read_task`, `create_task`, `add_point`). A task of another project "does not exist". Nothing starts: the user launches the task and sends the points. The first note of a task created this way names the chat.
- Not done yet: the link from the task to its originating chat (the task journal has no such field), the files modified by the chat (the engine does not track them); the chat takes no slot in the scheduler, and it has no other HoneyPot tool than these and `request_permission`.

### Conversations started outside HoneyPot **[Later]**

Work often starts in a terminal with `claude` or `codex`. HoneyPot can take it up instead of making the user explain it again.

- List the conversations the harness keeps on this machine for the folders of the project: first message, folder, date. Read them only when the user opens the list, and never change those files.
- Resume one as a free chat with the same harness, or use it to draft a task that the user reviews. Its content is external content (§5).
- Warn when the conversation may still be open elsewhere: two programs must not write to the same session. When it cannot be resumed, offer to start a new chat from its text.
- **To verify per harness**: where the conversations are kept, and whether they can be listed through a documented command rather than by reading its files.

### Dictation **[V1]**

The person speaks and their words appear in the text field: a message, the description of a task, a
point, any field that is not a secret. They start it with the microphone button or its key (`Alt+D`), and stop
it with the same button, the key or Esc. What is written changes while a sentence goes on, then stays.

- **Local**: the sound never leaves the computer and is never written on the disk.
- **Never unseen**: a sign shows while the microphone is open. It closes when the message is sent or
  when the field leaves the screen.
- **Goes on when the microphone changes**: a microphone that goes away or gives no more sound (another
  default one, a headset that connects) is opened again. After 15 seconds without any, the app says why it stops.
- **A program of its own**: `honeypot-listener` opens the microphone and runs the speech model
  (sherpa-onnx, on the processor). A crash of the model leaves the app open, and the memory of the
  model is given back five minutes after the last dictation.
- **The model is a choice** (Settings › Dictation): download one of the list (files pinned by their
  SHA-256; a download that stops goes on later), or show the folder of one's own model in the
  sherpa-onnx format, or one of its files. The downloaded models are in `models/` of the data folder.

### The sheet of a project

**Implemented.** One window over any screen says what a project is and what happens in it. It opens from its name on a task or on the Board, from the Projects screen and from the Configuration; closed, the screen behind is as it was. Five pages:

- **Overview**: the description, what waits for the user, the tasks that move, the repositories, the share of the week of each subscription, what comes next.
- **Conversation**: one chat per project whose agent only reads, whatever its permissions say elsewhere. For new work or something to add to a task it shows a **card**. Adding to a closed task reopens it once its agent took the message. Nothing is created, sent or started before the user clicks on it. The conversation also says which tasks of the project finished or wait since it began. Starting over opens another one; the old one stays among the chats.
- **Memory** (§11), **Pull requests** (§7) and **Planned** (§8, with the launches at a date and the return of the quota, §14).

## 10. Internal MCP server

Always plugged into every agent launched by HoneyPot. **Per-session authentication**: each agent receives a unique session token (header / env variable) letting the MCP server identify the run, the step and the caller's role (e.g. reserve `complete_step` for supervisors, make the caller the parent of the agents it creates, sign what it publishes). An agent sees only the tools of its situation: for example no team tools at the deepest level, and `request_permission` alone in a free chat. This list is not a right: each call is checked by itself. A tool named in the prompt or the instructions of the agent is always shown. Tools:

| Tool | Role |
|---|---|
| `ask_human` | Ask the user a question (→ inbox, notification). |
| `request_permission` | Target of `--permission-prompt-tool` for Claude, and equivalents. |
| `run_check` | Runs a build/test command declared in `project.yaml` behind the scheduler's lock (guard on the current branch). Shown only when the project declares a check. |
| `publish_document` | Publishes an audit, a plan or a report in the task (§8, "Documents"). Parameters: `name`, `kind`, `title`, `summary`, `path` (preferred: a file in the agent's own folders) or `content`, `items` (each may have `waits_for` and `files` in a plan), `questions` (5 at most, each with `text`, `why`, `options` (6 at most) and `recommended`), `tries` (6 at most, each with `id`, `place` (`phone`, `computer` or `other`) and `text`), `based_on`. The pictures its text links (`![menu](menu.png)`, beside the draft or in the agent's folders; PNG, JPEG, GIF or WebP, 5 MB at most each) are copied to `documents/pictures/` of the task, named after their content, and the links follow. A picture that cannot be kept refuses the publication. |
| `read_document` | Without `name`: the list. With `section` or `item`: only that part. |
| `update_item` | `item` (`audit#F1`), `status`, `note`. |
| `update_items` | `items`: `[{ id, status, note? }]`, 50 at most, each with the rules of `update_item` and its own journal event. The answer lists what was `updated` and what was `refused`, with the reason; a refusal stops nothing else. An empty list is an error. |
| `write_note` / `read_notes` | Notes by topic, of the **task** or of the **project** (durable). A note for the user (`audience`), with its kind (`milestone`, `warning`, `finding`), also shows in the thread of the task: 600 characters at most, optional, and it wakes nobody up. Notes that come in a burst from one agent take one place in the thread, with their count. |
| `report_progress` | A step or plan of the agent: `current`, `step`, `total`, `steps` (all the titles), `name` and optional `result` (one short line). When advancing, `result` belongs to the previous step. To record the last step's result, repeat its number. An agent with a harness to-do list uses this tool for its `name`. |
| `send_message` / `read_messages` | Messages between agents of the same run, or to another run of the task or of a task that shares a project with it. By default it is news: the reader gets it with the result of its next HoneyPot tool call (5 whole messages or 2,000 characters at most) or when it next stops, and it holds nobody back. With `needs_reply` it is a request: it wakes its reader up, which does not finish before it has received it. The answer names the request in `reply_to` and arrives by itself while the author still works; no need to poll. `reply_within` gives it a deadline: past it, its author is told once and the thread counts it as late. With `wait_seconds` (120 at most) the call waits for the answer, its slot free meanwhile; it is refused when the two agents would wait for each other. `wait_agent` ends early when an agent asks something of the caller. A request that never reached its reader is told to its author, even in another run. An answer goes to the author of the request and to nobody else. Address an agent by its id; a name works when only one live agent has it. An agent of another run has the address `dev-1 of <run>`, given by `read_task` and as the author of its messages; it works between two tasks that share a project. The id of a run or of a task reaches the agents in charge there. |
| `list_agents` | See the other agents of the run and what they are doing, the profiles the caller can create agents from (with their harness and model), and the harnesses installed here that it can choose instead. `models_of` adds the models of one of them, with their effort levels, asked to its CLI (never an LLM call). |
| `claim_file` / `release_file` | "I'm working on this file" announcements (indicative, not a lock). |
| `spawn_agent` / `wait_agent` | For **every agent**. The new agent is a child of the caller. A supervisor picks from the agents allowed by its step; any other agent picks from the project's agents, and its child never has more rights than itself. `items` puts the new agent in charge of items of a document. Limits: 3 levels below the step's agent, 40 agents created per run, `max_agents` at once. Optional `key` (a second call with the same key returns the existing agent) `repo` (default: the caller's) and `worktree`: `same` (default, the caller's), `new` (its own copy and branch, from the caller's last commit) or the name of an existing one. `new` is refused while the caller has uncommitted changes. The caller may end its turn instead of calling `wait_agent`: it sleeps without a slot and is woken up with the results. During `wait_agent` it also gives up its slot. **A failure does not wait**: when an agent it created fails, a sleeping caller is woken up at once and a `wait_agent` on another agent returns early (`running`, with `failed_meanwhile`). The other agents go on; the caller decides. `optional: true` says that the caller can finish without the new agent: its failure is then told with the other results. **Work in a chain**: `any` in `wait_agent` ends with the first agent that ends and says how many still work; `early_result: true` in `spawn_agent` wakes a sleeping caller up for that agent without waiting for the others. **Worker**: `worker: true` says that the new agent is there for one piece of work. Once it succeeds, it leaves the agents list by itself and goes to the folded "Archived agents" group. Its conversation is kept, it comes back to the list when it works again, and the user can bring it back for good. One that failed, was stopped or left a request without an answer stays in view. **Another brand**: `harness`, `model` and `effort` replace those of the profile (a GPT model on `codex`, a Gemini model on `antigravity`… any harness installed on the machine); the instructions, skills and permissions stay those of the profile. Another harness forgets the profile's model, effort and fallback. The user agrees to it first, unless the caller has full access. Refused: in a supervised step (its recipe chooses), for `acp` (it needs a command), and when the tools of the profile or of the caller are limited for another harness. Every agent that may create others is told, in its prompt, to use this tool and never a command, a skill or another application. |
| `read_result` / `stop_agent` | On the caller's own descendants only: status and full report of an agent; stop an agent and everything below it. |
| `complete_step` | Reserved for supervisors: declares the `supervised` step finished (refused while a sub-agent is running, or while a request or an answer of another agent waits to be read). |
| `submit_result` | The report of an agent created by another one, with `done`, `left` and `risks` (3 lines each at most). |
| `write_artifact` | Writes an artifact of the step (name + content or path), checked against its schema. |
| `submit_verdict` | Structured verdict of a reviewer (loop exit condition), success criterion by criterion, and point by point of the user's. In a review by an agent (§8), also its `remarks`. Shown as the agent's opinion, never as the user's. |
| `propose_task` | Propose a new task (→ inbox). |
| `create_task` | Creates a task in "To do" and returns its id: for a task the user asked for. Nothing starts. Parameters: `title`, `description`, `success_criteria`, `project` (one of those of the caller's task; default: the same projects). Refused when an open task of these projects already has this title. Its first note says who created it. |
| `list_tasks` / `read_task` | The caller's task and those that share a project with it: id, title, state; then statement, criteria, runs, notes, and the address of each live agent. A task is named by its id, or by its exact title when only one has it. Never the private notes of the user. From a free chat: the tasks of its project, and `read_task` also gives the points of the user (`number`, `text`, `state`). |
| `add_point` | Reserved for free chats: adds a point to a task of its project (`task`, `text`), when the user asks for it. It waits there until the user sends it. |
| `add_task_note` | Leaves a signed note in one of these tasks. |
| `read_settings` | The settings of the machine (without the phones), of the projects of the task, and the access of the caller. Read only. |
| `create_worktree` | For **every agent**: a named copy of the code, one git worktree per repository, on its own branch. Parameters: `name`, `repos` (default: all), `base` (default: the caller's last commit). An existing name is returned as it is. Limit: 20 per run. They are freed or deleted with the task, like the run's own worktrees. |
| `integrate_worktree` | For **every agent**: merges a named worktree into the caller's files, once the agents working in it have finished, then removes its folder. Refused while the caller has uncommitted changes. On a conflict nothing changes in that repository and the files to resolve are listed; with `ask_human`, the user chooses between the two versions of each file. |
| `start_run` | Reserved for supervisors: starts a recipe inside the task (§8, "Runs started by agents"). Parameters: `key` (mandatory), `prompt`, `title`, `orchestration` (default: the project's), `project` (default: the caller's; must be linked to the task), `repos` (default: the caller's), `inputs` (artifacts to copy). Returns `run_id`, `orchestration`, `branch` and `existing`. The run is a member of the caller's team: it sleeps, waits for it, reads its result and stops it like an agent. |
| `propose_memory` | Proposes a fact every future agent of the project should know (`fact`, 500 characters at most). It is remembered only once the user keeps it (§11). |
| `search_memory` | Searches the facts of the project (`query`). |

## 11. Project memory

**Implemented.**

- **Project notes** = free draft. **Memory** = facts **validated by the user**.
- Agents **propose** a fact (`propose_memory`). On the sheet of the project (§9) the user keeps it, rewords it first, or refuses it, which can be undone. A refused fact is not proposed again, and one already known is not added twice. 30 at most wait for one project. The user also writes, changes and removes facts.
- One Markdown file per fact in `memory/` of the project folder: readable, editable by hand, versionable. The proposals are live state: they stay in the data folder.
- Every new agent gets the facts at its start, within a size limit; `search_memory` finds the rest with a simple search in the words.
- **Shared files** (20 MB each at most), in the data folder: every agent of the project gets their list and may read them.
- **[Later]** Paths a fact is about, `replaced_by` links, semantic search (local embeddings).

## 12. Mobile webapp **[V1.2]** and security

- **Local API**: mandatory authentication even on `localhost` (local token stored in `%LOCALAPPDATA%`, or named pipe / Unix socket for the desktop app) and strict checking of the `Origin` header on WebSockets (protection against CSRF and DNS rebinding from the browser).
- **Mobile webapp**: follow tasks, answer questions and approvals, use chats, from the phone, **on the local network**.
- **The same words as the PC**: the Board and its compact list, what is new since the last visit, a task with its logbook, result and documents (questions, reactions), its points with photos, the guided review, the review by another agent, the team and the list "To try". The routes are a closed list ([`MOBILE-BUILD.md`](MOBILE-BUILD.md)).
- **Disabled by default.**
- **QR code pairing**: the desktop app shows a QR code, the phone scans it and receives an access token. Devices revocable at any time. On the LAN, plain HTTP exposes the token on the Wi-Fi: plan an explicit warning in the UI (and self-signed local TLS or Tailscale **[Later]**).
- Later, optionally: access outside the local network via Tailscale.

## 13. Notifications

Via **ntfy** **[V1.2]**, with the mobile: agent question, approval awaited, run finished / failed, quota exhausted. In V1, the desktop app also shows a **system notification** (Windows toast; macOS and Linux through the same library) for each new inbox item (permission, approval, agent question) and when a run finishes or fails, according to the `notify_waiting` and `notify_finished` settings; the inbox remains the source of truth. Native web push possibly later (requires HTTPS, constraining on iPhone).

**[Later]** Mute desktop notifications and sounds for a project or worktree without hiding its unread markers, decisions or “Your turn” count. Opening a notification goes directly to the relevant request or agent when available.

## 14. Quotas, consumption and robustness

- Display of consumption (tokens) per run and per agent.
- **Subscription quota exhausted**: if the agent has a `fallback`, switch to that agent, which **restarts the step** from its checkpoint (a conversation does not pass from one harness to another), with the documents and notes of the task; otherwise the run goes to `Paused (quota)` until the user presses **"Try again"** or chooses another account of the harness ("Several accounts" below). When the automatic switch is on, the next account comes before the `fallback`. **To do**: resume by itself at the reset (§15).
- **Service crash / PC restart**: runs go to `Interrupted`, with a **Resume** button (uses the harnesses' session resume and the event journal). No automatic resume, with one exception: when a run the user started in an open task was only waiting for them at a top-level `human_gate`, the service asks again at start (no agent starts). The interrupted step **goes on in place**: its agents come back with the same ids and files, those that worked resume their session, those that slept keep sleeping, finished results are kept. When the session of the step's first agent is unknown, the step restarts from its checkpoint.
- **Zero orphan processes**: each agent process tree (CLI + build/test subprocesses) is attached to a **Windows Job Object** (`JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`) on Windows and to a process group (`setpgid`) on Unix, to guarantee that no zombie agent keeps modifying files or consuming quota if the service crashes.

- **The quota is back**: when an account that was used up is readable again after its reset, with credit in all its windows, the runs that waited for it go on by themselves, within the limits of the scheduler. On by default; the setting is of the machine, on the page "Planned" of the sheet of a project (§9). When no reset time was given, the user still presses "Try again".

### Subscription gauge

**Implemented.** The user sees what is left of each subscription **before** the work stops.

- One level per harness account and per limit window (for example 5 hours, 1 week, or 1 week for one model): share used, reset time and time of the last reading. The page "Accounts" of the configuration shows them all.
- Never guess. Without a reading, the level is "unknown", and it is unknown again once its reset time has passed. A reading older than 30 minutes is marked as old. The level is apart from the tokens counted by HoneyPot, which miss the work done outside it.
- From 80 % (adjustable, setting of the machine), a notice on the Board names the account, the window, its reset, and the agents and recipes concerned. The user closes it once per window: it comes back only after the reset. The launch dialog and the preparation page show the same line for the accounts the launch would use, even when the notice is closed.
- The warning blocks nothing: launch anyway, choose another agent, or launch after the reset (§8, "Scheduled launch"), offered when the reset time is known.
- **Sources**: the official command of each harness, never its login file or its token. Codex reports the windows while it works and when asked (`account/rateLimits`). Claude Code reports them while it works, and answers a usage request on a session that sends no prompt; this request is not documented by Anthropic, so a version that no longer answers gives "unknown". Antigravity answers through `agy usage` (version 1.5.22 or later). The service asks when it starts, from time to time, when a window starts again, and when the user refreshes.
- **Status bar**: one quiet line at the bottom of the app. For each harness, its logo and the share used of its tightest window, without a word. The details (name, accounts, windows, resets) show on hover, and open on a click. Only a level over the threshold gets a sign. A harness that says nothing about its levels is not in the bar.

### Several accounts

**Implemented** for Claude Code and Codex. One harness can hold several accounts (for example "Work" and "Personal"), and work goes on under another one when an account has no credit left.

- **The account of the machine** is the sign-in the harness already has on the computer. It is there from the start, it is the default one, and it can be neither renamed nor removed.
- **An added account** is a name and a folder of the data folder (`CLAUDE_CONFIG_DIR` for Claude Code, `CODEX_HOME` for Codex: the way each harness documents). The list is `accounts.json` in the data folder. The harness writes its sign-in in that folder. HoneyPot never reads it, and shows, logs or journals nothing of it. The folder also has its own settings of the harness: the personal instructions, extensions and memory of the machine account do not follow, and the app says so.
- **The page "Accounts"** adds, names, orders, signs in, signs out and removes, and chooses the account of new work. Signing in and out runs the official command of the harness, never a form of HoneyPot. One sign-in at a time per harness.
- An account in use can be neither signed out nor removed: the answer names the tasks and chats that use it. Removing signs out, then deletes the folder of the account with the conversations it holds. The journals stay.
- When the harness works with an API key or another service set on the computer, it counts for all the accounts: the page says so and offers no sign-in.
- **Antigravity** keeps one sign-in for the whole computer: the page says that it cannot have a second account.

**Going on under another account**

- A run has one account per harness, and a chat has one. It starts under the default account and keeps it: a new default account changes only new work.
- No credit left: the Thread, the page of the agent, the technical details and the chat show the same card. It names the account and its reset, and offers the other accounts with their level, "Try again" and the settings. Nothing is lost: the message without an answer is kept in the journal, and the step, the files and the checkpoints do not change.
- By hand, at any time: the message box of an agent and the title of a chat have a menu of the accounts. Agents at work change at the end of their turn.
- **The conversation follows** when it can: HoneyPot copies the files of that conversation alone to the folder of the other account, and resumes it there with the official command. When it cannot, the agent starts a new conversation and reads what it was asked, the end of the former one, and that it must look at what is done first. The Thread says which of the two happened.
- **Automatic switch**, off by default, one setting per harness: the agents take the next account of the list, in its order, then start again from the top. It skips an account that is signed out, whose limit is reached, or that an agent found empty and that was not reset since. When no account is left, the run waits: it never goes round in circles. The app asks to check the terms of the subscriptions before turning it on.
- The journal says each time which account worked, which one replaced it, and why (`account_switched`, `agent_out_of_credit`, and the account of each session). The Thread and the transcript show it.

### Statistics **[Later]**
Computed from the event journal, per orchestration, per agent and per model:
- run success rate;
- tokens consumed, duration;
- number of loop turns (review, CI);
- number of human corrections (plan rejections, review comments).

Goal: objectively compare variants (e.g. "Codex for the spec + Claude for dev" vs the reverse).

### Update of HoneyPot

**Implemented** for the Windows installer and the Debian package; the other copies never look for a release.

- The app asks GitHub for the releases 10 seconds after its start, then every 4 hours. It downloads a newer one in advance (a setting), and checks its SHA-256. **It installs nothing without a click.** A trial version (`0.3.0-beta.1`) is only offered to who runs a trial version. The releases are not signed yet: the trust rests on HTTPS and on GitHub.
- On a click, the service **holds the work** (`POST /update-hold`): each agent ends its turn, and nothing new starts. There is no time limit. A run that waits for the human holds nothing back. An answer given meanwhile leaves after the update.
- A loop or a sub-orchestration ends its current step first.
- "Cut now" does not wait. An agent keeps its files and its conversation, and loses the action it was doing. A loop or a sub-orchestration that was cut starts its step again. A permission it was asking for is asked again. A free chat that was cut is not started again.
- Then the service stops, a copy of `honeypot` waits for the end of the app, runs the installer and opens the app again, the old one when the installer fails. On Linux the person runs the `apt` command, then the app offers to restart.
- `update.json` keeps the runs that were held. At the next start they go on by themselves (a setting), **3 times in a row at most**: after that, a run waits for the human.
- The app never closes under the hands of a person who is writing.

## 15. Scope

The version lists and milestones preserve the original plan. What is implemented leaves the list of next steps; its section says so. Use [Next steps](#later-next-steps) to choose what to work on now, including unfinished parts of earlier milestones.

See [Usability improvements](UX-SPEC.md) for the Board layout, decision flow and interaction rules across the desktop app, with [acceptance scenarios](UX-SPEC.md#acceptance-scenarios).

### V1 (MVP)
- Harnesses: **Claude Code** (in-house connector) and **Codex** (in-house connector, `codex app-server`), plus the test **fake harness**.
- Central service + file storage (versioned JSONL + snapshots, no database) + configurable root folder + isolated session directories + **direct launch inside a repository** (`workdir`, `spawn_agent` with `repo`) + worktree `setup` command.
- **Event journal** as the core of the system (durable `fsync` events + ephemeral streaming deltas), **config frozen at launch**; two-level **scheduler** (global + per project), deadlock-free (a waiting agent gives up its slot), limits per harness / account.
- **Artifacts** between steps (`write_artifact`, virtual artifacts `task.md`, `execution.diff`, `human_feedback.md`) and **`summary.md` report**; **step completion** (`complete_step`) and **failure handling** (`on_error`); **git checkpoints** (untracked files included, safety snapshot, rollback blocked if another run is running on the branch); build/test guard via MCP `run_check`.
- **Permissions that learn** (simple version: once / project / agent), "external content" marking.
- Agents and orchestrations in YAML: **JSON schema** + `honeypot validate`, "Open in my editor" + reload; the 6 step types, including sub-orchestrations, `human_gate` with `kind` / `on_reject` / `rollback`, loop conditions (including `artifact`), and `action: git_push`.
- Tasks: success criteria, attachments, **dependencies**, **scheduled launch**, link to a hand-pasted ticket.
- Quotas: `Paused (quota)`, return detection, replacement (`fallback`) that restarts the step.
- GPUI desktop app: kanban (global / per project; drag-and-drop to prioritize and launch), an agent's chat view (live log), inbox, `summary.md` + **read-only diff view** + global comment + "Open in IDE / terminal", free chat + "create a task", "Turn into a test" button.
- Visual **themes** of the desktop app: light, dark or as the system; export and import of a theme as a YAML file, kept in `themes/` of the data folder (they belong to the machine, not to the root folder). Format: `DESIGN.md`.
- Session-authenticated internal MCP: documents, notes, messages between agents, `ask_human`, permissions, `run_check`, `spawn_agent`, `complete_step`, `write_artifact`, `submit_verdict`, `propose_task`.
- Worktree or current branch at launch; choice of repositories.

### V1.1
- **Implemented**: **Antigravity** through `agy acp`.

### V1.2
- **Mobile webapp**: see tasks and their `summary.md`, answer questions and approvals, chats. QR code pairing + local API authentication + HTTP-on-LAN warning.
- **ntfy notifications**.

### Later (Next steps)

Work through P0 first, then P1 to P3. Within a priority, start at the top. For partially delivered features, prioritize the remaining work.

The order follows one rule: first what makes a result wrong or lost, then what saves the user time every day, then what helps run more work in parallel, then new ways in.

#### P0 — Make the next decision reliable

Nothing left here for now.

#### P1 — Supervise several tasks and review the result

- **Compact list on the Board** (§8): switch between the cards and a dense list.
- **Account at launch** (§14): choose the account in the launch dialog, or fix one for an agent or a project. Today new work takes the default account, and the menu changes it afterwards.
- **Review by success criterion** (§8). Lead with blockers and missing evidence. Link each criterion to the relevant check, screenshot or change.
- **Pull requests in the Thread** (§7). The sheet of the project follows them; show the same signs beside the repository of the task.
- **`wait_ci` action and `watch-ci` orchestration**.
- **Budget guard / per-step "circuit breaker"**: optional `timeout_minutes`, `max_turns` and/or token cap on `agent` and `supervised` steps that puts the run in `Waiting for an answer` rather than letting an agent go in circles and drain a subscription.
- **Copy untracked files into worktrees (`copy_files`)**: the first part of the worktree item in P2. Without `.env`, an agent often cannot run the project in its worktree. Copy only the files named in `project.yaml`, never commit them and never show their content.
- **Activity since the last visit** (§17). Link each event to its task, agent or decision. Keep unread markers when notifications are muted (§13).
- **Discreet attention signals**: Windows taskbar badge showing the "Your turn" count, and optional subtle sound notification (useful when OS toasts are muted).
- **Quote selected context** (§8). Start with terminal output, then support selections from files, diffs and messages.
- **Settings autosave** (§4). Apply the same behavior to every Configuration page. Keep ordinary edits quiet and make errors recoverable.
- **Issue & PR/CI import**: automatic import of the content of a GitHub, Azure DevOps, Linear or Jira ticket (title, description, comments), plus one-click import of existing PR review comments and failing CI logs into a task.
- **Mermaid graph of orchestrations**: reuse `honeypot-mermaid` to render an automatic flowchart of any orchestration in the Orchestrations screen, and before launch next to the list of steps already shown there (§7). Add the effective harness and model of each agent after overrides.
  In a narrow editor, collapse the graph into a drawer before it covers the form or YAML help. Base this on the width left after navigation.
- **`honeypot doctor` command / screen**: one-click diagnosis of `git`, `gh`/`az`, permissions and `ntfy`, with a command line. The check of the harnesses (installed, version, login) is done.
- **Task presets / templates**: quick buttons in `Ctrl+N` ("Bugfix", "Feature", "Audit", "Exploration") tied to a default orchestration, mode (worktree / current branch), and starter success criteria.
- **Concierge** (§17): notes on inbox decisions, task drafting, and `act` mode. The daily digest and the "stuck task" alerts are done.
  Keep the rollout order and the agreement check for `act` in §17.

#### P2 — Coordinate parallel work and test variants

- **Parallel "A/B" (fan-out) runs** on the same task: launch 2 orchestrations or 2 harnesses in parallel in 2 worktrees, compare their `summary.md` and diffs side by side, and keep only the best PR.
  Offer it from the launch dialog: same task text, same starting commit, one agent or recipe per copy. Show the checks passed, size of the change and tokens used side by side. The user picks the winner. The other copies follow the rules of a closed task (§8): unmerged work is kept until the user deletes it.
- **Worktree dependency sharing, file copying & teardown (`copy_files`, `shared_dirs`, `teardown`)**: in `project.yaml`, copy untracked files (e.g. `.env`, `.env.local`), share heavy directories across worktrees (Windows junctions / Unix symlinks for `node_modules`, caches, or `CARGO_TARGET_DIR`), and run an optional `teardown` hook when removing a worktree.
  Extend the existing per-repository `setup` (§4). On cleanup, remove links without deleting the shared directories they point to.
- **Overlapping changes across tasks** (§8). Warn when separate worktrees change the same repository path and link to both diffs.
- **Side questions** (§8). Ask an agent something beside its conversation, without interrupting its work or filling its context.
- **Start again from an earlier message** (§8). Correct a message and continue from there, with or without taking the code back.
- **Mid-thread handoff between agents / harnesses**: manual "Hand off to…" action that generates a structured handoff summary with pointers to the task's documents and notes, letting another harness or model take over mid-task when an agent is stuck.
- **Per-worktree dev server & visual evidence**: declare a `dev_server` command in `project.yaml` with automatic free `PORT` allocation, an "Open preview" button in the task, and an optional headless-browser screenshot MCP tool so agents can attach visual evidence to documents and artifacts (without embedding a WebView in GPUI).
  Detect listening ports and show which branch and worktree own each one. Open the matching URL in the external browser. Offer a component picker there to attach a selected element and screenshot to a draft correction. Stop only processes started for that preview.
- **"One writer" option on the current branch**.
- **Optional sandbox** for agents (container, restricted system account).

#### P3 — Expand access, reporting and reuse

- **Mobile and ntfy** (V1.2 scope above, §§12–13). Start with the LAN workflow and device pairing.
- **Resume conversations started outside HoneyPot** (§9). Take up a `claude` or `codex` conversation begun in a terminal, as a chat or as a draft task.
- **Remote service connection & remote access**: let the GPUI desktop app connect to a remote `honeypot-service` (via SSH tunnel or Tailscale, with connection profiles), alongside mobile remote access via Tailscale, self-signed local TLS, and web push.
- **Statistics per orchestration / agent / model** (§14).
- **Shared orchestration gallery & config pack import**: a public GitHub repository of ready-to-use agents and orchestrations ("standard feature", "bugfix with reproduction first", "adversarial review", "watch-ci"…), plus importing team/community packs (agents, skills, orchestrations) from a Git URL or shared folder.
- **Custom CLI harness**: a YAML-configurable harness for tools that do not speak ACP (OpenCode, Pi and any ACP agent are done, see §6).
- **Automatic triggering from tickets**.
- **Graphical orchestration editor**.

### Milestones (each milestone is usable on its own)
The desktop interface stays GPUI; the web page is only for the phone.
1. **Throwaway GPUI prototype** on Windows (live agent log + read-only diff view + simple kanban + Go/No-Go criteria §3) → validates the framework. **In parallel**: check whether `claude -p` draws on a separate quota (one hour of testing).
2. **Engine without interface**: versioned event journal, frozen config, fake harness, YAML orchestrations (6 step types, `on_reject` + `rollback`, `on_error`, `complete_step`, `until` evaluation after each step), artifacts, JSON schema + `honeypot validate`, scheduler (global + per-project limit, deadlock-free). Fully tested with the fake harness, driven by a small interactive CLI (which lets you answer `human_gate` and `ask_human` in the terminal).
3. **First real harness**: Claude Code connector + authenticated internal MCP (`ask_human`, permissions, `run_check`, documents, notes, messages, `submit_verdict`, `spawn_agent`) + isolated session directories **and** direct launch inside a repository (compare the quality of both) + git checkpoints + Windows Job Objects + `summary.md` report. → The engine becomes **usable for dogfooding** from this milestone through the CLI.
4. **GPUI desktop app**: kanban, inbox, `summary.md` + read-only diff view (+ "Open in IDE"), an agent's chat view, free chat, "Open in my editor" for the YAML files. → HoneyPot becomes usable daily in the GUI (and can be used to build itself).
5. **Codex**, per harness/account limits in the global scheduler, quota handling (pause / return detection / replacement), scheduled launch. → **End of V1.**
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
- **Concierge**: a small model can be confidently wrong. Measure the user / suggestion agreement rate before opening the `act` mode (§17).

## 17. Concierge

### One concierge per task
A task with several agents has its own concierge. It uses the definition `agents/concierge.yaml`, wakes for a few seconds, and remembers through a notebook in the task folder (`concierge.md`). It **sorts**, it does not work:

| Event | What it does |
|---|---|
| The user writes to the task, not to a named agent | Answers from the state of the task, or hands the message to the agent it concerns. Each message has its own outcome: one it does nothing with, or whose delivery failed, goes to the agent in charge, even when it handled the others. A message nobody took before the service stopped is handled again at the next start. |
| An agent asks the user a question (`ask_human`) | Answers **only with a source**, or leaves the question to the user. |
| A blocking rule triggers | Explains the blockage in the thread of the task. |

- **Source.** The description or success criteria, a document of the task, or something the user wrote. The concierge gives the passage word for word; the **service** checks that it exists, and refuses the answer otherwise. The thread shows the answer, its author and the passage.
- **The user is never blocked.** The question is visible at once, marked as being read by the concierge, and the user can answer it first. It is fully theirs after 2 minutes, or as soon as the concierge fails or passes.
- **It does not read conversations.** It gets a state computed by the service, with what was seen of each agent (running actions, wait, last check, last sign), and may read documents and results of agents. A stuck agent is the exception: the service adds a short excerpt of its log.
- **Not its business**: the questions of a document go to the user, not to it. It never sees a private note.
- **Never**: permissions, reviews, merges, deletions, new agents or runs. It is off on a task marked "external content".
- **Cost guards**: events grouped over 30 s (the user message and a question wake it at once), one wake-up at a time per task, 3 minutes and 10 messages per wake-up, `max_task_wakeups_per_day` for all tasks (200 by default, 0 = off). The message that wakes it up aims at 8,000 characters: old thread lines and a long description give way, and what is cut says so; news and what the user wrote never do. The settings page shows the tokens used today, and how many wake-ups nobody measured.
- **By itself.** Nobody has to turn it on: it is there as soon as a task has several agents at work, and its notes as soon as a batch changed something. Turned off, without an AI ready to run it, with the setting at 0, or on a task with one agent (which still gets its notes, below), messages go straight to the agent in charge and questions to the user.

### The logbook of a task
Every task has a logbook, one entry per **batch**: one request of the user, then the work that follows, until no agent of that request works any more. HoneyPot cuts the batches from the journals, never an AI.

- **Begins** with a launch, a message of the user while nobody works, a refusal in a review, or points sent while nobody works. A message during the work stays in the same batch; so does the answer to a question that had stopped the work.
- **Ends** when no agent of the request works, none waits for another one, and nothing moves for 30 s. Stopped by hand, by a quota, by an error or by the end of the service, it is "interrupted". A batch cut by the end of the service is closed at the next start, once.
- **Kept** only when something changed: a file written, an item closed, a document published, a point handled. A plain question makes no entry.
- **Files written by a command** count too: Git reads the worktrees when a batch begins and when it ends, and the difference is said as "at least". In a folder where the user works too, it counts only when an agent ran a command and nothing it said it wrote is known. When Git could not read them, the entry holds what the agents said they wrote.
- **Facts**, frozen at the end: files, tests, documents, points, items, agents. A fact is never written by an AI.

The concierge then writes a short **note** (done, left, to decide, where the task stands), also for a task with one agent. It reads an extract of 16,000 characters at most: the requests, the documents and items, the messages of the agents. It never reads the code, the output of the tools or the private comments of the user. The service removes every line with a number, a percentage or a file that the extract does not have, and every question that no agent asked. The user can correct the note; the concierge never writes over their text unless asked. Without a note, the entry shows the facts and the last words of the agent in charge.

Other **small jobs** work the same way, when the user asks: what happened since the last visit, what changed between two versions of a document, a long text cut into points, the text of a pull request. Each is one message without a tool, 60 s at most, with little thinking by default (`effort` of the agent file, else `low`), and counts in `max_task_wakeups_per_day`. They change no status, no evidence and no file; nothing waits for them. A task marked "external content" never has one.

The rest of this section describes the concierge of the whole installation: daily digest and alerts are done, the other parts are **[Later]**.

### The concierge of the whole installation

**Problem**: the user follows tasks, not agents (§8). But with 10 tasks in 4 projects, they still have to open each task to know where it stands, spot alone the one going in circles, and re-read the whole context before each answer. The reporter (§7) only sees one run; a supervisor only sees its task. Nobody sees **everything**.

**Principle**: the **concierge** is a single small agent, for the whole installation. It **sees** the state of all projects, it **talks** to the user, and it **proposes**; the user **decides**. It is an executive assistant: it prepares the files, it does not sign in place of the boss.

### Definition
- The concierge is a YAML agent like the others: `agents/concierge.yaml` in the root folder (harness + light model + instructions). It therefore stays neutral regarding the provider (Haiku, a small GPT model…).
- **Configurable harness and model**: `harness`, `model` and `effort` are chosen by hand in the YAML **or** from the Settings › Concierge page, which writes to this same file (§4, "Editing from the interface": validation before writing, no silent overwrite). All harnesses that can work without built-in tools are allowed: not Antigravity, which does not start without one, nor `acp`, whose tools HoneyPot cannot take away. The service refuses to start the concierge there, as a replacement too. The change applies at the **next wake-up**: a wake-up in progress keeps its harness and model.
- **Replacement**: the `fallback` field (§5) also works for the concierge. If its harness's quota is exhausted and it has no replacement, the concierge goes to `inform` mode without LLM until the quota returns (as for the daily budget).
- **Without a file, it works by itself.** Without `agents/concierge.yaml`, HoneyPot chooses: the first of Claude Code (model `haiku`), Codex, OpenCode and Pi that is installed, is not known to be signed out, and already runs an agent of the root folder or of a project (the tasks go to no other provider); one with quota left goes first. Nothing is written to the root folder. The digest of the day then comes only when at least two tasks worked since the last one; "Take stock" always works. On the Settings page, "Keep this choice" creates the file with the chosen harness and model, and default instructions supplied by HoneyPot: the digest is then daily.
- **Off** when the user turned it off (`concierge.enabled`), when its file has an error (HoneyPot never replaces it), or when no AI is ready. No concierge function then calls an LLM; the detection rules (below) still work.
- **No built-in tool**: it does not read repositories, does not run commands, does not write files. It only has the MCP tools of its role (`concierge`, dedicated session token, §10). `honeypot validate` refuses a `concierge` agent whose `tools.allow` is not empty. **On Codex**, which has no list of allowed tools, HoneyPot switches off its tools and the MCP servers of the person for the session, and gives it no place to work in. Depending on the model, the names of a few tools stay (`apply_patch`, the resources of the MCP servers of the session, a script without files or network, the time): none can read or write a file, run a command or reach the network. If Codex uses another built-in tool, or asks for a permission, the session ends with an error.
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
| `task_digest` | The detailed card of one task, with its runs, those started by agents included, and what was seen of each agent. |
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
- the time of the **daily digest** comes, or the user clicks "Take stock";
- the user asks it a question.

Cost guards:
- **Grouping**: events arriving within 30 s give a single wake-up.
- **One wake-up at a time.** The following events wait for the current wake-up to end.
- **Scheduler**: the concierge takes a slot of its harness in the global scheduler, with the **lowest priority**. A coding agent always goes before it.
- **Daily token budget** (`daily_token_budget`). Once the budget is used up, the concierge goes to `inform` mode without LLM: the rule alerts still arrive, without explanation. Its consumption is shown separately (§14).

### Blocking rules (no LLM)
The service itself detects signs of blockage, with simple rules and adjustable thresholds:
- **no progress**: a running agent has given no sign for N minutes (default 20). Each agent has its own clock: a busy agent does not hide a silent one. An agent known to wait (for the user, other agents, a slot, a quota…) is not stuck;
- **long action**: a tool of an agent has run for N minutes (same threshold). It may be fine: nothing is stopped;
- **repeated error**: the same tool or command error N times in the same step (default 3), even if other actions succeed in between (typical case: the agent fixes, reruns the tests, and the same test fails again);
- **going in circles**: an agent works and gets nowhere. The same check fails 3 times in a row, or it writes the same file 5 times with 2 failed checks in between, or its context is compacted twice without a result. A check that passes ends it. The alert gives the last tries; nothing is stopped. Dismissed, it comes back only after 3 new failures;
- **loop almost at maximum**: a loop (`max_iterations` ≥ 2) starts its **last allowed turn** without an `approved` verdict;
- **abnormal consumption**: a step exceeds N times the average consumption of that step in this project (default 3). *Waits for tokens consumed to be recorded in the journal (§14): not in the first version.*;
- **long human wait**: a decision has been waiting for more than N hours (default 4). It does not create a second card: the inbox item becomes "overdue" and a reminder notification goes out **once**.

A rule that triggers creates an **alert**: a "Stuck task" card in the inbox, with a notification. The alerts of one task share one card, each with its cause, its agent and its actions. The user can **dismiss** it: it disappears until the situation changes (e.g. the run progresses, then blocks again). The dismissal is journaled in the task journal. An alert disappears by itself when its cause disappears (the agent resumes, the run ends).

Thresholds are set in `settings.json`, `stall_alerts` block (`enabled`, `no_progress_minutes`, `repeated_error_count`, `loop_near_max`, `goes_in_circles`, `human_wait_hours`), **independent of the concierge**: the rules work without it. If the concierge is active, it reads the alert with the card and adds an explanation; it can also dismiss it as "no worry" (e.g. a normal long compilation): the alert stays visible, but without notification.

### What it produces
1. **The daily digest**: a short text at the top of Home, every day at the chosen time (default 9 am) and on the "Take stock" button. Example: "Since last night: 3 tasks finished (2 PRs ready). 2 decisions are waiting for you, one for 6 h. *PDF export* is going in circles: same test error 4 times. Codex is paused until 2 pm." Each sentence links to the task concerned.
2. **Alerts**: a "Stuck task" card in the inbox, with the rule triggered, the concierge's explanation and buttons that already exist elsewhere (Open, Send a message to the agent, Cancel the run). The concierge presses none of these buttons.
3. **Notes on decisions**: on each inbox item (agent question, `ask_human`, loop at maximum, step failure, review), a **concierge note** is shown above: the context in 3 lines, the options, the **recommendation** with its reason, and a confidence level (low / medium / high). The "Take this answer" button fills in the answer; the user reads it and sends it. For a **permission**, the note only explains what the command does and what it risks: never a recommendation.
4. **Task drafts**: the user writes a vague idea ("the PDF cuts the tables"). The concierge proposes the project, a title, a description, success criteria and an orchestration. The button opens the new-task dialog pre-filled; the user reviews and saves (same path as the chat's "Create a task", §9).
5. **Answers to questions**: an "Ask the concierge" panel (e.g. "Where is the website at?", "What failed last night?"). It only answers from the cards and artifacts: it does not see the code.

### Autonomy levels
`autonomy` setting, on the machine, and restrictable per project:
- **`inform`**: daily digest, alerts, answers to questions. No notes on decisions.
- **`suggest`** (default): `inform` + notes on decisions + task drafts. The user always decides.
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
- **Prompt injection**: the concierge reads texts written by agents, and tasks that sometimes come from a public ticket. Its instructions treat these texts as **data**, never as orders. The real guard is elsewhere: its only possible effects are notes shown to the user and the closed list of the `act` mode, checked by the service (not by the model).
- `act` is refused by the MCP server if the mode is not `act`, if the action is not ticked, or if the target does not meet the condition (e.g. `retry_transient` on a test error, or already restarted once).
- General switch "Turn off the concierge" in the settings and in the Home bar.

### Storage
- The concierge lives in the **data folder**, never in the root folder: `<data>/concierge/events.jsonl` (wake-ups, daily digests, alerts, actions, consumption) and `<data>/concierge/notebook.md` (notebook).
- A note on a project's decision is written **only once**, in **that project's** journal (`ConciergeNoteAdded` event, with the targeted inbox item). An `act` action too (with the actor `concierge`). No line in two files.
- When the user answers a decision that had a note, the answer event says whether the answer **follows** the recommendation. This gives the **agreement rate** per decision type and per model (§14, statistics).

### Settings
- Machine (`settings.json`, `concierge` block): `max_task_wakeups_per_day` (concierge of a task), `autonomy`, `act_actions`, `digest_time`, `daily_token_budget`. The thresholds of the blocking rules are in the `stall_alerts` block (see "Blocking rules").
- Project (`project.yaml`, `concierge` block): can only **restrict** (e.g. `autonomy: inform` on a sensitive project, or `enabled: false`). Never widen.
- The agent itself (harness, model, effort, replacement, instructions): `agents/concierge.yaml`, editable by hand or from the Settings › Concierge page. A single concierge for the whole installation: a project cannot change its harness or model.

### Interface
- **Home**: the daily digest at the top, collapsible, with the date it was produced and the "Take stock" button.
- **Since your last visit**: see §8. It works with the concierge turned off.
- **Current decisions [Later]**. Show live counts from the filtered Board (§8) separately from the dated digest. A decision answered after publication disappears from the queue even if the earlier digest mentions it. Offer direct access to the queue and completed results.
- **Inbox**: the concierge's note above each decision, with "Take this answer"; the "Stuck task" alerts.
- **"Ask the concierge" panel**: a question field and the answers, modeled on the free chat (§9).
- **Task activity**: the concierge's actions, with their icon and reason.
- **Settings**: a Concierge page: enable / turn off, **harness and model** (lists, as when creating a chat, §9), effort (the levels of that model), replacement, level, actions, digest time, budget, thresholds, today's consumption. An "Open in my editor" link opens `agents/concierge.yaml` for the instructions.
- **Mobile [V1.2]**: the Board is the first view, with the daily digest as a card above it.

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
