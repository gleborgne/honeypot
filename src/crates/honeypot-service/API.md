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
409 `agent_not_running`, `nobody_to_write_to`; 413 `image_too_large` (over 5 MB); 415 `image_type_unsupported`
(not png, jpeg, gif or webp); 422 `empty_message`, `too_many_images` (over 4),
`images_unsupported` (the harness takes no images), `harness_required`.

The logbook and the small jobs add: 404 `unknown_batch`; 409 `edited_by_human`, `empty_logbook`,
`concierge_unavailable` (with `reason`); 422 `text_too_long`.

Conversation commands add: 409 `no_turn` (nothing to stop), `message_delivered` (the agent already
has it, or it was taken back); 422 `not_supported` (see `controls`), `invalid_setting`. The sign-in
adds: 409 `sign_in_running`, `sign_in_external`, `no_sign_in`; 422 `sign_in_unsupported`,
`invalid_code`; 500 `sign_in_failed`.

Results and documents add: 404 `unknown_execution`, `unknown_document_version`, `unknown_question`,
`unknown_try`, `unknown_note`, `unknown_orphan`; 409 `answer_delivered` (the author already has the answer),
`question_changed` (the question is not the one whose `mark` came with the answer), `try_changed` (the same, by its `text`),
`answer_message` (a waiting message that carries an answer: change the answer, not the message),
`nobody_to_write_to`, `message_delivered`, `stale_points`, `too_many_notes` (500 in a task);
422 `invalid_answer`, `invalid_try_answer`, `invalid_reaction`.

The review by an agent and the roles add: 404 `no_review`; 409 `agent_working`, `review_running`,
`no_review_running`, `nothing_to_review`, `no_last_batch`, `no_reviewer`, `reviewer_tools`, `review_gone`,
`review_changed` (the review the user had before them is not the last one any more), `review_over` (a review
that was cut is never resumed: ask another one),
`remarks_handled`, `open_points`; 422 `invalid_remarks`, `invalid_role_model`.

The tickets add: 404 `unknown_ticket_account`; 409 `ticket_account_exists`, `ticket_site_failed` (`message`:
what `gh` or `az` said, to show as it is); 422 `invalid_ticket_address`, `invalid_ticket_link`.

Points and private drafts add: 404 `unknown_point`, `unknown_private_point`; 409 `point_received` (an agent
already read it: drop it, or write another one), `stale_points` (it is not where the caller thinks any
more), `nobody_at_work`, `nothing_open`, `nothing_to_restore`, `nothing_to_judge`, `review_stops`,
`draft_changed` (with the draft as it is now in `error.draft`), `too_many_points` (500 private points in
a task); 422 `empty_point`, `invalid_points` (none, one named twice, or an unknown one), `invalid_place`,
`draft_too_long` (20,000 characters a text, 500 comments).

Runs, tasks and the root folder add: 404 `unknown_project`, `unknown_artifact`, `unknown_item`,
`unknown_proposal`, `unknown_account`; 409 `agent_talking` (an agent of the task answers the user:
its folders stay), `recipe_changed` (the `revision` sent is not the recipe any more), `plan_changed`
(the steps left out are not those confirmed), `diff_gone`, `not_interrupted`, `workspace_gone`,
`document_refused`, `partly_sent` (the images of a message left, not its text), `points_message`
(the waiting message carries points: change them there); 422 `cannot_finish` (a step is certain to
fail: `error.step`, `missing`, `repo?`), `engine_of_recipe`, `invalid_harness`, `invalid_model`, `invalid_agent`,
`invalid_body`, `invalid_document`, `resume_failed`.

The concierge adds: 404 `concierge_missing`; 409 `concierge_disabled`, `concierge_busy`,
`concierge_exists`; 429 `concierge_budget_exhausted`.

## Routes (prefix `/api/v1`)

### Service
| Method | Path | Notes |
|---|---|---|
| GET | `/info` | `version`, `api` (version of this API: a client of another machine checks it is its own), `machine` (`id`, `name`, `os`; the id never changes, `machine.json` of the data folder), `data_dir`, `root` |
| GET | `/status` | version, projects, live executions, diagnostics counts, `startup` report (snapshots used, executions marked interrupted) |

### Projects
| Method | Path | Notes |
|---|---|---|
| GET | `/projects` | projects of the root folder and added ones: `id, name, home_dir, added, in_catalog, repos, tasks` |
| POST | `/projects` | `{"id": "<folder under projects/>"}`; 201 when added, 200 if already; 404 if not in the root folder. With `{"id"?, "config": {..project.yaml..}}`: creates the project in the root folder, then adds it |
| DELETE | `/projects/{project}?files=true` | removes from the active list (data kept); 409 if executions are running. `files=true` also deletes `projects/<p>/` (never the repositories) |

### Sheet of a project (§9)
Everything is under `/projects/{p}`. A change made here is followed by the frame `project_sheet_changed`. A change answers 204 unless said otherwise.

| Method | Path | Notes |
|---|---|---|
| GET | `/overview` | `description`, `repos` (`name, path, host, branch`), `week` (the share of the project in each harness, 7 days), `next` |
| GET | `/memory` | `facts`, `proposals`, `files` |
| POST | `/memory/facts` | `{text}`: a fact of the user -> 201, the fact |
| PUT / DELETE | `/memory/facts/{fact}` | `{text}` / removes it |
| POST | `/memory/proposals/{id}/keep` | `{text?}`: with other words when given |
| POST | `/memory/proposals/{id}/refuse`, `/restore` | refuses it, and undoes that |
| POST | `/memory/files?name=` | the bytes of the file, 20 MB at most -> 201, the file |
| DELETE | `/memory/files/{file}` | |
| GET | `/pulls` | `rules`, `pulls` (open), `past` (`[{task, number, url, title, branch, target, end: merged\|closed, at}]`: over, kept as long as their task; no `end` when the site did not say), `read_at`, `error` (the last reading of the site failed) |
| POST | `/pulls/refresh` | asks the site now -> as `GET` |
| PUT | `/pulls/rules` | `{fix_tests, fix_remarks}`: what the agents repair without a click |
| POST | `/pulls/repair` | `{url}`: gives what is wrong to the agent of the task |
| GET | `/repeats` | `repeats` (the tasks that come back), `resume_on_reset` |
| POST | `/repeats` | `{title, description, success_criteria, orchestration, time}` -> 201 `{id}` |
| PUT / DELETE | `/repeats/{id}` | the same body / removes it, the tasks it made stay |
| POST | `/repeats/{id}/pause`, `/resume`, `/start` | `start` makes the task now -> `{task}` |
| GET | `/conversation` | `chat` (read with `/chats/{c}`), `started_at`, `cards`, `news` |
| POST / DELETE | `/conversation` | starts it / starts over: the next message opens another one, the old one stays among the chats |
| POST | `/conversation/cards/{card}/accept` | `{launch?: "<recipe or agent>"}`: does what the card says |
| POST | `/conversation/cards/{card}/dismiss` | |

`PUT /settings/resume-on-reset` `{on}`: whether paused work goes on when the quota is back, for the whole machine.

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

### Groups of projects
The projects are arranged in a tree of groups; a group can hold groups. The tree (`{groups: {<id>: {name,
parent}}, placed: {<project>: <group>}}`) says where each project is; a project without a place is at the
top. Two groups may have the same name.

| Method | Path | Notes |
|---|---|---|
| GET | `/groups` | the tree |
| POST | `/groups` | `{name, parent?, projects?: [id]}` -> 201 `{id}`; 422 `empty_name`, 404 `unknown_group` |
| PATCH | `/groups/{g}` | `{name}` -> the tree |
| PUT | `/groups/{g}/place` | `{group: id\|null}`: moves the group (`null`: to the top) -> the tree; 422 `group_cycle` when it would go inside itself |
| PUT | `/projects/{p}/place` | `{group: id\|null}`: moves the project -> the tree |
| DELETE | `/groups/{g}` | undoes the group: what it held goes up one level, and the tasks linked to it stay linked to the projects they covered -> what was undone |
| POST | `/groups/restore` | the answer of the `DELETE`, as is: puts everything back -> the tree; 409 `group_exists` |

### Tasks and kanban
A task stands on its own: it is linked to zero, one or several projects and groups. It covers its own
projects, then every project inside its groups, as the tree is now; the first one is its main project. The `/tasks` routes reach any task; the `/projects/{p}/tasks` routes only the tasks
that cover `p`. Every `/projects/{p}/tasks/{t}/…` route below (`dependencies`, `attachments`, `close`,
`reopen`, `executions`, `schedule`) also exists as `/tasks/{t}/…`. A run takes the configuration of
the project of the path, else of the main project: without any (an empty group too), 422 `project_required`.

