# HoneyPot local API v1

The service listens on `127.0.0.1:7420` (`--port`, `HONEYPOT_PORT`). Everything is JSON.

## Authentication

Every route under `/api/v1` requires `Authorization: Bearer <token>`. The token is created at the
first start in the data folder (`api-token`, see `DataLayout::api_token_file`). Only `GET /health`
is public. WebSocket upgrades may pass `?token=<token>` instead (browsers cannot set headers);
on any other request the query token is ignored. A WebSocket `Origin` that is not
`localhost` / `127.0.0.1` / `[::1]` is refused (403); clients without `Origin` pass.

## Errors

Non-2xx answers carry `{"error": {"code": "<stable code>", "message": "<English text>"}}`.
Clients translate the `code`. Statuses: 400 `bad_request`, 401 (empty body), 403
`forbidden_origin`, 404 `unknown_*`, 409 conflicts (`task_blocked`, `execution_active`,
`not_running`, `project_busy`, `config_conflict`, `config_exists`, `config_in_use`,
`repo_inside_project`), 422 invalid input (`empty_title`, `dependency_cycle`,
`wrong_answer_kind`, `unknown_repo`, `invalid_orchestration`, `invalid_artifact_name`,
`start_failed`, `invalid`, `invalid_config`, `invalid_name`, `unknown_template`), 500 `internal`.
Root folder edits also return 404 `config_not_found` and `unknown_rule`.

Human messages and chats add: 404 `unknown_agent`, `unknown_chat`, `unknown_attachment`;
409 `agent_not_running`; 413 `image_too_large` (over 5 MB); 415 `image_type_unsupported`
(not png, jpeg, gif or webp); 422 `empty_message`, `too_many_images` (over 4),
`images_unsupported` (the harness takes no images), `harness_required`.

## Routes (prefix `/api/v1`)

### Service
| Method | Path | Notes |
|---|---|---|
| GET | `/info` | version, data folder, root folder |
| GET | `/status` | version, projects, live executions, diagnostics counts, `startup` report (snapshots used, executions marked interrupted) |

### Projects
| Method | Path | Notes |
|---|---|---|
| GET | `/projects` | projects of the root folder and added ones: `id, name, home_dir, added, in_catalog, repos, tasks` |
| POST | `/projects` | `{"id": "<folder under projects/>"}`; 201 when added, 200 if already; 404 if not in the root folder. With `{"id"?, "config": {..project.yaml..}}`: creates the project in the root folder, then adds it |
| DELETE | `/projects/{project}?files=true` | removes from the active list (data kept); 409 if executions are running. `files=true` also deletes `projects/<p>/` (never the repositories) |

### Catalog (root folder)
| Method | Path | Notes |
|---|---|---|
| GET | `/catalog/agents?project=` | `name, scope (root/project), path, definition` |
| GET | `/catalog/orchestrations?project=` | same |
| GET | `/catalog/diagnostics?lang=en\|fr` | `{has_errors, diagnostics: [{severity, path, key, args, message}]}` |
| POST | `/catalog/reload` | forces a reload (the root folder is also watched with `notify`, 300 ms debounce) |

A reload only affects executions started afterwards: running ones keep their frozen configuration.

### Editing the root folder

The app creates and edits projects, `AGENTS.md`, agents, orchestrations and learned permissions;
the YAML files stay the source of truth. Reads return a `hash`; writes send it back (409
`config_conflict` with `current_hash` when the file changed); invalid content is refused with 422
`invalid_config` and `diagnostics` (`{severity, key, args, message, path, line?, column?}`).