| Method | Path | Notes |
|---|---|---|
| GET | `/tasks` | every task, whatever its projects |
| POST | `/tasks` | `{projects?: [id], groups?: [id], title, description?, success_criteria?, ticket_url?, external_content?}` -> 201 task view. `external_content`: the description was imported from the ticket (spec §5) |
| GET / PATCH | `/tasks/{t}` | as `/projects/{p}/tasks/{t}` |
| PUT | `/tasks/{t}/projects` | `{projects: [id], groups?: [id]}` replaces the linked projects, main one first, and the linked groups -> task view |
| | `/tasks/{t}/points…`, `/private-points…`, `/review-draft` | see "Human points" and "Private drafts" |
| POST | `/tasks/{t}/snooze`, `/tasks/{t}/unsnooze` | puts the task aside, or takes it back -> task view, with `snoozed_at`. Nothing stops in it. It comes back by itself when the user acts on it: an answer, a message, points sent, a new run, a resume. Snoozing a closed task reopens it. |
| GET | `/tasks/{t}/deletion` | what deleting the task would destroy: `{token, needs_confirmation, running, at_risk: [{execution, repo, kind: uncommitted_files\|unmerged_commits\|unreadable, target, count}], pull_requests, files}` |
| DELETE | `/tasks/{t}?confirm=<token>` | stops its runs, then removes its worktrees, branches, hidden references and folder -> 200 `{resources, leftover}` (`leftover`: what could not be removed). Without the token of the current preview, when `needs_confirmation`: 409 `deletion_unconfirmed`, with the preview in `error.preview`. A deletion cut by a crash resumes at start-up |
| GET | `/tasks/{t}/documents` | documents of the task, last changed first: `[{name, kind: audit\|plan\|report\|other, title, summary, version, author, updated_by, created_at, updated_at, counts: {total, todo, doing, done, verified, dropped}, open_questions, read_version}]` (`open_questions`: how many wait for an answer; `read_version`: the last version the user read, or `null`). An actor (`author`…) is `{by: human, live: false}` or `{by: agent, execution, agent, name?, label?, live}` |
| GET | `/tasks/{t}/documents/{name}?version=n` | the same, with `text` (Markdown), `shown_version` and `items: [{id, title, severity, status, agent, done_by, log: [{at, by, status?, text?}], updated_at, section}]` (`section`: what the text says about the item, or `null`) and `questions` (see "Results and questions"). With `version`, the title, summary, `updated_by`, `updated_at`, `counts` and `items` are those of the moment that version was published (`version` stays the number of the last one), and `tracking: {counts, items}` says where the items stand today; without it, `tracking` is absent. 404 `unknown_document`, `unknown_document_version` |
| PUT | `/tasks/{t}/documents/{name}` | the user writes: `{content, title?, summary?, kind?, based_on?}`; `title` is needed for a new document, `based_on` (the version that was edited) for an existing one, else 409 `document_changed` with `error.current_version`; answers the document |
| POST | `/tasks/{t}/documents/{name}/items/{item}` | the user decides: `{status, note?}` (`note` needed for `dropped`: 422 `note_required`) -> `{delivered_to, document}`. The note of an item reopened or dropped is sent to the agent in charge |
| POST | `/tasks/{t}/documents/{name}/items/{item}/comments` | `{text}` -> `{delivered_to, document}`; `delivered_to`: the agent in charge, else the nearest one above it that still works, else the author; `null` when nobody works any more |
| GET | `/tasks/{t}/thread?limit=n` | the conversation of the task over all its runs, oldest first: `{entries, total, recipient}`; `recipient`: the agent `{execution, agent}` that gets a message written to the task now, `null` when nobody works. `limit` keeps the last entries, and always what waits for the user |
| GET | `/tasks/{t}/agents` | the agents of every run, oldest run first: a list of what `/executions/{e}/agents` answers |
| POST | `/tasks/{t}/messages` | message body (as for agent sessions) plus `to?: {execution, agent}` -> 201 `{to, answered?, delivery, attachments}`. Without `to`, the concierge of the task sorts it when it attends (`concierge: true` in the thread, no images): `to` is `null` in the response. Otherwise it goes to the agent in charge (the root agent of the latest run of the user that still works); 409 `nobody_to_write_to`. When that agent waits on its own question, the text is the answer, and `answered` is the request |
| GET | `/tasks/{t}/notes` | notes of the agents: `[{topic, updated_at, text}]` |
| | `/tasks/{t}/places...`, `/tasks/{t}/files` | see "Places of a task" |
| GET | `/projects/{p}/tasks` | list of task views (`id, project, project_name, title, ...`; `project_name` is the `name` of `project.yaml`, `null` when the project left the root folder; `documents: {count, items}` counts them; `progress: {done, total, current}` comes from the items of the plans, else from the steps of the active run, else `null`) |
| POST | `/projects/{p}/tasks` | `{title, description?, success_criteria?, ticket_url?}` -> 201 task view |
| GET | `/projects/{p}/tasks/{t}` | task view with `executions` |
| PATCH | `/projects/{p}/tasks/{t}` | `{title?, description?, success_criteria?}` |
| DELETE | `/projects/{p}/tasks/{t}` | as `DELETE /tasks/{t}`: the whole task goes, not only its link to `p` |
| POST | `/projects/{p}/tasks/{t}/attachments?name=` | a file attached to the task (pasted image, spec, `.pdf`, `.docx`...): body = raw bytes, max 20 MiB (413 `attachment_too_large`), empty body -> 400 `empty_attachment`. `name` is cleaned: base name, anything outside `[A-Za-z0-9._-]` becomes `-`; leading or final dot, `..`, over 200 characters or a Windows device name (`con`, `nul.txt`, `com1`...) -> 400 `invalid_attachment_name`. With `Content-Type` `image/png`, `image/jpeg`, `image/gif` or `image/webp`: the extension must match the type (same 400); `name` optional, default `capture-<n>.<ext>`, smallest free `n`. With any other `Content-Type` or none: `name` required, no extension needed, image extensions (`png, jpg, jpeg, gif, webp`) refused (same 400); `media_type` comes from the extension: `text/markdown` (md), `text/plain` (txt), `text/csv` (csv), `application/json` (json), `application/pdf` (pdf), else `application/octet-stream`. Existing name -> 409 `attachment_exists`. 201 `{id, file, media_type, size, path}` where `path` is `attachments/<file>`, the link to put in the Markdown |
| GET | `/projects/{p}/tasks/{t}/attachments` | `{attachments: [{id, file, media_type, size, path, referenced}]}`, by file name; `referenced`: the description shows it, or something that keeps it from being deleted. Every regular file of the folder whose name does not start with a dot |
| GET | `/projects/{p}/tasks/{t}/attachments/{file}` | the file, with its media type; anything but an image also gets `X-Content-Type-Options: nosniff` and `Content-Disposition: attachment`; 404 `unknown_attachment` (also for a name with a path separator, `..` or a leading dot) |
| DELETE | `/projects/{p}/tasks/{t}/attachments/{file}` | 204; 404 `unknown_attachment`; 409 `attachment_in_point`: a text of the user still shows it (a point, also one taken back; a note on an answer; a private point; the review draft; a private note) |
| POST | `/tasks/{t}/close` | closes the task and frees its folders. 409 `execution_active` while a run is live, unless `?stop=true`: what runs stops first, and what waits for the user is dropped |
| POST | `/tasks/{t}/approve-and-close` | `{request}`: approves the review that ends the run (`last_step: true` in the inbox), waits for the end of the run, then answers as `close`. 409 `steps_left` (nothing approved), `execution_active`, or `still_finishing` (approved, not closed yet: send it again). With points still open: "Guided review" |
| PUT / DELETE | `/projects/{p}/tasks/{t}/dependencies/{d}` | "t waits for d"; cycles refused |
| GET | `/projects/{p}/kanban` | `{project, columns: [{column, tasks}]}`, the 9 columns in order: `todo, in_progress, waiting_answer, to_review, done, failed, cancelled, paused_quota, interrupted` |
| GET | `/kanban` | same, all added projects (`project: null`) |

Task view: `id, project` (the main one, `null` without project), `projects` (all those it covers, main one first),
`own_projects` (linked one by one), `groups` and `group_names` (linked groups), `title, description, success_criteria, ticket_url, external_content,
depends_on, blocked, column, latest_execution, status, created_at, updated_at, ended_at, todo_rank,
scheduled, closed_at, documents, document_names, branches, progress, agents, worktrees, doing, glance, agent_review`. `agent_review`: see "A review by an agent"; `agents`: how many work now (those
waiting for an answer count); `worktrees`: how many the task still holds; `doing`: `{execution, agent,
text}`, the current step told by an agent, the one in charge first, else `null`. `glance`: see "The glance of a task"; `document_names`: `[{name, title, published_at}]` (last
publication); `updated_at`: the last change of the task, or the end of the run that says where it stands when it came
later; `ended_at`: that end alone, `null` while the run goes on; `branches`: every branch its
runs worked on, also once it is closed (what the app searches a task by). In each column, tasks with a `todo_rank` come first (in that order), then the others by
creation date. A paused execution (`status: paused`) stays in `in_progress`.

Closing a task changes its place on the board. Its points, attachments, documents and available files
remain editable. A successful launch, including a new conversation, a scheduled launch or a review
requested by the user, reopens it automatically. Failed validation leaves it closed.

Thread entries: `{id, ts, kind, ...}` with `kind` one of `task_created`, `task_closed`,
`task_reopened`, `run_started {execution, orchestration, origin}`, `run_ended {execution, status,
reason}`, `message {from, to, text, attachments, delivered}` (`from`: `{by: human}` or `{by:
concierge}`; `to`: `null` when it is written to the task or by the concierge to the user), `agent_message {from, text}` (its answer to the user, or the last word of an agent
in charge), `question {execution, request, step, agent, ask, prompt, options, answer: {answer, by,
source, at}, withdrawn}`, `permission {execution, request, agent, tool, input}` (only while it
waits), `document {name, document_kind, title, summary, version, by}` (latest version only),
`proposal {proposal, from, title, description, resolution: open|accepted|dismissed, accepted_as}`.
The `source` of an answer of the concierge is `{from: description|document|human, document?, quote}`.
The thread also has `concierge` (a concierge sorts the messages of this task) and `held`
(`{request: until}`: questions it reads now; the user may answer them all the same).
Tool calls and what agents say while they work are in the transcripts only. A message is journaled
once, in the run of the agent that gets it.

Task attachments are plain files in the `files/` folder of the task's own folder (the folder
is the list; nothing is journaled, no WebSocket frame). Deleting the task deletes them. When an
execution starts, and before each agent step, the engine copies them to `attachments/` next to
`task.md` and adds one line about them to `task.md` (a task without attachments gets the same
`task.md` as before).

Several runs may work on a task at the same time. `latest_execution` is the run started **by the
human** that says where the task stands: one that waits for them, else one that works, else one that
is paused or queued, else the latest; the most recent wins between equals. `status` (and `column`) is its status, or
the one of a run below it that waits for the user while it works. A finished run keeps its `status`
while one of its agents answers the user, but `column` is then `in_progress`. In `executions`, a run that an agent
started carries `origin: {execution, agent, key, title}` (§8 "Runs started by agents").

### The glance of a task

`glance`, in the lists and in the detail: facts and dates, no sentence of HoneyPot. What nobody knows
is `null` or absent.

- `lead`: `{execution, id, label}`, the agent that stands for the task; `action`: `{tool, activity,
  target?, purpose?, started_at}`, what it does now.
- `said`: `{text, execution, agent, label, at}`, the last full sentence of an agent, 200 characters
  at most.
- `tests`: `{passed, count, failed, name, at, source: declared|recognised, changes_since}`, the last
  tests that ended. `changes_since`: files written after them; above 0, the result is old. A command
  that hides its exit status (`|| true`, `; echo`, a pipe) gives a result only when its output says it.