| Method | Path | Notes |
|---|---|---|
| GET / PUT | `/projects/{p}/config` | `{id, path, hash, text, config, prompt}` / `{hash, config}` or `{hash, text}` (YAML as typed, comments kept) |
| PUT | `/projects/{p}/prompt` | `{hash\|null, text}`: writes `AGENTS.md` |
| GET | `/projects/{p}/repos/status` | `[{name, path, exists, git, branch, dirty, ahead, behind}]` |
| GET | `/projects/{p}/learned-permissions` | `{project: {path, rules}, agents: [{name, project, path, rules}]}` |
| DELETE | `/projects/{p}/learned-permissions/{category}?agent=&pattern=` | revokes a learned rule |
| POST | `/catalog/agents` | `{project?, name?, definition \| template \| from, from_project?}` -> 201 |
| GET / PUT / DELETE | `/catalog/agents/{name}?project=` | `{.., hash, text, definition, used_by}` / `{hash, definition}` / `?force=&hash=` (409 `config_in_use` with `used_by`) |
| GET | `/catalog/agents/{name}/used-by?project=` | `[{kind, name, project, path}]` |
| POST | `/catalog/orchestrations` | `{project?, text \| template, name, agent? \| from, name}` -> 201 |
| GET / PUT / DELETE | `/catalog/orchestrations/{name}?project=` | as agents; PUT takes `{hash, text}` (raw YAML) |
| GET | `/catalog/orchestrations/{name}/used-by?project=` | other orchestrations' `use:` |
| POST | `/catalog/validate-orchestration` | `{project?, name?, text}` -> `{valid, diagnostics}`, writes nothing |

The full contract is at the top of `src/api/config.rs`. Every write is followed by
`catalog_reloaded` and `config_changed` (`kind, name, project, path, exists`). An "always allow"
answer (`allow_always_project` / `allow_always_agent`) is written into `project.yaml` or the agent
file the same way.

### Tasks and kanban
A task stands on its own: it is linked to zero, one or several projects, the first one being its
main project. The `/tasks` routes reach any task; the `/projects/{p}/tasks` routes only the tasks
linked to `p`.

| Method | Path | Notes |
|---|---|---|
| GET | `/tasks` | every task, whatever its projects |
| POST | `/tasks` | `{projects?: [id], title, description?, success_criteria?, ticket_url?}` -> 201 task view |
| GET / PATCH | `/tasks/{t}` | as `/projects/{p}/tasks/{t}` |
| PUT | `/tasks/{t}/projects` | `{projects: [id]}` replaces the linked projects, main one first -> task view |
| GET | `/tasks/{t}/deletion` | what deleting the task would destroy: `{token, needs_confirmation, running, at_risk: [{execution, repo, kind: uncommitted_files\|unmerged_commits\|unreadable, target, count}], pull_requests, files}` |
| DELETE | `/tasks/{t}?confirm=<token>` | stops its runs, then removes its worktrees, branches, hidden references and folder -> 200 `{resources, leftover}` (`leftover`: what could not be removed). Without the token of the current preview, when `needs_confirmation`: 409 `deletion_unconfirmed`, with the preview in `error.preview`. A deletion cut by a crash resumes at start-up |
| GET | `/projects/{p}/tasks` | list of task views (`id, project, project_name, title, ...`; `project_name` is the `name` of `project.yaml`, `null` when the project left the root folder) |
| POST | `/projects/{p}/tasks` | `{title, description?, success_criteria?, ticket_url?}` -> 201 task view |
| GET | `/projects/{p}/tasks/{t}` | task view with `executions` |
| PATCH | `/projects/{p}/tasks/{t}` | `{title?, description?, success_criteria?}` |
| DELETE | `/projects/{p}/tasks/{t}` | as `DELETE /tasks/{t}`: the whole task goes, not only its link to `p` |
| POST | `/projects/{p}/tasks/{t}/attachments?name=` | image pasted into the description: body = raw bytes, `Content-Type` `image/png`, `image/jpeg`, `image/gif` or `image/webp` (else 415), max 20 MiB (413 `attachment_too_large`). `name` optional: base name, anything outside `[A-Za-z0-9._-]` becomes `-`, the extension must match the type (else 400 `invalid_attachment_name`); default `capture-<n>.<ext>`, smallest free `n`. Existing name -> 409 `attachment_exists`; closed task -> 409 `task_closed`. 201 `{id, file, media_type, size, path}` where `path` is `attachments/<file>`, the link to put in the Markdown |
| GET | `/projects/{p}/tasks/{t}/attachments` | `{attachments: [{id, file, media_type, size, path, referenced}]}`, by file name; `referenced`: the description contains `path` |
| GET | `/projects/{p}/tasks/{t}/attachments/{file}` | the image, with its content type |
| DELETE | `/projects/{p}/tasks/{t}/attachments/{file}` | 204; 404 `unknown_attachment`; 409 `task_closed` |
| PUT / DELETE | `/projects/{p}/tasks/{t}/dependencies/{d}` | "t waits for d"; cycles refused |
| GET | `/projects/{p}/kanban` | `{project, columns: [{column, tasks}]}`, the 9 columns in order: `todo, in_progress, waiting_answer, to_review, done, failed, cancelled, paused_quota, interrupted` |
| GET | `/kanban` | same, all added projects (`project: null`) |