- `plans`: `[{kind: plan|audit|report|agent|recipe, owner, owner_label, done, doing, total, added,
  current}]`, the measure of the task first; never added up. `owner`: the document, the agent or the
  recipe.
- `points`: `{todo, doing, to_check, closed, next: [{id, number, text}]}`. `number` is the one of
  the point for life; three at most in `next`. `todo` counts those no agent works on
  (`available`, `sent`, `to_resume`), `doing` and `to_check` the states of that name, `closed` the good and the
  dropped ones. Private points count nowhere.
- `files`: `{count, exact, at}`. `exact: true`: counted with Git, in the background, 2 s after the last
  action. `false`: what the agents said they wrote, so "at least".
- `agents`: `[{execution, id, label, status, wait, wait_for, action, since}]`, 8 at most;
  `more_agents` counts the others.
- `facts`: `[{at, kind, ...}]`, 5 at most, latest first: `tests_passed {count}`, `tests_failed
  {failed}`, `point_done {number, text}`, `document_published {name, title}`, `step_done {text}`.

### The team of a task

| Method | Path | Answer |
|---|---|---|
| GET | `/tasks/{t}/team-proposal` | the team HoneyPot offers for the plan, or `null` |
| POST | `/tasks/{t}/team-proposal` | `{start: true, parts?: [{id, model}], document?, version?, seen?, device?}` or `{start: false, document?, version?, seen?, device?}` -> 201 `{execution}`. When it also approves the run that wrote the plan, 409 `open_points` `{open_points}` and 409 `hand_edits` as at its own review: nothing starts. `seen`: the `revision` of that review; with a `device`, 409 `code_changed` when it is missing or is no longer that of now |
| GET | `/tasks/{t}/team?execution=` | the agents of a run; without `execution`, the last run with several agents; `null` when there is none |
| POST | `/tasks/{t}/team/{agent}` | `{action: restart\|let_supervisor\|without_it, execution?, request?, device?}` -> 204. `supervisor` stands for the agent that leads |
| POST | `/tasks/{t}/team/supervisor/restart` | `{execution?, request?, device?}` -> 204 |
| GET | `/tasks/{t}/team/versions?request=` | the two versions of a file to settle |
| GET | `/tasks/{t}/team/versions?execution=&repo=&path=[&left=&right=]` | two copies of a shared file, to read only |
| POST | `/tasks/{t}/team/versions` | `{request, action: left\|right\|say\|unite\|united, text?, device?}` -> `null`, or `{file}` for `unite` |

**The offer.** `{document, version, title, supervisor, parts: [{id, title, items: [{id, number, title}],
files, agent}], fallbacks, cost}`; `supervisor` and `agent` are `{profile, harness, model}`: the model of the
roles `chief` and `developer`. `fallbacks` (absent when empty): `{role, wanted, reason}` for a role that cannot
run on what was chosen; `tool_limits`: the tools of the agent are limited for another harness. It exists when at least 2
parts of the last plan remain, each with its files, and no agent works (or the run waits at the end of its
planning; while the review of any other run waits, no team is offered). `cost` is `null` when unknown, which is always the case today. `parts` of the answer holds
only the models that were changed. `start: false` starts one agent at once. Either answer is
remembered: the question comes back only for a later version of the plan. The lists of tasks give the number
of parts in `glance.team_offered`. Refused: 409 `no_team_proposal`, 409 `team_plan_changed` (`document` or `version` is not
the one offered any more), 422 `unknown_part`.

**The team.** `{execution, planned, over, started_at, now, supervisor, without_supervisor, agents, shared,
versions}`.

- `agents`: `{id, label, agent, leads, parent, worktree, status, done, total, current, spans, hand_back,
  down}`. `done` and `total` count its items of the plans.
- `spans`: `{state: working|waiting|done|failed, reason?, on?, from, to}`, 200 at most. `to: null`: still
  so. A lane that ended closes with a `done` or `failed` span without length. `on`: ids of the agents it
  waits for.
- `hand_back`: `{at, done, left, risks, files, more_files, tests}`, what the agent said (3 lines each at most)
  and what HoneyPot saw. Empty fields are absent.
- `down`: `{reason, at, choice, chosen_at, choices, request, remaining}`. `choices` is empty once the user
  chose, and while the run is interrupted. The supervisor has only `restart` and `without_it`.
- `shared`: `{repo, path, agents, same_copy, told_at, united}`: files several agents write, both were told.
- `versions`: `{request, repo, path, left, right, alone, found_at, open, choice, chosen_at}`, the files Git
  could not unite. `alone`: no supervisor leads any more.

Refused: 404 `no_team`, 404 `unknown_agent`, 409 `agent_not_down` (no such choice waits, or
`request` is not the `down.request` that waits now: it went down again since), 409 `not_running`.

**Two versions.** `{execution, repo, path, request, left, right, can_choose, can_say, can_unite, choice}`; a
side is `{agent, label, said, text, added: [{from, to}], binary, cut}`. `added` are the lines of `text` that
the version both come from does not have. `text` is `null` when that side has no such file or it is not
text, and is cut (`cut: true`) at 400,000 bytes. `say` needs a supervisor (409 `nobody_to_tell`), `unite` needs
that nobody leads (409 `supervisor_unites`): it writes the file with both versions between Git's marks, outside
the repository, and answers where. `united` takes it back: 422 `versions_not_united` while a mark remains,
409 `nothing_to_unite` before `unite`. 409 `cannot_unite` when a side is not text. 404 `unknown_versions`: no such file.

### The logbook of a task

A batch of work: one request of the user, then the work that follows, until no agent of that request
works any more and nothing moves for 30 s. The service writes it down when something changed: a file,
an item, a document or a point. A plain question makes no entry. Files written by a command count too,
seen with Git: `files` is then "at least" (`exact: false`).

| Method | Path | Notes |
|---|---|---|
| GET | `/tasks/{t}/logbook` | `{entries, more, standing, writing, note_unavailable}`. `entries`: the last 50, latest last; `more`: how many older ones are not given; `standing`: `{text, by, at, batch}`, where the task stands, in the words of the last note; `writing`: the batches whose note is being written; `note_unavailable`: why no note can be written now (a reason below), else `null` |
| PUT | `/tasks/{t}/logbook/{batch}` | `{done, left?, decide?, now?}`: the user writes the note, at most 20 lines of 500 characters in a part -> the entry. 404 `unknown_batch`, 422 `invalid` |
| POST | `/tasks/{t}/logbook/{batch}/redo` | `{force?}`: the concierge writes the note again -> the entry. 409 `edited_by_human` when the user wrote it, unless `force: true`; 409 `concierge_unavailable` |

An entry: `{batch, number, asked, started_at, ended_at, outcome, facts, last_words, note}`.

- `outcome`: `ended`, or `interrupted` (stopped by hand, a quota, an error, the end of the service).
- `asked`: the requests of the user, 10 at most (the first one and the latest), 500 characters each.
- `facts`: what HoneyPot observed, never written by an AI: `files` and `tests` as in the glance,
  `documents: [{name, version, kind, title}]`, `points: [number]`, `items: [{document, count}]` (those
  that were closed), `agents: [name]`, `orphans: [path]`.
- `last_words`: the last message of the agent in charge, as `said` in the glance, 500 characters.
- `note`: `{done, left, decide, now, by: {by: concierge|human}, at}`, or `null`. It is an opinion: show
  who wrote it. The concierge writes it in the background, once.

`task_event` announces an entry and its note (`batch_closed`, `batch_noted`); `task_glance_changed`,
that a note begins or ends.

### Results and questions

Which document is the result of which run is decided here only (`result_for`), never by a client.

| Method | Path | Notes |
|---|---|---|
| GET | `/tasks/{t}/result?execution=&version=` | the result of a run (the latest one of the user by default): see below. 404 `unknown_execution`, `unknown_document_version` |
| GET | `/tasks/{t}/documents/{d}/versions` | every version, last first: `[{version, at, by, kind, title, summary, execution, step, code}]` (`code`: the commit or tree the document speaks of) |
| POST | `/tasks/{t}/documents/{d}/read` | `{version}`: the user read it. 204; never goes back. 404 `unknown_document_version` |
| GET | `/tasks/{t}/questions` | the questions of all the documents, open ones first: `[{document, title, ...question}]`. `talk: {with, at}`: the user wrote to its agent since, and is no longer asked; it leaves when that message is taken back, or when the author asks again |
| POST | `/tasks/{t}/documents/{d}/questions/{q}/answer` | `{option, mark?}` or `{text, mark?}`; answers the document. `mark`: the one of the question the user saw; 409 `question_changed` when the question is not that one any more, and nothing is written. Without it, nothing is compared. It goes to the author at its next turn, else it is kept until an agent takes it. Until then the same route changes it; after, 409 `answer_delivered`. 404 `unknown_question`, 422 `invalid_answer` |
| GET | `/tries` | what only the user can try, still open, over all the tasks, last asked first: `[{task, task_title, document, id, place, text, asked_at}]`. `place`: `phone`, `computer` or `other` |
| POST | `/tasks/{t}/documents/{d}/tries/{id}/answer` | `{verdict: ok\|ko\|null, note?, text?}` → `{point}`. `ko` adds a point to the task, whose number is `point`; `note` (4,000 characters at most) goes with it. `null` undoes the answer, and takes the point back unless an agent already has it. `text`: the words the user saw; 409 `try_changed` when they are others. 404 `unknown_try`, 422 `invalid_try_answer` |
| POST | `/tasks/{t}/documents/{d}/reactions` | `{kind: note\|ask\|review\|point, version, quote, text?}`: `quote` 2,000 characters at most, `text` 4,000, needed for `ask`. 201 `{made, can_undo, number?, to?}`; `made`: `{kind: note, id}`, `{kind: message, execution, agent, id}` or `{kind: point, id}` |
| POST | `/tasks/{t}/reactions/undo` | the `made` of a reaction: removes it while it is unsent. 204; 409 `message_delivered`, `stale_points`; 404 `unknown_note` |
| GET | `/tasks/{t}/private-notes` | the private notes of the user, last first |
| DELETE | `/tasks/{t}/private-notes/{id}` | 204; 404 `unknown_note` |
| GET | `/tasks/{t}/orphans?execution=` | the `.md` files the agents of a run wrote and did not publish |
| POST | `/tasks/{t}/orphans/publish` | `{path, execution?}`: publishes a copy, the file stays. 201 `{name, version}`; 404 `unknown_orphan` |
| POST | `/tasks/{t}/orphans/ignore` | `{path, execution?}`: never proposed again. 204; 404 `unknown_orphan` |