Task view: `id, project` (the main one, `null` without project), `projects` (all of them, main one first), `title, description, success_criteria, ticket_url, external_content,
depends_on, blocked, column, latest_execution, status, created_at, updated_at, todo_rank,
scheduled`. In each column, tasks with a `todo_rank` come first (in that order), then the others by
creation date. A paused execution (`status: paused`) stays in `in_progress`.

Task attachments are plain files in the `files/` folder of the task's own folder (the folder
is the list; nothing is journaled, no WebSocket frame). Deleting the task deletes them. When an
execution starts, and before each agent step, the engine copies them to `attachments/` next to
`task.md` and adds one line about them to `task.md` (a task without attachments gets the same
`task.md` as before).

Workstream fields of the task view (§8 "Workstreams"): `parent` (only on a workstream:
`{project, task, found, title, project_name, key?, start}`, `found: false` when the parent is gone)
and `workstreams` (only on a parent: `{total, family, counts: {family: n}, open_now}`, `family` being
the most urgent of `your_turn, problem, runs, waiting, done`). A task whose own run is done but that
has `open_now > 0` (`now` workstreams not final) stays in `in_progress`. `POST .../close` answers 409
`workstream_active` while a workstream runs.

### Workstreams (§8 "Workstreams")
| Method | Path | Notes |
|---|---|---|
| GET | `/projects/{p}/tasks/{t}/workstreams` | `{project, task, brief, workstreams: [summary]}` (`brief` as in the task view, `null` without workstream) |
| POST | `/projects/{p}/tasks/{t}/workstreams` | the human adds a workstream: `{project, title, description?, success_criteria?, key?, start?: "now"\|"after_parent"}` -> 201 summary. Not bound by `delegate_to`; launched like any task (no approval asked). 409 `nested_workstream`, `workstream_key_used`; 422 `empty_title` |
| GET | `/projects/{p}/tasks/{t}/workstream-questions` | questions of the agents of the task's workstreams, oldest first: `[{project, task, task_title, execution, request, agent, question, asked_at, escalated, escalation_note, answer, answered_by, answered_at}]`; `escalated`: `null` (with the supervisor), `supervisor`, `timeout`, `no_supervisor`; `answered_by: null` with an `answer` = the human |
| POST | `/projects/{p}/tasks/{t}/workstream-message` | `{text}` on a workstream: written to its running agents (`read_messages`) and journaled in its task (to correct an answer, add an instruction); 409 `not_a_workstream`, `workstream_not_running`; 422 `empty_text` |
| POST | `/projects/{p}/tasks/{t}/launch/approve` | approves the launch an agent asked for; optional body `{orchestration?, mode?, repos?}` (default: the proposed orchestration, else the project's `default_orchestration`) -> 201 summary; 409 `no_launch_request`, 422 `orchestration_required` |
| POST | `/projects/{p}/tasks/{t}/launch/refuse` | optional body `{reason?}` (sent to the parent supervisor) -> summary; 409 `no_launch_request` |

Workstream summary: `{project, task, key, title, start, available, family, status, execution, end,
closed, launch_pending, steps_done, steps_total, current_step, last_activity, pending_decisions,
pull_requests, consumes_parent_branch, summary_path, outputs, last_progress: {agent, note, at}, questions: [{id, agent,
question, asked_at, escalated, answer, answered_by}]}`. `end` (`done, failed, cancelled, refused`)
is set once the workstream is final; `available: false` when its project left HoneyPot.
`consumes_parent_branch`: the workstream got the parent's branches in its context, so its PR is
merged after the parent's. The parent's `summary.md` carries a deterministic, engine-written section
(between `<!-- honeypot:workstreams:begin/end -->`) listing each workstream: title, project, final
state, PR links, merge-order note; the virtual artifact `workstreams.md` holds the same report.
On `POST /executions/{id}/resume` of an interrupted parent run, its supervisors get the current
state of the workstreams in their prompt, and pending question timeouts are re-armed at start-up
(a question whose time ran out goes to the human at once). The old `max_workstreams` setting is
ignored: workstreams are not limited per task.
`pending_decisions` counts the decisions waiting for the human (a question still with the
supervisor is not one; a pending launch is).

### Planning of the `To do` column
| Method | Path | Notes |
|---|---|---|
| GET | `/projects/{p}/todo-order` | `{project, tasks}`: the order set by the human (drag and drop) |
| PUT | `/projects/{p}/todo-order` | `{tasks: [ids]}`, first = highest priority; tasks left out go after them; 404 `unknown_task` |
| PUT | `/projects/{p}/tasks/{t}/schedule` | `{at: RFC 3339, orchestration, mode?, repos?}`: launch at that time (replaces a previous plan); 404 `unknown_orchestration`, 409 `execution_active`; task view |
| DELETE | `/projects/{p}/tasks/{t}/schedule` | cancels the plan (no-op without one); task view |

A planned launch is `scheduled: {at, orchestration, mode, repos, scheduled_at}` in the task view.
The service checks every 2 seconds: a due plan starts like `POST .../executions`, then disappears
(`launch_unscheduled` in the project journal). A task blocked by a dependency, or still running,
keeps its plan and starts later; any other refusal drops the plan with its reason. Starting the
task by hand also drops its plan.

### Executions
| Method | Path | Notes |
|---|---|---|
| POST | `/projects/{p}/tasks/{t}/executions` | `{orchestration, mode?: "worktree"\|"current_branch", repos?: [names]}`; freezes the configuration; 201 execution view |
| GET | `/projects/{p}/tasks/{t}/executions` | executions of the task |
| GET | `/executions/{e}` | execution view: `status, reason, live, steps, pending, artifacts, checkpoints, ...` (rebuilt from its journal when not live) |
| POST | `/executions/{e}/cancel` | optional body `{cancel_workstreams?: bool}` (default `false`): also cancels the running workstreams of the task; 409 `not_running` when it already ended |
| GET | `/executions/{e}/events?from=` | durable journal events from a seq |
| GET | `/executions/{e}/artifacts` | artifacts, plus the virtual `execution.diff` |
| GET | `/executions/{e}/artifacts/{name}` | raw text |
| GET | `/executions/{e}/diff` | diff of the execution (computed with git) |

The execution view also has `workspace: {mode, repos: [{name, branch, workdir}]}` (`null` for
journals written before it was recorded), `rewinds: [{to, forced, seq, rewound_at}]` and
`running_steps` (live executions: the steps running now, innermost last). Each step of `steps` is
`{state, reason, updated_at, started_at, ended_at}`: `started_at` is when its current run began
(`null` while queued, or skipped without running), `ended_at` when it ended (`null` while it runs
or waits), both from the journal timestamps.

### Execution control (§8)
| Method | Path | Notes |
|---|---|---|
| POST | `/executions/{e}/pause` | agent turns already running finish; no step, agent or retry starts until `resume`; `status: paused`; idempotent; execution view |
| POST | `/executions/{e}/resume` | goes on where it stopped; execution view |
| POST | `/executions/{e}/steps/cancel` | optional body `{step?}` (default: innermost running step); stops its agents, withdraws its pending requests (`requests_withdrawn`), and the step fails "cancelled by the human" then follows its `on_error` (§7); `{step, execution}`; 409 `step_not_running` |
| POST | `/executions/{e}/rewind` | `{step, force?}`: go back before `step` (an agent step of a running step list): its git checkpoint is restored (safety ref kept) and it runs again from there; journaled as `rewound`, earlier events stay; 409 `no_checkpoint`, `rewind_unreachable`, `rollback_blocked` (other executions share the current branch: send `force: true`). The execution view may carry `warnings: ["workstreams_not_cancelled"]` (i18n `api.warning.*`): workstreams of the task are never rolled back |
| GET | `/executions/{e}/scratchpad` | the execution's scratchpad, as text (empty if none) |
| GET | `/executions/{e}/agents` | `{execution, live, agents: [{id, name, step, role, status, repo, parent, harness, last_activity_at}]}` (the cockpit lanes; `last_activity_at` is the time of the agent's latest journal event: message, tool call or result, turn end, error, status change; from memory while live, else rebuilt from the journal: `agent_registered` + `agent_status_changed` events; agents left queued/running there are reported `failed`) |
| GET | `/harnesses` | `{total_limit, running, harnesses: [{quota, harness, account, running, waiting, queued, limit, paused}]}`: use of each harness by the global scheduler. `?check=true` adds `health: [{harness, program, installed, path, version, logged_in}]` (PATH lookup, `--version`, credentials file; no LLM call; cached 30 s; `logged_in: null` = cannot tell) |

Control actions on an execution that ended answer 409 `not_running`. Cancel and rewind are applied
by the execution's own task: the answer can come before their events.

### Machine settings and service control
| Method | Path | Notes |
|---|---|---|
| GET | `/settings` | `{settings, active_root, root_source, data_dir, restart_required}`. `settings` is `settings.json` of the data folder: `{version, root, language, notifications: {approval, question, review, finished}, harness_limits: {total, per_harness: {"claude": 4, "codex/work": 2}}, long_wait_minutes}`. `root_source`: `override` (`--root` / `HONEYPOT_ROOT`, the file cannot change it) or `settings`. `restart_required`: the saved root differs from the loaded one |
| PUT | `/settings` | the whole `settings` object; limits and the long-wait delay apply at once; same view; 422 `invalid_language`, `unknown_harness`, `invalid_limit`, `invalid_long_wait`, `invalid_root` (not absolute), `root_not_found` |
| POST | `/shutdown` | stops the service cleanly (snapshots written); `{stopping: true}`. The desktop app uses it to restart on another root folder |

### Agent sessions as a chat (§6 "Mode chat")
| Method | Path | Notes |
|---|---|---|
| GET | `/executions/{e}/sessions` | agents that had a session: `agent` (id, `dev-1`), `name`, `step`, `harness`, `model`, `started_at`, `last_activity`, `messages`, `live` |
| GET | `/executions/{e}/sessions/{agent}/transcript` | `{agent, live, entries}`, folded from the journal |
| POST | `/executions/{e}/sessions/{agent}/messages` | message body (below) -> 201 `{id, delivery, attachments}`; 409 `agent_not_running` when the agent has no running session |
| GET | `/executions/{e}/attachments/{file}` | an image of a message, with its media type |

`live` is `null` when the agent is not running, otherwise `{busy, accepts_images,
queues_mid_turn}`. `queues_mid_turn: true` means a message written during a turn waits for the
turn end (`delivery: "next_turn"`); otherwise the harness reads it at once (`"immediate"`).

Message body (up to 32 MB): `{"text": "...", "images": [{"media_type": "image/png", "data":
"<base64>"}]}`; text or at least one image; at most 4 images of 5 MB each. Images are stored
in the data folder (`attachments/<message>-<n>.<ext>` next to the journal), never in the journal.

Transcript entries: `{seq, ts, kind, ...}` with `kind` one of `session_started {step, name,
harness, model}`, `agent_message {text}`, `tool_call {call_id, tool, input, output, is_error}`,
`permission {request, tool, input, decision}` (`decision: null` while pending),
`human_message {id, text, attachments: [{id, media_type, size, file}], delivery, delivered}`,
`turn_completed`, `error {message}`.

### Free chats (§9)
| Method | Path | Notes |
|---|---|---|
| GET | `/projects/{p}/chats` | chats of the project, most recent activity first |
| POST | `/projects/{p}/chats` | `{harness?, model?, agent?, title?}` -> 201 chat view; harness and model default to the `chat` agent's, 422 `harness_required` without one |
| GET | `/chats/{c}` | chat view plus `home` (the project's home folder) and `entries` (transcript) |
| POST | `/chats/{c}/messages` | message body -> 201 `{id, delivery, attachments}`; starts the session, or resumes it |
| POST | `/chats/{c}/requests/{request}/answer` | `{"decision": "allow_once"\|"allow_always_project"\|"allow_always_agent"\|"deny"}` -> 204 |
| POST | `/chats/{c}/stop` | stops the session (204); the next message resumes it |
| GET | `/chats/{c}/attachments/{file}` | an image of a message |

Chat view: `id, project, harness, model, agent, title, created_at, last_activity, messages,
live`; an untitled chat takes the first line of its first message as `title`. The session runs in the project's home folder with the repositories as additional
directories, on their current branch, under the permission policy of the `chat` agent (project
rules applied). Its journal is `chats/<id>/events.jsonl` (same events as an execution agent,
step and agent `chat`).

### Inbox (decisions waiting for a human)
| Method | Path | Notes |
|---|---|---|
| GET | `/inbox` | `{items: [{request, kind, prompt, agent, tool, input, execution, project, task, task_title, project_name, parent?}], proposals, launches}`; kinds: `review, question, ask_human, ask_parent, loop_max, step_failure, permission`. `parent` (a parent link, as in the task view) is set on the items of a workstream: show them under the parent task, labelled with `project_name` · `agent`. An `ask_parent` item appears only once escalated to the human (supervisor, timeout or no supervisor). `launches: [{project, project_name, task, title, orchestration, feedback, requested_at, parent}]`: workstream launches waiting for approval |
| POST | `/inbox/{request}/answer` | the execution is found from the request |
| POST | `/executions/{e}/requests/{request}/answer` | same, execution known |
| POST | `/proposals/{id}/accept` / `dismiss` | tasks proposed by agents (kept in memory only) |

Answer bodies: human requests take `{"kind": "approve", "comment"?}`, `{"kind": "reject", "feedback"}`,
`{"kind": "reply", "text"}`, `{"kind": "retry"}`, `{"kind": "skip"}`, `{"kind": "abort"}`;
permission requests take `{"decision": "allow_once"|"allow_always_project"|"allow_always_agent"|"deny"}`. A mismatch is 422
`wrong_answer_kind`.

## WebSocket `GET /api/v1/events`

Query: `execution=<id>`, `task=<id>` and/or `project=<id>` filter the stream, `chat=<id>` keeps
only that chat's events; `since=<seq>` (with `execution`)
first replays the execution's durable events from that seq; `task_since=<seq>` (with `task`) and
`project_since=<seq>` (with `project`) do the same for the task and project journals. Events are subscribed to before the journals are read and
deduplicated by seq: nothing is lost or repeated.

Text frames, tagged by `type`:
- Engine events, as is: `journal` (`execution`, `envelope {v, seq, ts, event}`), `delta` (ephemeral
  streamed text: `execution, step, agent, text`), `notification`, `task_proposed`.
- Service frames: `hello`, `project_event` (`project`, `envelope`), `global_event`,
  `task_event` (`task`, `projects`, `envelope`: a durable event of a task journal),
  `task_deleted` (`task`, `projects`: the task and its folder are gone),
  `chat_event` (`project`, `chat`, `envelope`: a durable event of a chat journal),
  `workstream_changed` (`parent_project, parent_task, project, task, execution?, cause`: a
  workstream changed; sent to streams filtered on either project, never to chat streams),
  `catalog_reloaded` (`errors`, `warnings`), `config_changed` (`kind, name, project, path,
  exists`: the app wrote a root folder file), `lagged` (`skipped`): the client was too slow and
  deltas were dropped; durable events can be re-read with the catch-up parameters.

## Journals

The service is the single writer of the global, project and task journals (one event per line, append
only). Snapshots are written every 200 events per journal and at clean shutdown (3 kept). At start,
states are restored from the latest snapshot plus the journal tail, and executions left unfinished
are marked `interrupted`.