- A result: `{target: {task, execution, version}, work: correction|analysis|plan|audit|screen|failure,
  status, document, said, files, tests, points, questions: {open, answered}, stale, failure, author,
  read_version, orphans?}`. `document`: `{name, version, last_version, kind, title, summary, at, by,
  execution, code}` or `null`. `stale`: how many files of code were surely written after the document, `null`
  without one. `failure`: `{step, reason, checkpoint}`. `orphans` is there once the run is finished.
- A question: `{id, text, why, options: [{id, label}], recommended, version, asked_at, mark, answer}`;
  `mark` is short and changes with what the user reads of it (text and options): send it with the answer.
  `answer`: `{option, text, by, at, state, to, can_change}` or `null`. `state`: `kept` (no agent to
  take it), `waiting` (sent, not read yet), `delivered`, `removed` (taken back: answer again).
- A private note is in no journal: no agent, no concierge and no prompt ever gets it.

### The visit mark

What happened after `mark` is new, in the app and on the phone alike; in a task of `opened`, only what
happened after it was opened. Kept in `visit.json`; at the first start the mark is now.

| Method | Path | Notes |
|---|---|---|
| GET | `/visit` | `{mark, present_at, opened: {task: at}, read: {"task/document": version}}` |
| POST | `/visit/present` | an app or a phone is in view: to send every minute. After 30 minutes without it, the mark first moves to the old `present_at`. Same view |
| POST | `/visit/seen` | the user saw everything: the mark is now. Same view plus `old_mark` |
| PUT | `/visit` | `{mark}`: takes an older mark back (undo). One ahead of now becomes now. Same view |
| POST | `/tasks/{t}/opened` | 204; 404 `unknown_task` |

### Human points

| Method | Path | Notes |
|---|---|---|
| GET | `/tasks/{t}/points` | the points, in the order of the user: `[point]`, the same as `points` of the task view |
| POST | `/tasks/{t}/points` | `{text, review?, place?, replaces?}` -> 201 point. `review`: it leaves by itself with the next correction request, as with `points/promise`. `replaces`: the same as `PATCH`, for older clients |
| PATCH | `/tasks/{t}/points/{id}` | `{text, review?, place?}` -> point, until an agent read it: a message on its way then carries the new text. After: 409 `point_received` |
| DELETE | `/tasks/{t}/points/{id}` | 204: as if it was never asked, until an agent read it. After: 409 `point_received`, drop it instead |
| POST | `/tasks/{t}/points/{id}/take-back` | 204: a `sent` point leaves its message and is `available` again |
| POST | `/tasks/{t}/points/{id}/drop` | `{reason?}` -> 204, whoever has it. An agent at work on it is told to stop |
| POST | `/tasks/{t}/points/{id}/restore` | undoes the last deletion, drop or opinion -> point |
| POST | `/tasks/{t}/points/{id}/judge` | `{good, note?, seen?}` -> point, once an agent answered. `good: false` puts it back to `to_resume` with the note; no agent starts. `seen`: the version of the work the user had before them; the service fills it in for a `good` without a usable one. A version the service never showed for this task is not kept. 409 `stale_points`: another answer came while the code was read |
| PUT | `/tasks/{t}/points/order` | `{ids}` -> 204: these first, the others after them as they were |
| PUT | `/tasks/{t}/points/promise` | `{ids, to: next_batch\|review\|null}` -> 204: they leave by themselves with the next launch or message (`next_batch`) or with the next correction request (`review`); `null` cancels |
| GET | `/tasks/{t}/points/route` | who would get points sent now: `{to: {execution, agent, label}, when: now\|end_of_turn}`, or `null` when nobody works |
| POST | `/tasks/{t}/points/send` | `{ids, to?: {execution, agent}}` -> the same view. Without `to`, the agent in charge. 409 `nobody_at_work`: launch instead |
| POST | `/tasks/{t}/points/to-task` | `{ids, title?}` -> 201 `{task}`: a new task on the same projects gets them, with their place; here they are dropped with `moved_to` |
| POST | `/tasks/{t}/points/review` | `{request, points?: [id], comment?, seen?, message?, comments?, documents?, draft?, device?}` submits the selected points, those promised to the review, and the global and line comments as one correction request. Without `points`: every point of the run the user wants done again. Without `comment`, the agents read `message` and `comments`. All of it leaves or nothing does. 204; 422 `invalid_points` when there is nothing to correct |

A point: `{id, number, created_at, text, review, submitted, item, state, place?, promised?, rounds?,
moved_to?, came_from?, remark?, undo?}`. `came_from`: the point of the other task it was moved from. `remark`: `{review, id}`, the remark of a reviewer it was made from. `id` is the sequence of the addition in the task journal; the sequence of each edit
is another name of it, listed in `item.aliases`, and every route accepts any of them. `number` is the one
the user reads: it never changes and is never given again. Saving points changes neither the original
request, the status of the task nor its runs.

- `state`, worked out by the service, the same word for every screen: `available`, `sent` (HoneyPot has
  it, no agent read it), `doing`, `to_check` (an agent answered), `to_resume` (the user wants it done
  again, or its agent stopped without an answer), `good`, `dropped`. A client groups and counts with it,
  never with the fields below. A service older than this one sends none.
- `rounds`: `[{execution, agent, message, sent_at, received_at, worker, started_at, answer, opinion}]`, one
  for each time it was given to an agent. A new round never changes the answer of an earlier one.
- `place`: where it was written, tagged by `kind`: `code {repo?, path, revision?, side: old|new, lines:
  {start, end}, excerpt}`, `message {entry, excerpt}`, `document {name, version, section?, excerpt}`,
  `terminal {excerpt}`. The agent reads it before the text.
- The general routes of the documents do not know the document `task-points` (404): these routes are the
  only ones by which the user changes a point.

The optional `points` array on an execution start selects pending IDs for that run only; those promised to the next batch leave with it. A review submission targets the named pending request. If rejecting would cancel the run, the service returns `review_stops` and leaves the decision open. Both operations check the selected revisions under the task lock. A selection with a point that was sent or handled meanwhile, or named twice, returns `stale_points`. The service journals what it is about to send before it acts: after a stop in between, it looks for the run or the answer at start, marks the points sent when it finds it, and gives them back otherwise. It never sends them again by itself. A submitted point remains readable.

Images use task attachments. Names beginning with `hp-point-` are reserved for these captures. Only runs whose instructions or feedback reference a capture receive it.

### Private drafts

What the user writes for themselves, in `private/` of the folder of the task. It is in no journal, no
count, no prompt, no tool of an agent, no search, and not in the task view. Deleting the task deletes it.

| Method | Path | Notes |
|---|---|---|
| GET | `/tasks/{t}/private-points` | `[{id, at, text, place?}]` |
| POST | `/tasks/{t}/private-points` | `{text, place?}` -> 201, the private point |
| PUT | `/tasks/{t}/private-points/{id}` | `{text, place?}` -> the private point; 404 `unknown_private_point`, also once it is shared |
| DELETE | `/tasks/{t}/private-points/{id}` | 204; 404 `unknown_private_point`, also once it is shared |
| POST | `/tasks/{t}/private-points/{id}/share` | `{review?}` -> 201 point: it becomes a point of the task, with a number, and leaves the private ones |
| GET | `/tasks/{t}/review-draft` | `{revision, at?, request?, message, comments}`: the correction request being written; revision 0 when there is none |
| PUT | `/tasks/{t}/review-draft` | the draft, with the `revision` it was read at -> the draft with its new one. 409 `draft_changed` when another screen saved meanwhile |
| DELETE | `/tasks/{t}/review-draft?revision=` | empties it, with the same check -> the empty draft |

### Places of a task
A place is one directory where the task works: the repository of a linked project, or a repository
in a worktree of the task (`tasks/<task>/worktrees/<name>/<repo>`). `{place}` is its opaque and
stable `id`; anything that is not a place of this task is 404 `unknown_place`. `path` is relative to
the place, with `/`: absolute paths, `..`, drive prefixes, `.git` and links that lead out of the
place are 422 `invalid_path`.

| Method | Path | Notes |
|---|---|---|
| GET | `/tasks/{t}/places` | `{places: [{id, kind: project\|worktree, name, project, path, git}]}`, linked projects first; those that exist. `git` is `null` without git, else `{branch, main, files: [{path, change: added\|modified\|deleted\|renamed\|conflicted, added, removed}], commits: [{id, short, title, author, at, pushed}], unpushed, pushed, to_merge, behind_main, has_remote, agents: [{execution, agent}], error}`. `main`: the default branch of the remote, else `main` or `master`. `commits`: those `main` (local or remote) does not have, 50 at most; on `main`, those not pushed (none without a remote). `error`: what git said when it failed there |
| GET | `/tasks/{t}/places/{place}/folder?path=` | `{entries: [{name, path, is_dir, ignored}]}`, folders first, never `.git`; without `path`, the top; 404 `unknown_folder` |
| GET | `/tasks/{t}/places/{place}/file?path=` | `{kind: text, text}`, `{kind: binary}`, `{kind: too_large, size}` (over 2 MiB) or `{kind: missing}` |
| PUT | `/tasks/{t}/places/{place}/file?path=` | `{was, text}`: replaces the text of a file that exists, when it still holds `was` (what the client read). 409 `file_changed` (written, removed, or not UTF-8), `file_unreadable`; 422 `file_not_text` (over 2 MiB, or a NUL character) |
| GET | `/tasks/{t}/places/{place}/diff?path=` | `text/plain` unified diff of one file: its content now against the commit where the branch left `main`; on `main`, against the last commit. Empty when nothing changed |
| GET | `/tasks/{t}/files?query=` | `{files: [{place, path}]}` over all the places, 200 at most: the files whose path contains `query`, whatever the case; ignored files left out |
| POST | `/tasks/{t}/places/{place}/commit` | `{message}`: commits everything (`git add -A`) with the git identity of the user; hooks run. 422 `empty_message`; 409 `nothing_to_commit`, `no_git_identity`, `conflicted_files` (`error.files`), `commit_refused` (the message holds what git or the hook said), `git_timeout` (10 min) |
| POST | `/tasks/{t}/places/{place}/push` | the current branch, under its name, followed from then on; never forced, never asks for a password. 409 `detached_head`, `no_remote`, `push_rejected`, `push_failed`, `git_timeout` (2 min) |
| POST | `/tasks/{t}/places/{place}/merge` | the branch into `main`, in the directory where `main` is checked out, else without touching any directory -> `{kind: up_to_date}`, `{kind: merged, commit}` or `{kind: conflict, files}` (nothing changed then). 409 `on_main`, `no_main`, `detached_head`, `uncommitted_changes`, `target_dirty` (`error.path`), `no_git_identity` |

The three actions and the `PUT` also work on available folders of closed tasks and send a `places_changed`
frame. The actions answer 409 `not_a_repository` in a folder without git, and `git_failed` when git
fails otherwise.

### Planning of the `To do` column
| Method | Path | Notes |
|---|---|---|
| GET | `/projects/{p}/todo-order` | `{project, tasks}`: the order set by the user (drag and drop) |
| PUT | `/todo-order` | `{tasks: [ids]}` over every project -> 204 |
| PUT | `/projects/{p}/todo-order` | `{tasks: [ids]}`, first = highest priority; tasks left out go after them; 404 `unknown_task` |
| PUT | `/projects/{p}/tasks/{t}/schedule` | `{at: RFC 3339, orchestration, mode?, repos?, code?, agent_review?}`: launch at that time (replaces a previous plan); 404 `unknown_orchestration`; `code` as for `executions`, brought now; task view |
| DELETE | `/projects/{p}/tasks/{t}/schedule` | cancels the plan (no-op without one); task view |

A planned launch is `scheduled: {at, orchestration, mode, repos, code, scheduled_at}` in the task view.
The service checks every 2 seconds: a due plan starts like `POST .../executions`, then disappears
(`launch_unscheduled` in the project journal). A task blocked by a dependency keeps its plan
and starts later; any other refusal drops the plan with its reason. Starting the
task by hand also drops its plan.

### Code between machines
No code goes from one machine to another. Each service says what git knows of its own copies, the
app compares, one side pushes to the online repository and the other fetches from it.

| Method | Path | Notes |
|---|---|---|
| GET | `/origins` | `[{project, repos: [{name, origin}]}]` for the added projects. `origin`: `github.com/acme/app`, the same on every machine whatever the way to reach it, without user or token; `null` without an online repository, or for a folder. Compare without capitals |
| POST | `/code` | `{projects: [ids], orchestration, repos?: [names], again?}`: the copies a launch would work in -> `{repos: [copy]}`. `again`: ask the online repositories even if they answered less than 45 s ago |
| POST | `/code/here` | `{origins: [{origin, copy?}], projects?: [ids], again?}`: the copies this machine has of the same online repositories, one at most for each -> `{repos: [copy]}`. `projects`: where to look first. `copy`: the commit another machine is on, for `missing` |
| POST | `/code/push` | `{project, repo, branch, commit}`: puts the branch online up to `commit`, nothing newer, whatever is checked out; never forced -> `{}`. 404 `unknown_repo`; 409 `code_not_found` (the branch no longer has it), and the refusals of `places/{place}/push` |

A copy: `{project, name, origin, online: {state: reached} | {state: refused, why} | {state: none},
main, branch, head: commit, branches: [{name, online: commit, here, local: commit, commits, ahead,
behind}], changed_files, missing}`; a commit: `{id, title, at}`. `local` is told when it is not where
`online` is; `commits` are those only this copy has, 20 at most, `ahead` counts them all.
`changed_files` never leave the machine. `missing`: how many commits of the usual branch the other
copy does not have, `null` when nobody can tell.

`code` of a launch: the service fetches each commit that is not there yet, then the worktree starts
from it. The repositories left out start from what their copy is on. 422 `code_needs_worktree`,
`unknown_repo`; 409 `code_not_found`, `fetch_failed`, `git_timeout` (`error.repo`).

### Executions
| Method | Path | Notes |
|---|---|---|
| POST | `/launch-preview` | `{projects: [ids], orchestration, harness?, mode?, repos?}` (the task may not exist yet): what that launch would do, nothing starts -> `{steps, repos: [{name, branch, commit}], problems, end, paused, quotas: [{quota, agents}]}`. `problems`: the steps certain to fail (empty: it can start); `end`: then, the last human review the run can end at instead |
| GET | `/projects/{p}/launch-effects` | for each recipe and each `agent:<name>` of the project: `{revision, actions, description, ...}`, what a start does outside the PC before it asks the user. `revision` goes back with the launch |
| GET | `/tasks/{t}/launch-effects` | the same, for a start of this task (its linked projects included); also under `/projects/{p}/tasks/{t}` |
| POST | `/projects/{p}/tasks/{t}/executions` | `orchestration`: a recipe, or `agent:<name>` for that agent alone followed by the user review (also accepted by `schedule` and `default_orchestration`). `{orchestration, mode?: "worktree"\|"current_branch", repos?: [names], code?: [{repo, branch, commit}], points?: [ids], engine?: {harness?, model?, effort?, permissions?}, end?: {at, omitted}, revision?, agent_review?}`; `engine`: with `agent:<name>` only, for this run. Switching to ACP requires a profile with its command. Omit the harness to keep the configured one; `end`: as given by `/launch-preview`; `revision`: of `launch-effects`, 409 `recipe_changed` when it is no longer that one; `agent_review`: an agent reviews the result once it is ready ("A review by an agent"); `code`: the commit of an online branch to start from, see below; freezes the configuration; starts beside the runs already at work; 201 execution view |
| GET | `/projects/{p}/tasks/{t}/executions` | executions of the task |
| GET | `/executions/{e}` | execution view: `status, reason, live, steps, pending, artifacts, checkpoints, ...` (rebuilt from its journal when not live) |
| POST | `/executions/{e}/cancel` | cancels the run and those its agents started; 409 `not_running` when it already ended |
| GET | `/executions/{e}/events?from=` | durable journal events from a seq |
| GET | `/executions/{e}/artifacts` | artifacts, plus the virtual `execution.diff` |
| GET | `/executions/{e}/artifacts/{name}` | raw text |
| GET | `/executions/{e}/diff` | diff of the execution (computed with git), against the code before its first step. `?from=&to=&repo=&path=`: between two moments ("Guided review") |
| GET | `/executions/{e}/review` | what a review needs beside the diff: `{request, revision, shared, puts_aside, hand_edits, last_review}` (below) |
| GET | `/executions/{e}/review/guide?request=` | the points of the run with their code, and the changes that belong to none ("Guided review") |

`GET /executions/{e}/review`: `request`: the review or question that waits (`null` without one).
`revision` names the code as it is now, to send back as `seen` with the answer: read it **before** the
diff (`null` when no gate waits, or when an agent works for the user on what there is to review).
`hand_edits`: what changed since the gate opened, `[{repo, files: [{path, from?, change:
added|modified|deleted|renamed, added, removed}], more_files?, commits?: [{id, title, author}],
more_commits?, rewritten?, unknown?}]`. `shared: true`: the run works directly on the branch, another
program may have made them. `puts_aside: true`: a rejection takes the code back to a checkpoint, and
these edits with it (kept in a safety ref). `last_review` (`null` before the first one): `{at,
message, comments: [{path, lines?: {side: old|new|reviewed, start, end}, code, text}], repos: [{repo,
base: last_review|gone|rewritten}], diff}`; `diff` holds the changes since that review, all of them
for a repository whose `base` is `gone` (snapshot removed) or `rewritten` (branch rebased, reset or
switched).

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
| POST | `/executions/{e}/resume` | goes on where it stopped; execution view. 409 `review_over` for the review of an agent |
| POST | `/executions/{e}/steps/cancel` | optional body `{step?}` (default: innermost running step); stops its agents, withdraws its pending requests (`requests_withdrawn`), and the step fails "cancelled by the user" then follows its `on_error` (§7); `{step, execution}`; 409 `step_not_running` |
| POST | `/executions/{e}/rewind` | `{step, force?}`: go back before `step` (an agent step of a running step list): its git checkpoint is restored (safety ref kept) and it runs again from there; journaled as `rewound`, earlier events stay; 409 `no_checkpoint`, `rewind_unreachable`, `rollback_blocked` (other executions share the current branch: send `force: true`). |
| GET | `/executions/{e}/agents` | `{execution, live, agents: [{id, name, step, role, status, repo, parent, label?, worktree?, progress?: {current, step?, total?, steps?}, harness, last_activity_at}]}` (the cockpit lanes; `last_activity_at` is the time of the agent's latest journal event: message, tool call or result, turn end, error, status change; from memory while live, else rebuilt from the journal: `agent_registered` + `agent_status_changed` events; agents left queued/running there are reported `failed`) |
| GET | `/harnesses` | `{total_limit, running, harnesses: [{quota, harness, account, running, waiting, queued, limit, paused}]}`: use of each harness by the global scheduler. `?check=true` adds `health: [{harness, program, installed, path, version, logged_in}]` (PATH lookup, `--version`; no LLM call; cached 30 s; `logged_in: null` = cannot tell). For Claude, `logged_in` comes from `claude auth status`, asked every 5 minutes at most, else from its credentials file |
| GET | `/harnesses/{quota}/sign-in` | the sign-in of an account (below); 422 `sign_in_unsupported` for Antigravity |
| POST | `/harnesses/{quota}/sign-in` | starts the sign-in command of the harness (`claude auth login`, `codex login`), which opens the browser itself -> 202, the sign-in; one at a time per harness, given up after 10 minutes |
| POST | `/harnesses/{quota}/sign-in/code` | `{code}`: the code the site showed -> 204 |
| DELETE | `/harnesses/{quota}/sign-in` | gives up the running sign-in -> 204, also when none runs |

`{quota}` names an account: `claude` for the sign-in of the machine, `claude%2F<id>` for an added one.

### Accounts and subscription levels (§14)
| Method | Path | Notes |
|---|---|---|
| GET | `/accounts` | `{warn_from, refreshing, harnesses: [{harness, several, auto_switch, external, accounts: [{quota, name, is_default, signed_in, gauge, windows, seen, paused}]}]}`. Harnesses this machine does not have are left out. `several`: it can hold more than one account. `external`: as in the sign-in. `name: null`: the account of the machine. `signed_in: null`: cannot tell. The order is the one of the automatic switch |
| POST | `/accounts/refresh` | asks every harness for its limits (no LLM call) -> 202, the same view; the answers come with `accounts_changed` frames. One refresh at a time |
| POST | `/accounts/warnings/close` | `{quota, periods}`: these windows do not warn again before their reset; the same view |
| POST | `/harnesses/{harness}/accounts` | `{name}` (1 to 32 characters) -> 201 `{quota}`; nobody is signed in to it yet. 422 `accounts_unsupported`, `invalid_account_name`; 409 `account_name_taken` |
| PATCH | `/accounts/{quota}` | `{name}`; the same view |
| DELETE | `/accounts/{quota}` | signs out, then deletes the folder of the account; the same view. 409 `account_in_use`, with `error.used_by: [{kind: task\|chat\|concierge, id?, title?}]` |
| POST | `/accounts/{quota}/default` | the account of new work; the same view |
| POST | `/accounts/{quota}/move` | `{up}`: one place up or down; the same view |
| POST | `/accounts/{quota}/sign-out` | runs the sign-out command of the harness; the same view. 409 `account_in_use`; 500 `sign_out_failed` |
| PUT | `/harnesses/{harness}/auto-switch` | `{on}`: agents take the next account by themselves; the same view |
| POST | `/executions/{e}/account` | `{to: quota}`: the agents of that harness go on under this account, each at the end of its turn -> 204 |
| POST | `/chats/{c}/account` | `{to: quota}`: the same for a chat -> 204 |

`gauge`: `read`, `unsupported` (this harness or this kind of sign-in does not say), `unavailable` (no
answer; the last known levels stay). `windows`: `[{id, minutes, scope, used, resets_at, read_at}]`,
`used` in percent (`null` = unknown; also unknown once `resets_at` is past). The levels come from
the harness itself: asked at start, every 10 minutes, after a reset, and read along the turns.

Control actions on an execution that ended answer 409 `not_running`. Cancel and rewind are applied
by the execution's own task: the answer can come before their events.

### Machine settings and service control
| Method | Path | Notes |
|---|---|---|
| GET | `/settings` | `{settings, active_root, root_source, data_dir, restart_required}`. `settings` is `settings.json` of the data folder: `{version, root, language, notifications: {approval, question, review, finished}, harness_limits: {total, per_harness: {"claude": 4, "codex/work": 2}}, long_wait_minutes, limits_warn_from, concierge, roles: {chief, developer, reviewer, small_jobs}, agent_review: [project], mobile: {tailscale, lan}, stall_alerts: {enabled, no_progress_minutes, repeated_error_count, loop_near_max, goes_in_circles, human_wait_hours}}` (`limits_warn_from`: percent, 1 to 100). `root_source`: `override` (`--root` / `HONEYPOT_ROOT`, the file cannot change it) or `settings`. `restart_required`: the saved root differs from the loaded one |
| PUT | `/settings` | the whole `settings` object, except `mobile`, `roles`, `agent_review`, `ticket_accounts` and `hidden_ticket_accounts`, which are ignored (only `PUT /mobile`, `PUT /roles/{role}`, a launch and `/tickets/accounts` change them); limits and the long-wait delay apply at once; same view; 422 `invalid_language`, `unknown_harness`, `invalid_limit`, `invalid_long_wait`, `invalid_root` (not absolute), `root_not_found` |
| GET | `/roles` | `{roles: [{role, choice, fallback, recommended}], models}`: the model of each role, `chief`, `developer`, `reviewer`, `small_jobs`. `choice`: `{harness, model?, effort?}`, `null` = like the agent (its file decides). `fallback`: `{wanted, reason: "no_account"\|"no_quota"}` when the choice cannot work now: the role then runs as if there were none. `recommended`: `null` when Claude Code cannot be used. `models`: what the agents of the root folder and of the projects run on |
| PUT | `/roles/{role}` | `{harness, model?, effort?}` or `null`; same view; 422 `invalid_role_model`. `PUT /settings` keeps the roles as they are |
| GET | `/tickets/accounts` | `[{id, site: "github"\|"azure_devops", address, login?, found?, projects?}]`: the places the tickets are read from. The saved ones first, then those of the online repositories of the added projects that no saved one covers (`found: true`, `id` starts with `project:`; not saved). `projects`: the ids of the projects with a repository there. No secret: `gh` and `az` are signed in by the user |
| POST | `/tickets/accounts` | `{address, login?}` -> 201 the account. `address`: a repository or an owner of GitHub, a project or an organization of Azure DevOps. `login`: which user of `gh` |
| PUT, DELETE | `/tickets/accounts/{id}` | the same body, the same answer; 204 for a removal. Changing a `found` one saves it under a new `id`. A removed address does not come back from the projects, until it is added by hand. The tasks keep their links |
| GET | `/tickets/accounts/{id}/tickets?search=` | `[{url, reference, title, place, state}]`: the open tickets, 50 at most, the last changed first. Asks the site: it takes seconds |
| GET | `/tickets?url=` | `{url, reference, title, body}` (`body` in Markdown), read with the account that covers the link, else as the user the tool is signed in as |
| POST | `/shutdown` | stops the service cleanly (snapshots written); `{stopping: true}`. The desktop app uses it to restart on another root folder |
| GET | `/update-hold` | before an update of HoneyPot: `{held, ready, runs, chats, concierge, last?}`. `ready`: nothing is lost if the service stops now. `runs`: every live run, `{execution, task?, title, at_rest, waits_for_human, starts_step_again, agents: [{id, name, state, since?}]}`, `state`: `working`, `waits_for_human` or `at_rest`; `starts_step_again`: cut now, it plays its step again from the beginning. `chats`: how many are answering. `last`: when the start follows an update, `{from, resumed, waiting: [{task, title}], stopped: [{task, title}]}` (`resumed`: agents) |
| POST | `/update-hold` | `{resume}`: every agent ends its turn, nothing new starts, an answer to a question waits; same view. Not a pause: the runs keep their status. When the service then stops, the runs go on by themselves at the next start if `resume` is true, three times in a row at most without the end of a turn. Idempotent |
| DELETE | `/update-hold` | no update after all: the work goes on; same view |

Sign-in: `{harness, signed_in, external, can_sign_in, waiting_agents, flow: {state, url,
needs_code}}`. `signed_in: null` = cannot tell. `external` (`api_key`, `gateway`, `oauth_token`,
`bedrock`, `vertex`, or `null`): the harness does not use the sign-in of an account, `can_sign_in` is false
and `POST` answers 409. `waiting_agents`: the agents and chats that found the account signed out; they
go on by themselves after the sign-in, whether it was done here or elsewhere, each with the
message that had no answer. `flow.state`: `idle`, `running`, `succeeded`, `failed`, `timed_out` or
`cancelled`; `url`: the address to open when the browser did not. A `sign_in_changed` frame says
when to read it again.

### Phones
What the desktop app sets for the mobile web version. The phones never use this API: they have their
own listeners and routes ([`MOBILE-BUILD.md`](../../../docs/MOBILE-BUILD.md)).
| Method | Path | Notes |
|---|---|---|
| GET | `/mobile` | `{tailscale, lan, pairing, devices}`. A channel is `{on, url, problem, detail}`: `url` is what to open on the phone, `null` while it does not work; `problem`: `tailscale_missing`, `tailscale_stopped`, `tailscale_https_off`, `tailscale_failed` (the command failed, or another program has the address), `no_network`, `port_taken`, `page_missing`; `detail`: what the system said. `devices`: `[{id, name, channel, paired_at, last_seen_at}]`, latest first |
| PUT | `/mobile` | `{tailscale?, lan?}`: turns a channel on or off and answers once it is done, with the same view. A channel that cannot open stays on with its `problem`, and is tried again every few seconds |
| POST | `/mobile/pairing` | `{channel: "tailscale"\|"lan"}` -> `{channel, code, url, expires_at}`; replaces the window already open; 409 `mobile_channel_off` when the channel has no `url` |
| DELETE | `/mobile/pairing` | closes the pairing window -> 204 |
| DELETE | `/mobile/devices/{id}` | forgets a phone and cuts its connections -> 204; 404 `unknown_device` |

Pairing and removing a phone are journaled in the global journal (`device_paired`, `device_revoked`).

### Agent sessions as a chat (§6 "Mode chat")
| Method | Path | Notes |
|---|---|---|
| GET | `/executions/{e}/sessions` | agents that had a session: `agent` (id, `dev-1`), `name`, `step`, `harness`, `model`, `started_at`, `last_activity`, `messages`, `controls`, `settings`, `context`, `live`, `suggestion` (what the user may answer now, as the harness guesses it) |
| GET | `/executions/{e}/sessions/{agent}/transcript` | `{agent, controls, settings, context, live, entries, typed?}`, folded from the journal; `typed`: the finished paragraphs of the message being written, as an entry after the others, until the message itself is there |
| POST | `/executions/{e}/sessions/{agent}/messages` | message body (below) -> 201 `{id, delivery, attachments}`; 409 `agent_not_running` when the agent has no running session |
| GET | `/executions/{e}/attachments/{file}` | an image of a message, with its media type |

An execution transcript accepts an optional `?limit=30` for the latest entries.
The service can include extra entries for the start of a turn or pending requests.
When `has_older` is true, repeat with a larger limit or omit it for the full history.
Replace the previous window as a whole since delivery and tool results can change old entries.
Send the returned opaque `revision` as `known` for the same execution, agent and limit.
On a match, `unchanged: true` and an empty entries array mean to reuse the previous entries.
Always apply the fresh controls and live state. Without a limit the original full response is unchanged.
The Server-Timing header reports queue, journal and projection work (journal), controls and JSON encoding in milliseconds.

The commands of a conversation, under `/executions/{e}/sessions/{agent}` for an agent that runs and
under `/chats/{c}` for a free chat, whether it runs or not:
| Method | Path | Notes |
|---|---|---|
| PATCH | `…/messages/{id}` | `{text}`: another text for a message that waits -> 204; 409 `message_delivered` when it left |
| DELETE | `…/messages/{id}` | takes back a message that waits -> 204; 409 `message_delivered` |
| POST | `…/messages/{id}/now` | stops the running turn and delivers this message at once -> 204; 409 `message_delivered`. The others still wait |
| POST | `…/turn/stop` | stops the running turn; the conversation and the waiting messages stay -> 204; 409 `no_turn` |
| PATCH | `…/settings` | `{mode?, model?, effort?}`, an absent field stays as it is -> the settings; applies at once or between two turns, and stays after a restart |

- `controls`: what the harness of the conversation supports, `{stop_turn, access_mode, model, effort,
  context_use}` (booleans); the rest answers 422 `not_supported`.
- `settings`: what the user chose, `{mode?, model?, effort?}`. `mode`: `ask_all` (everything but
  reading asks, except what the person's own Claude Code settings allow), `edit_freely` (edits in the workspace do not ask), `follow_rules` (the rules of the
  root folder; also when absent), `full` (nothing asks). What the rules deny stays denied in every
  mode. `model`, `effort`: absent = those of the agent definition.
- `context`: `{tokens?, window?}`, what the context held last; absent = not known.

`live` is `null` when the agent is not running, otherwise `{busy, accepts_images,
queues_mid_turn, controls, settings, model, effort, context, signed_out}`. `queues_mid_turn: true`
means a message written during a turn waits for the turn end (`delivery: "next_turn"`); otherwise
the harness reads it at once (`"immediate"`), unless it is sent with `hold: true`. `model` and
`effort` are those of the next turn (`null`: the default of the harness). `signed_out: true`: it
waits for the user to sign in to its harness.

Message body (up to 32 MB): `{"text": "...", "images": [{"media_type": "image/png", "data":
"<base64>"}], "hold": false}`; `hold` makes it wait for the end of the running turn; text or at
least one image; at most 4 images of 5 MB each. Images are stored
in the data folder (`attachments/<message>-<n>.<ext>` next to the journal), never in the journal.

Transcript entries: `{seq, ts, kind, ...}` with `kind` one of `session_started {step, name,
harness, model}`, `agent_message {text}`, `tool_call {call_id, tool, input, output, is_error}`,
`permission {request, tool, input, decision}` (`decision: null` while pending),
`human_message {id, text, attachments: [{id, media_type, size, file}], delivery, delivered}`,
`turn_completed`, `turn_stopped` (by the user, not an error), `error {message}`, `compacted
{tokens_before, tokens_after}` (the harness summed the conversation up; `null` = not known),
`signed_out`, `settings_changed {settings}`. A message shows its last text; one that was taken back
is not there.

### Free chats (§9)
| Method | Path | Notes |
|---|---|---|
| GET | `/chat-count/waiting` | number of live free chats waiting for a permission across added projects |
| GET | `/projects/{p}/chats` | chats of the project, most recent activity first |
| POST | `/projects/{p}/chats` | `{harness?, model?, agent?, title?}` -> 201 chat view; harness and model default to the `chat` agent's, 422 `harness_required` without one |
| GET | `/chats/{c}` | chat view plus `home` (the project's home folder) and `entries` (transcript; the last one may be the finished paragraphs of the message being written) |
| POST | `/chats/{c}/messages` | message body -> 201 `{id, delivery, attachments}`; starts the session, or resumes it |
| POST | `/chats/{c}/requests/{request}/answer` | `{"decision": "allow_once"\|"allow_always_project"\|"allow_always_agent"\|"deny"}` -> 204 |
| POST | `/chats/{c}/stop` | stops the session (204); the next message resumes it |
| GET | `/chats/{c}/attachments/{file}` | an image of a message |

Chat view: `id, project, harness, model, agent, title, created_at, last_activity, messages,
controls, settings, context, live, pending_permissions` (how many permissions its agent waits for); an untitled chat takes the first line of its first message as `title`. The session runs in the project's home folder with the repositories as additional
directories, on their current branch, under the permission policy of the `chat` agent (project
rules applied). Its journal is `chats/<id>/events.jsonl` (same events as an execution agent,
step and agent `chat`). `live.out_of_credit`: nothing was left of its account at the last message, which is kept.

### Inbox (decisions waiting for the user)
| Method | Path | Notes |
|---|---|---|
| GET | `/inbox` | `{items: [{request, kind, prompt, options, agent, tool, input, execution, project, task, task_title, project_name, origin?}], alerts, proposals}`; kinds: `review, question, ask_human, loop_max, step_failure, permission`. `options`: the answers an agent suggests, often empty; `agent`: who asks, absent when the run itself asks. `origin` (`{execution, agent, key, title}`) is set on the items of a run that an agent started. `concierge_until`: the concierge of the task reads the question until then at the latest; absent once it is for the user only (notify then, not before). `agent_at_work: true`: a review held while an agent whose step is over works again for the user; absent once it has finished (notify then). The run is `running` meanwhile, not `waiting_review` |
| POST | `/inbox/{request}/answer` | the execution is found from the request |
| POST | `/executions/{e}/requests/{request}/answer` | same, execution known |
| GET | `/requests/{request}/answer` | who answered: `{outcome: allowed\|denied\|approved\|changes_requested\|answered, by: pc\|phone\|concierge\|honey_pot, device: {id, name}?, at}`; 404 `unknown_request` when nobody did (it waits, was withdrawn, or is not in the 100 journals written last) |
| GET | `/executions/{e}/requests/{request}/effects` | what an answer sets off outside the PC before the user is asked again: `{again, next, reject_ends, rejected}`; lists of `push`, `pull_request`, `run_command`, `unknown`. `next`: after an approval, a reply or a skip; `again`: after a retry; `rejected`: after a rejection; `reject_ends`: a rejection ends the run. 404 `unknown_request` when it does not wait |
| POST | `/alerts/{id}/dismiss` | 204; hides the alert until its situation starts again; 404 `unknown_alert`. `alerts` holds `{id, rule, execution, project, task, task_title, project_name, origin?, step, agent, since, details}`; rules: `no_progress, long_action, repeated_error, loop_near_max, goes_in_circles`. For the last one, `details` is `{cause, count, attempts: [{at, text, files}], subject?}`: `same_check` (`subject`: the check, `count`: its failures in a row), `same_file` (`subject`: the file, `count`: how often it was written), `compactions` (`count`). Dismissed, it comes back under another id after 3 new failures |
| POST | `/proposals/{id}/accept` / `dismiss` | tasks proposed by agents (kept in memory only) |

Answer bodies: human requests take `{"kind": "approve", "comment"?}`, `{"kind": "reject", "feedback"}`,
`{"kind": "reply", "text"}`, `{"kind": "retry"}`, `{"kind": "skip"}`, `{"kind": "abort"}`;
permission requests take `{"decision": "allow_once"|"allow_always_project"|"allow_always_agent"|"deny"}`. A mismatch is 422
`wrong_answer_kind`. Every answer, those of a chat too, takes an optional `device: {id, name}`: the
paired phone it comes from, kept in the journal. A request that is already answered is 409
`already_answered`, with `answered` in the error (the answer of `GET /requests/{request}/answer`).

The answer to a review or a question of the run also takes `{seen?, message?, comments?}`: the
`revision` the user had before them, and their words, kept for the next review (`comments` as in
`last_review`; the feedback holds them too). `points/review` and `approve-and-close` take the same.
409 `hand_edits`: files changed by hand since the gate opened and the answer has no `seen`; 409
`code_changed`: they changed again since `seen`. Nothing is answered then. `abort` is never refused.

### Guided review

`GET /executions/{e}/review/guide?request=` -> `{request?, again, batch?, requests, rest, rest_gone?,
criteria, open_points}`. It reads the repositories. `request` is optional: 404 `unknown_request` when it
is not the review that waits any more.

- `again`: the user answered a review of this run before. `batch`: the last batch of the logbook, with
  its text.
- `requests`: `[{point, number, title, round, state, answer?, proof?, sent_back?, criteria: [ids],
  verdict?, repos, mixed_with: [ids], since_agreed?}]`, those the user sent back first, the unchanged
  ones last.
  - `state`: `to_check`, `good` and `redo` (said in this review), `to_resume` (no agent answered, or
    refused before), `unchanged` (found good before, and none of its files changed since). A point found
    good whose files changed is `to_check` again, with these files only in `since_agreed`; an empty
    list means that something may have changed and HoneyPot cannot tell what.
  - `repos` and `since_agreed`: `[{repo, from?, to?, files, more_files?, gone?}]`. `from` and `to` go to
    the diff route as they are; without `to`, the code of now. `gone: true`: the code of that time is
    no longer kept, and `files` says nothing.
  - `mixed_with`: the points that advanced in the same folder meanwhile. The code is theirs too.
  - `verdict`: `{id, passed, note?}`, what a reviewing agent says. It never changes `state`.
- `rest`: `{core, tests, generated, more_files?}`, the changed files no request explains: `[{repo, path,
  from?, change, added, removed, by_hand?}]`. Their diff is in the diff of the whole run. `rest_gone`:
  the code before the first step is lost, so nothing can be said of them.
- `criteria`: `[{id, text, verdict?: {passed, note?, by}, points}]`, the success criteria of the task;
  `id` is their place, from 1.
- `open_points`: the points an approval would leave behind. When there are some, it needs `open`.

`GET /executions/{e}/diff?from=&to=&repo=&path=`: the changes between two moments, `path` repeated for
each file. Name the files: without `path`, what was changed by hand meanwhile is in it too. 422
`invalid_query` (`from` missing or not one of this run, unknown repository, or none named when there are
several), 409 `code_gone`: the code of that time is lost, or `from` or `to` is a version the service never
showed for this task since it started: read the guide of the review again, then compare.

The answer to a review (`/inbox/{request}/answer`, `/executions/{e}/requests/{request}/answer`,
`approve-and-close`) also takes:

- `documents`: `{name: version}`, those the user had before them, kept in the journal with the points
  as they were judged.
- `draft`: the revision of the private draft the words come from. 409 `draft_changed` when another
  device wrote since; the draft is emptied once the answer is in.
- `open`, with an approval: `send_back` (nothing is approved: the open points go back to the agents as a
  correction request), `new_task` (approved, and a new task gets them) or `accept` (approved, and they
  are dropped with a reason). Without it, 409 `open_points` with `open_points: [ids]` in the error, and
  nothing is answered. This holds for every client, on the review that ends a run the user started.
  When no point is open any more, `send_back` and `new_task` are refused with 409 `nothing_open` and
  nothing is answered: read the review again. `accept` then says the same as a plain approval.

An approval accepts the points of the run that were left to check, also those found good before whose
files changed since. It answers 204 when there is nothing
to say, else 200 `{accepted?, open?, follow_up?}`: how many were accepted that way, the choice, and the
new task. `approve-and-close` adds the same fields to its answer; with `open: "send_back"` the task is
not closed.

### A review by an agent
Another agent reads the work and gives its opinion (§8). Nothing starts and nothing is sent without
the user. The task routes also exist under `/projects/{p}/tasks/{t}/`.

| Method | Path | Notes |
|---|---|---|
| GET | `/tasks/{t}/agent-review` | what can be asked now: `{refused, reviewed, files: {all, last_batch}, reviewer, fallback, cost, models: [{harness, model?, effort?, recommended, cost}]}`. `refused`: the code of the error a `POST` would give, else `null`. `files`: how many files each scope has; `last_batch: null` = not known |
| POST | `/tasks/{t}/agent-review` | `{model?: {harness, model?, effort?}, scope?: "all"\|"last_batch"}` -> 201 the review. A `model` that cannot work is refused (409 `no_reviewer`), never replaced, and 409 `reviewer_tools` when the agent file limits its tools and is for another harness; without it, the role `reviewer` is used, with its fallback. 409 `agent_working`, `review_running`, `nothing_to_review`, `no_last_batch` |
| DELETE | `/tasks/{t}/agent-review?review=` | stops it -> the review; 409 `no_review_running`. `review`: the `execution` of the review shown, 409 `review_changed` when it is another one |
| POST | `/tasks/{t}/agent-review/remarks` | `{ids, action: "fix"\|"keep_as_points"\|"dismiss", reason?, review?}` -> `{review, points, sent, execution}`. All of them, or none: 422 `invalid_remarks`, 409 `remarks_handled`. `review`: the `execution` of the review shown, 409 `review_changed` when it is another one. A remark whose point was already made before a stop keeps it: no second one, and it is sent only if it still waits |
| GET | `/tasks/{t}/agent-review/cost?harness=&model=` | `{low, high, samples}` in tokens, or `null` |
| GET | `/projects/{p}/agent-review` | the option at launch: `{on, reviewer, fallback, cost}`; `on` is the last choice made in this project |

The task view carries the last review in `agent_review`: `{execution, project, reviewed, request?,
state, scope, started_at, ended_at?, agent, fallback?, automatic?, opinion?, summary?, criteria,
remarks, handled}`.

- `state`: `{kind: "running"}`, `done`, `stopped`, or `failed` with `reason: {kind, message?}`:
  `no_verdict`, `invalid_answer` (asked again once), `interrupted` (the service stopped),
  `out_of_quota`, `signed_out`, `error`. While it runs, `column` is `in_progress`; then the task goes
  back where it was.
- `execution` is the run of the reviewer. It is not in the executions of the task, and its work counts
  neither as progress nor as a batch.
- `remarks`: `[{id, severity: "grave"\|"medium"\|"light", title, text?, place?: {repo?, path, lines?},
  criterion?, point?}]`, 30 at most, the gravest first. Without `place` nor `criterion`, nothing says
  what it is about: show it as such.
- `handled`: `[{id, at, outcome}]`, with `outcome` `{kind: "point", point}` or `{kind: "dismissed",
  reason?}`. What happened next is read on the point.
- `fix` makes points and sends them. `sent`: `review` (the review that waits is answered with a
  correction request), `agent` (the agent in charge still listens) or `launch` (a new run starts from the
  reviewed work, `execution`). When that launch fails, its error is returned and the points stay available.
  409 `review_gone` when there is nothing left to start from.
- `keep_as_points` makes available points. They are open points: an approval then asks what becomes of
  them (409 `open_points`).
- The cost comes from the finished reviews on the same model whose tokens are known, 3 at least. Else
  `null`: never a guess.
- `agent_review` in a launch or a plan: `true` or `false` is kept for the project; left out, there is no
  review and nothing is kept. One review at most starts that way for a launch, once the work waits for
  the user or is done. No account for it: the review is `failed`, and the task waits for the user.
- A review stops by itself when the work it reads moves again, when its gate is answered, and when the
  task is closed or deleted.

### Concierge (§17)
| Method | Path | Notes |
|---|---|---|
| GET | `/concierge` | `{enabled, automatic, agent_exists, agent_path, agent, agent_error, status, status_reason, wakeups_today, max_wakeups_per_day, task_wakeups_today, max_task_wakeups_per_day, next_digest_at, last_digest}`; the `task_` ones count the concierges of the tasks, the others the daily digest. The limits are in `settings.concierge` (`max_task_wakeups_per_day`: 0 to 5000, 0 = no concierge in the tasks). `automatic`: there is no agent file, `agent` is what HoneyPot chose by itself (`null`: no harness is ready); `next_digest_at` is then `null` until two tasks moved |
| POST | `/concierge/digest` | writes a digest now, in the background: 202 `{status: running\|quota_paused}` |
| POST / PUT | `/concierge/agent` | creates `agents/concierge.yaml` (`{harness, model?, effort?}` -> 201) / changes its `harness`, `model`, `effort` or `fallback` (`null` clears, absent keeps, `hash?` guards); the rest of the file is kept |
| POST | `/concierge/since` | `{since?}` -> `{since, lines, tasks, left_out}`: what happened since that moment, else since the visit mark, in 3 sentences at most. `tasks`: those it read; `left_out`: how many it did not (over 15, or external content). Nothing new: no `lines`, no job |
| POST | `/tasks/{t}/documents/{d}/explain` | `{from, to}` -> `{text}`: what changed between two versions, in one sentence; `null` when they say the same |
| POST | `/tasks/{t}/points/split` | `{text}` -> `{points, dropped}`: the text cut into points, 30 at most, for the user to correct. Creates nothing. 422 `empty_point`, `text_too_long` (over 15,000 characters) |
| POST | `/tasks/{t}/pull-request-text` | `{language?, again?}` -> `{title, body}`, from the logbook. `language`: `fr` or `en`, else the one of the logbook; each has its own text. `again: true`: a new job even when a text is kept; it takes its place, and a failure leaves it there. 409 `empty_logbook` |

The last four, and the notes of the logbook, are **small jobs**: one message, no tool, 60 s at most, a
JSON answer that is checked. A number, a percentage or a file that is not in what the job read removes
its line. They count in `task_wakeups_today`. When a job gives nothing: 409 `concierge_unavailable`
with `error.reason`: `off`, `external_content`, `budget`, `quota`, `busy` (no free slot after 10 s, or
the same note is being written), `timeout`, `harness_error`, `unusable_answer`. What is asked again
about the same facts comes from memory, without a job (but for `again`).

In a digest, a task is linked by `task:{project}/{task}`; the project is `-` for a task without project.

## Machine identity

Clients following a remote service can send `X-HoneyPot-Machine` with the expected
machine ID on API calls and WebSocket upgrades. After authentication the service
rejects mismatches with 409 and echoes a matching header. A missing echo on older
services keeps the frequent /info check. This supplements bearer authentication.

## WebSocket `GET /api/v1/events`

With `?compact=true`, live changes are `{"type":"changed","task"?,"execution"?,"project"?,"topics":[…]}`
instead of full journal frames. `topics` says what it touches (`honeypot_api::changes`); without a
task, or with the topic `everything`, it may concern any view. A finished
paragraph has the topic `typed` alone: only the conversation of that agent shows it. Greeting, lag reports and explicit journal replay stay unchanged.
Use a full refresh on reconnect or lag.

Query: `execution=<id>`, `task=<id>` and/or `project=<id>` filter the stream, `chat=<id>` keeps
only that chat's events; `since=<seq>` (with `execution`)
first replays the execution's durable events from that seq; `task_since=<seq>` (with `task`) and
`project_since=<seq>` (with `project`) do the same for the task and project journals. Events are subscribed to before the journals are read and
deduplicated by seq: nothing is lost or repeated.

Text frames, tagged by `type`:
- Engine events, as is: `journal` (`execution`, `envelope {v, seq, ts, event}`), `delta` (ephemeral:
  the paragraphs an agent just finished in the message it is writing, `execution, step, agent, text`), `notification`, `task_proposed`.
- Service frames: `hello`, `project_event` (`project`, `envelope`), `global_event`,
  `task_event` (`task`, `projects`, `envelope`: a durable event of a task journal),
  `task_deleted` (`task`, `projects`: the task and its folder are gone),
  `chat_event` (`project`, `chat`, `envelope`: a durable event of a chat journal),
  `chat_typed` (`project`, `chat`: its agent finished a paragraph, read the chat again),
  `catalog_reloaded` (`errors`, `warnings`), `config_changed` (`kind, name, project, path,
  exists`: the app wrote a root folder file), `lagged` (`skipped`): the client was too slow and
  deltas were dropped; durable events can be re-read with the catch-up parameters;
  `concierge_changed` (`GET /concierge` changed), `stall_alerts_changed` (`alerts`: the ids shown, `overdue`: the
  requests of the overdue decisions), `questions_released` (`task`: its concierge leaves
  its questions to the user, read `/inbox` again), `places_changed` (`task`: the user committed,
  pushed or merged in one of its places, read `/tasks/{t}/places` again), `sign_in_changed`
  (`GET /harnesses/claude/sign-in` changed), `accounts_changed` (`GET /accounts` changed),
  `visit_changed` (`mark`: the mark or an opened task changed, read `/visit` again; not sent for a
  presence), `private_notes_changed` (`task`: read `/tasks/{t}/private-notes` again; the text is not
  in the frame), `private_drafts_changed` (`task`: its private points or its review draft changed, read
  them again; no text either), `project_sheet_changed` (`project`: read what its sheet shows again), `task_glance_changed` (`task`: its files were counted again, read the task again).

## Journals

The service is the single writer of the global, project and task journals (one event per line, append
only). Snapshots are written every 200 events per journal and at clean shutdown (3 kept). At start,
states are restored from the latest snapshot plus the journal tail, and executions left unfinished
are marked `interrupted`.
