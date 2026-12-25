# Internal orchestration, progress and concierges

Status: phases A, B and C are implemented. Phase D is implemented except its experiments, which need
real models. The gaps and the differences are listed in "State of the implementation" just below. The
rest of this document is the design that was followed; `SPEC.md` describes the behavior.

### State of the implementation

| Phase | State |
|---|---|
| A: trust and visibility | Done. |
| B: dependable coordination | Done, with the differences below. |
| C: useful assistance | Done. |
| D: measured refinement | Toolsets and measures done. Experiments not started. |

Everything was tested with fake harnesses. **Nothing was tried with a real agent yet**: how well real
models use the new tools and messages is not known.

**A.** Outcomes per concierge request (5.3), `AgentPulse` (4.1, 4.2), native plan before reports and no
recurring nudge (4.3), label from the parent, else from the first report, else the step (4.3),
inactivity per agent with known waits and the long-action advisory (4.4), the alerts of a task in one
card (4.4), the live state card (7.4, first layer). A message written to the task that nobody took
before the service stopped is handled again at the next start.

**B.**

- Early failures (6.1): an agent whose child fails is woken up at once, once, and is told which
  children still work; nobody else is stopped. `wait_agent` is released the same way
  (`failed_meanwhile`).
- Pipelines (6.1): `any` in `wait_agent` ends with the first child that ends. `early_result` in
  `spawn_agent` wakes the parent up for that child, 5 seconds after its end, so that ends close to
  each other are told together.
- Tracked mail (5.1, 5.2): each message has an id and is journaled with its outcome. A request
  (`needs_reply`) and the answer to one (`reply_to`) wake their reader up, and it does not finish
  before it has received them; `complete_step` is refused meanwhile. News does neither. The author
  of a request that never reached its reader is told, even in another run of the task.
- Waiting mail comes with the result of the next HoneyPot tool call: 5 whole messages or 2,000
  characters at most, the rest later. Never with a permission request nor with an error.
- `reply_within` gives a request a deadline. Past it, or when the run of the reader ends
  first, its author is told once and the Thread shows it.
- After a restart, unread mail reaches its reader, and `optional` and `early_result` still hold.

**C.**

- Questions between agents (6.2): `wait_seconds` in `send_message`, 120 seconds at most, slot free
  meanwhile, one at a time, refused when it would close a circle of waits. A question without an
  answer in time shows in the Thread as late.
- The same facts per agent for the Thread, the task concierge and the global digest (7.1).
- The message that wakes the task concierge up aims at 8,000 characters, about 2,000 tokens
  (7.3). Old lines of the thread give way first, then the description, and what is cut says so. It can be
  longer: news, what the human wrote and the agents at work are never cut. With a question of an agent, the
  description keeps 6,000 characters instead of 2,000.
- `write_note` with an audience and a kind (7.4, second layer).
- Two agents at work that change the same file of the same worktree are told to the human and to the
  concierge (6.3).

**D.**

- Tools filtered per session (8.1). The list goes from 18,795 bytes for a first agent to 11,957 for the
  deepest agent of a harness with its own to-do list and permissions. A tool named in the prompt or
  the instructions of the agent stays, and every call is still checked.
- Wake-ups of the concierge journaled with their reasons, size and token use (8.2). A wake-up nobody
  measured is counted as unknown, not as zero.
- Messages between agents, requests, answers, late and lost ones and wake-ups counted per run:
  `honeypot task show`.

**A review by an agent and a model per role** (`SPEC.md` §8 and §4) came later and use the same parts:

- The run of a reviewer is a run of the engine with one agent, but the task does not list it: its
  journal follows it with `agent_review` events (started, then done, failed or stopped, then what the
  human decided of each remark). So it never counts as work, a batch or progress.
- Its toolset is the reading tools and `submit_verdict`, which has `remarks` only there. Tools that change
  the task are left out of the list **and** refused when called.
- The engine asks again once, when the verdict is missing or cannot be read, then ends the run.
- `role_choice(role)` gives the model of a role and why it fell back. The review, the teams and the small jobs
  of the concierge use it. A profile whose tools are limited stays on its own harness.

**Configuration.** None of this adds a key to a recipe or to an agent file
(`honeypot-config/src/model.rs` is unchanged by it):

| What | Where it is set |
|---|---|
| Instructions and model of the reviewer | `agents/reviewer.yaml` (root folder or project), optional. Its permissions, MCP servers, user settings and `fallback` are replaced: it only reads (`honeypot-config/src/review_run.rs`). Without the file, HoneyPot has its own reviewer. |
| Model of a role | `settings.json` of the data folder, `roles: {chief, developer, reviewer, small_jobs}`, each `{harness, model?, effort?}`; absent or `null`: like the agent. Written by `PUT /roles/{role}` only. `acp` suits no role; `small_jobs` needs a harness that can run the concierge. |
| Review asked at launch | `agent_review` in the launch or the plan; the projects that last asked for it are kept in `settings.json`. |
| A team | `waits_for` and `files` on the items of a `plan` document. The agents of a team are `seats` of the frozen configuration of the run, never written in a recipe. |

The reviewer chosen is: the model asked for in the request, else the role, else the agent file, else
HoneyPot's own reviewer on the harness that did the work
(`honeypot-service/src/api/agent_review/choice.rs`).

**E. A team from a plan** (added after the phases).

- The items of a plan may say `waits_for` (ids) and `files` (paths or globs). `honeypot-core/src/team_plan.rs`
  groups them: items linked by `waits_for`, or that aim at the same file, are one part. From 2 parts that remain,
  each with its files, HoneyPot offers a team, once per version of the plan. Nothing starts without the human's yes.
- The run is the usual recipe of one agent, with its working step replaced by a supervised one whose **seats** are
  known: the supervisor, then one agent per part with its items, its own worktree and its model. HoneyPot
  creates these agents itself. Limits of number and depth, slots and merging are the usual ones.
- `submit_result` of a child takes `done`, `left` and `risks`, 3 lines each at most. HoneyPot adds the files it
  wrote and the tests it saw. The parent reads that; `read_result` still gives the full report.
- **An agent of the plan fails**: the others go on and the human chooses: start it again, leave its work to the
  supervisor, or go on without it (its items are dropped, with that reason). **The supervisor fails**: start it
  again, with the facts so far, or go on without it. HoneyPot then merges the work itself.
- **Same file in two copies**: each agent is told once, with its mail, and the journal keeps it.
- **Merge that Git cannot do**: the supervisor is first asked to unite the file by hand. At its second failure, or
  at once with `ask_human: true` in `integrate_worktree`, the human compares both versions file by
  file and keeps one or says what to keep. Without a supervisor, they can also unite the file themselves.
- **Mail without a tool call**: an agent that only uses the tools of its harness gets its mail as a message in
  its running turn, like a reminder, when its harness allows it.

Tests: honeypot-core `team_plan/tests.rs`, `team_view/tests.rs`; honeypot-engine `tests/it/planned_team.rs`;
honeypot-service `tests/it/team.rs`; honeypot-git `tests/versions.rs`.

### Differences with the design

- Every child is needed by default (6.1), whether or not it has a declared deliverable.
  `optional: true` makes its failure wait for the other results.
- Human messages, results of children and agent mail keep their own queues (5.1). They share the idea
  of an outcome, not one module.
- The daily limit of the concierge counts wake-ups, not tokens (8.2). The use of tokens is shown only.
- Overlapping edits are told once to each agent, with its mail. An agent is also warned when it is created in
  a worktree where others write.

### Known limits

- A harness that gives no id to its calls has reduced coverage: the screen says so.
- Only `run_check` is recognized as a check. What a shell command writes is not seen, so neither is a
  file two agents change that way.
- The adapters of the known harnesses give their tools the same names. The generic ACP adapter does not:
  its unknown tools show as unclassified actions.
- An agent in the middle of a turn receives mail when it calls a HoneyPot tool or when its turn ends. An
  agent that only uses the tools of its harness gets it a little later, as a message in its turn, and only at the
  end of its turn when its harness takes no message meanwhile.
- When a team starts, the planning run ends at its gate: the later steps of its recipe are not kept, nor is work
  it left on its branch. The plan itself says nothing certain of independence: two parts can still meet in a file.
- An answer is journaled as received when the tool returns it. If the connection of the agent breaks at
  that very moment, HoneyPot does not know that the agent never saw it. In the same way, a message
  written to the task can reach an agent twice after a crash of the service.
- A `wait_agent` that starts more than 250 ms after another one brought news is not ended by it.
- A question to an agent of another run cannot be waited for (`wait_seconds`).

### Not done

- A compact system prompt of the concierge per harness, and session reuse (8.2): both need real models to
  tell whether they help.
- Tuned batching and cross-task explanations (phase D): they need measures of real use first.
- The measures of user effort of 8.2 (time to understand a task, number of interventions).
- A general dependency graph (6.3): left out on purpose.

### Acceptance scenarios and their tests

Paths are under `src/crates/`.

| Scenario | Main tests |
|---|---|
| 1 | honeypot-core `projection/pulse/tests.rs`: `an_edit_is_an_attempt_until_its_result`, `a_harness_without_call_ids_is_partly_seen` |
| 2 | honeypot-engine: `an_agent_sees_only_the_tools_it_can_use`; honeypot-view `an_agent_without_a_label_says_its_step` |
| 3 | honeypot-core `stall/tests.rs`: `a_busy_agent_does_not_hide_a_silent_one`, `no_progress_skips_waits_queues_pauses_and_actions` |
| 4 | honeypot-core `projection/pulse/tests.rs`: `calls_that_overlap_end_one_by_one`, `only_a_check_of_the_project_is_a_check` |
| 5 | honeypot-service `task_concierge.rs`: `an_answer_to_one_message_does_not_settle_the_other`, `a_message_an_agent_refuses_goes_to_the_agent_in_charge` |
| 6 | honeypot-engine: `mail_comes_with_the_answer_of_a_tool_whole_and_in_order`, `nothing_comes_along_while_the_agent_waits_in_another_call` |
| 7 | honeypot-engine: `a_request_is_received_before_the_end_and_its_answer_comes_back`, `news_holds_nobody_back`, `the_author_of_a_lost_request_hears_of_it` |
| 8 | honeypot-engine: `a_failed_agent_wakes_its_parent_while_the_others_work`, `the_failure_of_an_optional_agent_waits_for_the_others` |
| 9 | honeypot-engine: `waiting_for_any_gives_each_result_once_in_the_order_of_the_ends`, `a_result_wanted_early_is_told_a_moment_after_the_first_end` |
| 10 | honeypot-engine: `an_agent_waits_for_the_answer_of_the_one_that_waits_for_it`, `a_circle_of_three_questions_is_refused`, `a_wait_without_an_answer_leaves_a_late_request_and_no_message` |
| 11 | honeypot-service `task_concierge.rs`: `the_answer_of_the_human_wins_while_the_concierge_reads`, `it_answers_a_question_only_with_a_real_quote` |
| 12 | honeypot-service: `a_task_works_without_it`, `what_its_wake_ups_use_is_counted_and_the_rest_is_unknown`. Two wake-ups at once on the last one of the day: no test |
| 13 | honeypot-engine: `after_a_restart_the_journal_tells_who_lives_and_unread_mail_is_still_there`; honeypot-service: `a_message_nobody_took_survives_a_restart` |
| 14 | honeypot-engine: `an_agent_too_deep_keeps_what_follows_its_own_agents`, `a_tool_named_in_what_it_is_told_stays`; honeypot-mcp: `a_tool_left_out_of_the_list_still_answers` |
| 15 | honeypot-core `projection/thread/tests.rs`: `updates_that_come_in_a_burst_take_one_place`, `a_repeated_update_shows_once_and_no_warning_hides_another` |

Section 2 describes the code as it was before phase A.

This proposal reconciles the two orchestration brainstorms with the current source tree.
The supplied second brainstorm ends at the beginning of section 2.4; its remaining headings
are themes, not detailed proposals that have been reviewed here.
Repository documentation is in English, following `CLAUDE.md`.

## 1. Product outcome and priorities

The person supervises tasks. They can understand what changed, what is happening, what is
blocking completion and whether a decision is needed, without opening each agent transcript.
This remains possible when agents forget progress tools or a concierge is unavailable.

Priorities, in order:

1. Improve the person's effectiveness: fewer unnecessary interventions, faster useful
   decisions, less time reconstructing context and less wasted agent work.
2. Keep state, delivery and authority trustworthy, including during failures and restarts.
3. Keep the implementation and agent-facing interface small.
4. Control orchestration cost relative to the benefit. Tokens are a measured design concern,
   not an absolute prohibition on useful wake-ups, explanations or coordination.

An extra supervisor turn that prevents three agents following an invalid plan is useful.
A concierge explanation that saves the person a transcript investigation is useful.
Repeated reminders that produce no new information are waste. The one reminder during the work, to an
agent that does not say where it is (SPEC, "No silent work"), stays in its turn and waits twice as
long each time it is ignored. Nobody gets it whose work advanced through the agents below it, and it
first waits a moment to end the answer of a HoneyPot tool instead of being a message.

### Six principles

1. **Observe by default.** Runtime events provide basic visibility without model cooperation.
2. **Preserve provenance.** Observed activity, declared progress and interpretation stay distinct.
3. **Account for each request.** Every accepted message has a destination or a visible outcome.
4. **Wake for a useful decision.** Batch routine news; react promptly to blocking information.
5. **Keep authority explicit.** Routing never turns another agent's suggestion into a human order.
6. **Measure usefulness and cost together.** Optimize user effort and completion, not token count alone.

## 2. Reconciliation with the existing implementation

| Idea or finding | Decision |
|---|---|
| Passive `AgentPulse` derived from events | Adopt. It provides observations, with explicit unknowns; it cannot guarantee semantic progress. |
| Per-agent inactivity instead of execution-wide activity | Adopt. Reuse the existing `last_activity` projection and distinguish known waits. |
| Native plans instead of duplicate progress reporting | Adopt. Harness support does not guarantee that a session emits a plan. |
| Hide `report_progress` for every native-plan harness | Modify. Prefer native plans, but keep the tool: it is also how an agent gives its name to the human. |
| Remove repeated `ASK_PROGRESS` injections | Adopt after passive visibility ships. No recurring progress interrogation. |
| Smaller tool catalogue | Adopt by stable session capabilities and actual contracts, not only live agent count or role names. |
| Unified agent, concierge and human delivery | Adopt as an internal module; no external broker or generic distributed bus. |
| Piggyback messages on existing exchanges | Adopt where the harness supports a reliable insertion point. Do not promise zero token cost. |
| Wake a supervisor before every child has finished | Adopt for blocking failures; optional batched completions for pipelines. |
| Infer exclusive file ownership from edits | Reject. Observation can identify overlap; it cannot establish a lock before a write. |
| Optional narrative updates | Adopt as an extension of `write_note`, without another mandatory reporting tool. |
| Supervisor before human for technical coordination | Adopt through explicit agent-directed questions; preserve the meaning of `ask_human`. |
| Task and global concierge cooperation | Adopt through shared projections and references, without concierge-to-concierge chat. |
| Continuous LLM surveillance of transcripts | Exclude. Use event-driven inspections and bounded excerpts when useful. |

### Verified starting points and limits

- `projection/lanes.rs::last_activity` already computes per-agent activity. `stall.rs::no_progress`
  currently uses execution-wide `updated_at`, which lets a busy sibling mask inactivity.
- `HarnessEvent::Plan` and `report_progress` feed progress. `documents.rs::RULES` still asks
  for an initial progress call; the name is coupled to reporting even when a native plan exists.
- `silence.rs` requests progress every 20 non-HoneyPot actions; `turn.rs::ask_progress`
  sends only when mid-turn delivery is supported. Long actions are not covered by this counter.
- Human/concierge messages use `Mailbox`; inter-agent messages use a separate `Vec<AgentMail>`.
  The running turn listens to the former. Inter-agent delivery depends on explicit reads or
  selected wake paths; pending mail alone is not a universal completion barrier.
- Automatic parent result delivery waits for all its children to finish. Explicit waits and
  reads exist, but do not provide an automatic early reaction to a sibling's failure.
- `task_concierge/wake.rs::finish` uses one `spoke` flag for the wake. A partial response can
  suppress fallback forwarding for an unhandled human message.
- Source-quote validation proves that a passage exists. It does not prove that the passage
  entails the answer or represents the latest applicable preference.
- The task concierge has a multi-agent attendance condition; its stuck-alert path differs.
  It receives selected thread entries and state, not a continuous view of current activity.
- Concierge sessions currently start fresh. Claude's connector supports replacing its system
  prompt, while the default appends instructions. The actual hidden prompt, cache behavior
  and token savings require measurement; numerical estimates in the brainstorm are unverified.

Sources: [progress rules](../src/crates/honeypot-engine/src/documents.rs),
[agent activity](../src/crates/honeypot-core/src/projection/lanes.rs),
[stall rules](../src/crates/honeypot-core/src/stall.rs),
[turn delivery](../src/crates/honeypot-engine/src/execution/agent/turn.rs),
[inter-agent delivery](../src/crates/honeypot-engine/src/execution/ctx/agents.rs),
[parent wake-ups](../src/crates/honeypot-engine/src/execution/team/wake.rs),
[concierge fallback](../src/crates/honeypot-service/src/task_concierge/wake.rs),
[tool catalogue](../src/crates/honeypot-mcp/src/tools.rs).

## 3. Responsibilities

| Owner | Responsibility |
|---|---|
| Engine | Lifecycle, delivery, waits, deadlines, cancellation, permissions and durable outcomes. |
| Supervisor | Technical decomposition, assignments, answers within its mandate, integration and replanning. |
| Task concierge | Explain the task, route human requests, retrieve established answers and expose unresolved expectations. |
| Global concierge | Cross-task overview, daily digest and prioritization suggestions from task cards. |
| Human | Preferences and decisions not already delegated, permissions, reviews and consequential actions under existing policy. |

Neither concierge becomes a second technical supervisor. This proposal grants neither
concierge additional execution rights. The existing external-content restriction remains.
The global concierge does not repeat the task concierge's handling of an individual request.

## 4. Passive activity and honest progress

### 4.1 AgentPulse

Add a pure fold in `honeypot-core` over normalized execution observations. A live incremental
fold and a journal replay must produce the same result. Reading a screen never rereads a
complete journal on every frame and never invokes an LLM.

`AgentPulse` contains:

- Stable `AgentRef` (execution and agent), label, lifecycle status and observation coverage.
- Last agent activity time; last accepted progress report time; last meaningful outcome time.
- Current action(s), start times, correlation ids and pending/completed/error outcomes.
- Observed activity category: exploring, editing, checking, coordinating, waiting or unknown.
- Explicit wait reason and target when known: human, permission, child, message, slot or quota.
- Bounded recent attempted/confirmed file changes, and last recognized check result.
- Declared plan, its source, revision and freshness. A report's timestamp is independent of
  whether its content changed; repeated identical reports do not count as meaningful progress.

Store facts and translation keys, not localized sentences, in domain state.
Keep collections bounded (initial defaults: 10 recent files and 5 displayed active actions).
Retain an overflow count and links to the transcript instead of silently claiming completeness.

### 4.2 Normalization and limits

Harness adapters normalize recognized tool names, inputs and results. Core folds normalized
facts and contains no provider-specific shell parser. Existing journal facts are reused;
add observations only when replay cannot otherwise recover the needed information.

- A read or search is evidence of exploration, not proof that the agent understood the result.
- An edit call is an attempted edit until its result confirms success.
- A check is passed only from a recognized completed result. An arbitrary shell command
  containing the word `test` is insufficient; show an unclassified command when uncertain.
- A running command with no output is an action in progress, not a frozen agent by definition.
- Tools may overlap. The most recent call does not imply that previous calls have finished.
- An unrecognized tool remains visible as an unclassified action.
- No elapsed-time heuristic asserts that an agent is reasoning or that a task is nearly done.

The UI identifies whether an explanation is observed, agent-declared or concierge-interpreted.
When an adapter exposes little information, show reduced coverage rather than invented detail.

### 4.3 Progress and labels

Prefer the native plan when available; use `report_progress` as a fallback. Resolve competing
sources explicitly: a native plan remains authoritative until cleared or superseded by an
explicit work revision. Never let a stale source silently overwrite newer work.

An agent need not report before its first read. Remove repeated action-count nudges once the
passive view is available. Missing or stale plans produce an honest display, not an automatic
loop of model prompts. An explicit human request for explanation may justify contacting it.

Labels are independent of progress: parent-provided label first, then a short deterministic
step/profile fallback. No model is started only to name a tab. Preserve the existing stable-label rule.

Task completion continues to come from document items or recipe steps, with the existing
single-agent exception. Never aggregate child step percentages or invent an ETA.

### 4.4 Anomalies

Evaluate inactivity per running agent, with a default of the existing 20 minutes. Known waits
have their own presentation and deadlines; sibling activity cannot reset this timer.
A long-running tool shows its duration and may produce a distinct long-action advisory;
it is never automatically killed because a silence threshold elapsed.

An old plan is an informational freshness indicator, not sufficient to declare a stall.
Repeated errors and loop limits retain their dedicated rules. Outcomes such as completed
checks, published artifacts and handled items improve context but are not proof that all work is correct.

Alert identity includes agent, rule and occurrence. Group related alerts into one task card,
retain their individual causes, and clear each cause when resolved. Dismissal persists for
that occurrence. Concierge failure or disabled settings never suppress factual alerts.

## 5. Reliable communication

### 5.1 One delivery module

Unify message transport behind an internal engine interface. Reuse journal storage and
existing sessions; do not introduce a broker, a general subscription language or another daemon.

An envelope has an id, exact author and recipient, task, creation time, optional reply-to,
related request/item/document reference, delivery class and optional deadline.
Broadcast is explicit; a shared agent profile name must not silently address multiple agents.
Authority comes from the authenticated author and existing rights, never the message text.

Lifecycle: accepted -> queued -> submitted to session, followed by either an explicit linked
reply/outcome, or an exceptional outcome such as expired, undeliverable, cancelled or interrupted.
Submission is not proof of reading, understanding or acting. Do not solicit model acknowledgments.

Journal one authoritative copy of content and typed delivery transitions in the appropriate
existing journal. Task views reference execution messages rather than duplicating their content.
Use ids to suppress duplicate enqueueing and outcomes. Transport after a crash may be uncertain:
show that state and do not claim exactly-once comprehension or replay uncertain commands blindly.

### 5.2 Delivery policy

| Class | Default behavior |
|---|---|
| Information | Batch at the next natural exchange; do not wake a sleeping agent solely for routine news. |
| Coordination requiring a reply | Deliver at the next supported safe point; wake a sleeping recipient that can answer. Track an explicit deadline. |
| Urgent intervention | Human-controlled interruption, or a separately authorized engine action. Agents cannot elevate themselves to human authority. |

Where supported, append a small marked message batch to an existing tool-result or next-turn
exchange. This piggyback delivery must preserve the tool result and match the actual adapter
protocol; it is not assumed to be possible on every built-in tool or harness.
Otherwise use supported mid-turn input or queue for the next turn. Do not interrupt and
replay a healthy command merely to deliver routine mail. The UI shows the delivery limitation.

Attach at most 5 messages and 2,000 characters to a routine batch initially; keep remaining
messages pending and disclose the count. Read tools expose full content on demand. A request
must not be marked fully delivered if only its header or truncated excerpt was supplied.
An urgent human instruction uses its existing dedicated path and is not delayed by these batch limits.

Unread requests requiring action prevent silent recipient completion: deliver them at the next
safe point, reroute according to authority, or mark them visibly undeliverable. Informational
mail alone does not keep an otherwise completed agent alive.
Keep `read_messages` for compatibility and explicit retrieval; agents never need to poll it.

### 5.3 Per-request concierge accounting

Replace the wake-wide `spoke` flag with outcomes keyed by incoming request/message id.
Concierge tools identify the request(s) handled. Replying to one question does not resolve
another instruction. Forwarding is confirmed only after the engine accepts the target message.
Reserve an outcome before an effect, then record success/failure, using ids for retry safety.

At wake completion or timeout, independently route every unhandled human instruction to the
agent in charge, release every unanswered human question, and expose every failed delivery.
A routing confirmation is generated by a template where possible; it need not consume a
second concierge tool call. Advance processed cursors only for handled or explicitly deferred
items, not simply because a prompt was constructed.

## 6. Reactive supervision and escalation

### 6.1 Child events

Keep batched successful results as the compatibility default. A blocking child failure wakes
its parent promptly without waiting for unrelated children. Non-blocking independent child
failures may be batched. The relationship is declared when spawning; default to blocking
when a child is assigned a required deliverable.

Add an opt-in batched-completion policy for pipelines: completed children may wake the parent
while siblings run. Initial completion debounce is 5 seconds; an active parent receives one
pending batch rather than a new session per child. A blocking failure bypasses this debounce.
Automatic child events and explicit waits share consumption ids so results are not handled twice.

An existing explicit `wait_agent` keeps its semantics. Introduce an opt-in `any` wait mode
for pipelines; urgent failure events also have to release the affected wait with a typed
interrupted-wait outcome and available child events. They cannot sit behind a wait for all.
Parents still yield scheduler slots while waiting; cancellation stops descendants as today.
No sibling is cancelled automatically unless an explicit dependency or existing policy warrants it.

### 6.2 Agent questions and human decisions

Preserve `ask_human`: it explicitly addresses the human and remains visible immediately.
No supervisor silently consumes it or chooses a human preference. The task concierge may
answer an already-established fact under the existing source policy and 120-second limit.
The human can answer first; the first valid answer wins and later responses are rejected.

For technical coordination, extend `send_message` with an optional reply expectation and
correlation id. The agent can address its parent and wait while yielding its slot, instead
of opening a human decision. Initially support one outstanding blocking coordination request
per agent; reuse wait infrastructure instead of adding a general workflow language.

Engine checks reject self-waits and cycles in known blocking relationships. A parent awaiting
that child can be woken to handle its question. Default timeout is 120 seconds; if no answer
arrives, return an explicit unresolved result to the requester and surface the blocker.
The requester can then use `ask_human`; no inferred answer or automatic preference escalation.

No extra LLM classifier is inserted before every question. Agent-facing instructions explain
the distinction between asking a colleague and requesting a human decision.

### 6.3 Dependencies and shared files

Start with relationships already available: parent/child, assigned items, expected outputs
and explicit reply waits. Show known dependencies and the immediate blockers of task completion.
A general artifact dependency graph and automatic pipeline scheduling are later work, justified
only by concrete recipes that cannot be expressed through these relationships.

Observed overlapping edits in a shared workspace produce an advisory. Resolve paths by actual
workspace identity so separate worktrees do not create false conflicts. Keep explicit claims
as coordination aids; they are not enforced locks. Shell writes and unknown tools mean coverage
is incomplete. Worktree isolation remains the recommended mechanism for concurrent writers.

## 7. Concierges and user-facing continuity

### 7.1 Shared state, distinct scope

Task and global concierges consume the same factual task cards: pulse summary, meaningful
changes, open requests, known blockers, last results and evidence references. They do not
exchange free-form messages or continually summarize each other's notebooks.
Notebooks remain optional contextual memory. Open obligations and delivery facts live in
structured projections, so forgetting a notebook update cannot lose a request.

Passive visibility applies to single-agent tasks too. Keep direct routing to a single agent.
An enabled task concierge may answer a human-requested task question or explain an anomaly
regardless of team size. Source-based automatic question triage retains its current multi-agent
scope initially; widening it to all single-agent questions requires an explicit product setting.

### 7.2 Useful wake-ups

| Trigger | Policy |
|---|---|
| Routine activity, phase change, successful tool | Update factual views; no concierge call. |
| Ordinary child completion | Notify its parent according to supervision policy; update the task card. |
| Human asks for an explanation | Wake the task concierge when enabled; provide fresh state, not a worker interrogation by default. |
| Agent asks the human | Existing bounded source triage, with immediate human visibility. |
| Agent publishes a document with questions | Show them to the human; no concierge call. |
| Human answers a question of a document | Message to its author at its next turn, else kept until an agent takes it; no concierge call. |
| Human asks about a passage | Message to its author with the passage; no concierge call. |
| Human keeps a private note | Nobody is woken or told, and no context ever holds it. |
| New actionable stall occurrence | Show a factual alert immediately; an enabled concierge may add one explanation. |
| Material change to an unresolved blocker | May justify a new explanation; do not repeatedly explain unchanged evidence. |
| A batch of work is over and changed something | Write its facts in the logbook at once; an enabled concierge adds one short note in the background, even with a single agent. A lost note is not retried: the human can ask for it. |
| Human asks for a small text (since the last visit, two versions, points, pull request) | One small job: no tool, 60 s, answer checked, kept in memory. Otherwise a stated reason, never a wait. |
| Global digest or cross-task question | One global analysis over task cards; do not wake task concierges to prepare it. |

Group non-urgent concierge events over 30 seconds; human messages start promptly. Questions
may share that window but the 120-second retention deadline includes queue and processing time.
One wake per task at a time; a new request is not delayed past its deadline by an existing wake.
Keep existing session duration, action-count and daily limits as backstops.
Budget or quota exhaustion degrades to factual state, direct routing and human questions.

### 7.3 Context and authority

A fresh session receives a compact self-contained snapshot plus relevant changes and open
items. Deltas alone are insufficient without retained context. Prioritize the triggering
question, current blockers and evidence references over historical thread entries.
Target 2,000 tokens of HoneyPot-supplied initial context for routine wakes, with bounded
on-demand reads and explicit truncation. This is a soft target; a useful decision can justify more.
Do not silently remove conflicting evidence or shorten a question into a different request.

Answers about current activity can inspect the pulse without messaging the worker. If evidence
is insufficient, say what is unknown. A worker contact is justified when the missing answer
helps a human decision, rather than solely to freshen a status label.

Source-based answers include document revision or message id. Quote existence is validated;
ambiguous, conflicting, stale or preference-setting material is left to the human. Concierge
interpretations stay labeled, with evidence links; they never overwrite runtime facts.

### 7.4 Two layers in the Thread

1. **Live state card.** Updated in place while work runs. Shows active work, known waits,
   freshness, recent outcomes and whether the human needs to act. Generated from facts and
   localized templates; no LLM is required. Each row opens the relevant agent, result or decision.
2. **Durable narrative.** Questions, material milestones, warnings, documents and conclusions.
   Preserve chronology and stable links. Ordinary tool calls remain in transcripts.

Extend `write_note` with an optional task-update audience and `milestone`, `warning` or `finding`
kind. Existing notes keep their behavior. A task update is optional, short, attributed and
non-blocking; it never creates a mandatory end-of-turn report. A warning needing a decision
still requires the explicit question mechanism. Rate-limit repeated updates in the live view,
retain accepted content in the journal and never silently discard human messages.
Publishing a narrative update does not itself wake a concierge or every teammate.

Display the factual card first. Concierge prose enriches it where useful. Important changes
may generate notifications under existing preferences; each action occurrence notifies once.
Ordinary phase changes update in place. The person can understand why the task is waiting
without needing the implementation's tool names or transport states.

## 8. Tool exposure and cost management

### 8.1 Small, stable session toolsets

Calculate visible tools from role, granted capabilities, harness support and required outputs.
Freeze the catalogue for a session, refresh at a legitimate session transition, and validate
every execution independently. Catalogue visibility is not authorization.

- Team management tools require actual delegation/worktree rights. Reaching maximum spawn
  depth does not remove tools needed to follow or integrate already-owned work.
- Communication tools remain available when peers can exist or a parent can be contacted,
  including across the task's runs. One live agent now does not prove communication is unnecessary.
- Verdict and artifact tools follow required contracts or explicit grants. Missing a loop or
  declared output is not sufficient to remove a previously supported, intentionally granted use.
- Prefer native progress instructions. Expose fallback progress when native plan support is
  absent/uncertain; a native-capable session emitting no plan still has passive visibility.
- Permission hooks stay callable through their authenticated path even if absent from the
  model catalogue. Verify this per harness before hiding the permission tool.
- Add task updates through `write_note`; avoid adding separate tools for heartbeat,
  acknowledgement, periodic summary or phase announcement.

Generate instructions from the same capabilities so prompts never require a hidden tool.
Existing YAML behavior stays compatible unless a future explicit migration changes it.

### 8.2 Budget and measurement

Use a shared machine-level concierge allowance with task/global breakdowns, existing daily
wake limits and quota controls. Account for concurrent wake reservations so they cannot all
admit work against the same remaining allowance. Reconcile estimates with reported usage.
If usage is unavailable, label it unknown; use wake/time limits rather than reporting zero.
In-flight usage can overshoot a token estimate; do not claim an exact hard cap without provider support.
When allowance is exhausted, explicit human analysis can use the existing user-controlled
override flow if provided; never bypass a limit silently.

Track concierge input/output, cached tokens when reported, orchestration message volume,
supervisor event wakes and reason codes. Record full provider-reported input usage for an
attributed wake, with cache information; do not assume cached context is free.
Mixed work/coordination turns are labeled mixed rather than assigned a fabricated exact cost.

Measure schema size before/after pruning. Explore a compact concierge session profile per
harness, including system-prompt replacement where supported. It must preserve permissions,
role isolation and functional behavior. Use the existing harness contracts, without a new
provider-specific inference client in the first delivery. Session reuse is an experiment,
not an assumed saving: growing context, isolation and caching can change the result.

Success is assessed through user effort and outcomes alongside cost:

- Time and transcript opens required to understand an unfamiliar active task.
- Human intervention count and time to answer genuine decisions.
- Blocking-child-failure-to-parent-reaction latency.
- Accepted requests with visible outcomes; unresolved delivery and stale-progress rates.
- False actionable alerts, duplicate notifications and unnecessary recipient wakes.
- Concierge/supervisor overhead by trigger, and total task tokens/duration for comparable work.

Establish baselines before setting a universal percentage target. Approve an increase when
it measurably improves completion or user effort; remove mechanisms that add cost without benefit.

## 9. Implementation placement, persistence and rollout

| Crate | Change |
|---|---|
| `honeypot-core` | Normalized observation types, pulse/message projections, pure anomaly and known-wait rules. |
| `honeypot-harness` | Adapter normalization, delivery capability reporting and reliable insertion points. |
| `honeypot-engine` | Unified delivery, wait handling, per-event parent wakes, rights and lifecycle effects. |
| `honeypot-service` | Concierge contexts, per-request outcomes, shared accounting and factual task cards. |
| `honeypot-mcp` | Capability-filtered catalogue, correlated messages and optional task updates. |
| `honeypot-client` / `honeypot-view` | DTOs and localized factual presentation derived from shared state. |
| `honeypot-desktop` | Live card and navigation, without orchestration business logic. |

Keep the delivery module deep: callers submit an envelope and observe outcomes; adapter
differences, queues and retries stay behind its interface. Pure folds share one replay/live
implementation. Do not introduce seams for hypothetical providers or generic workflow engines.

Durable messages, outcomes and request links follow append-only rules. Event format changes
bump `SCHEMA_VERSION` and provide an upgrade. Historical unknown delivery remains unknown.
Derived pulse cards are rebuildable caches, stored only in the data folder if persisted.
Service restart keeps the existing interrupted-run policy; durable obligations remain visible,
but no agent resumes or external action repeats merely because replay found a pending message.

### Delivery phases

| Phase | Reviewable result | Dependency |
|---|---|---|
| A: trust and visibility | Per-request concierge fallback; per-agent inactivity; pulse and factual live card. | Existing journals; add normalized observations only as needed. |
| B: dependable coordination | Unified tracked delivery, action-required mail outcomes, early blocking-failure wakes. | A; adapter-specific delivery tests. |
| C: useful assistance | Pulse-aware concierge, shared task/global cards, optional narrative notes, coordinated questions and pipeline waits. | B; preserve human decision semantics. |
| D: measured refinement | Capability toolsets, compact session experiments, tuned batching and cross-task explanations. | Usage baseline and compatibility tests. |

Remove recurring progress nudges in A only when passive visibility and honest unknown states
are available. Capability work may move earlier where it has no semantic dependency.
Do not build a general dependency graph, automatic edit lock or concierge chat network in these phases.

## 10. Acceptance scenarios

Use fake harnesses and deterministic clocks; no real LLM in engine/service tests.

1. An agent never reports progress: its current observed action and coverage are visible;
   no reminder session is started (it is asked in its own running turn, less and less often) and no
   completion percentage is invented.
2. A native plan exists: no duplicate progress instruction is required and the label is present.
   A native-capable harness emitting no plan still produces an honest pulse.
3. One sibling produces continuous events while another becomes inactive: only the latter
   receives the inactivity advisory. A known human/slot/quota wait is not called a stall.
4. A long check and overlapping tool calls are shown as pending until their correlated results;
   attempted edits and unrecognized shell commands do not become confirmed successful changes.
5. The concierge handles one of two human requests, then fails: the other independently falls
   back to the responsible agent. A failed forward is not a resolved request.
6. An inter-agent request arrives during running work: it is delivered at a supported point
   or visibly queued. Unsupported mid-turn input does not interrupt a healthy command.
7. An agent finishes with an unread actionable request: the request is delivered, rerouted or
   visibly undeliverable. Information-only messages do not prevent completion.
8. A required child fails while siblings run: the sleeping/waiting parent receives the failure
   promptly, yields slots correctly and can replan without waiting for every sibling.
9. Several children finish together: one completion batch is handled, with no duplicate result
   delivery through an explicit wait. Independent siblings are not cancelled automatically.
10. A child asks its waiting parent a technical question: the parent can answer without a
    wait cycle. A timeout is explicit. `ask_human` remains immediately visible to the person.
11. The human answers during source triage: the concierge cannot overwrite the answer or
    approve a permission/review. A valid quote with ambiguous relevance is not guaranteed sufficient.
12. Concierge disabled, out of budget or unavailable: pulse, alerts, direct messages and human
    decisions remain usable. Concurrent wakes respect reservations and unknown usage is labeled.
13. Restart/replay preserves accepted requests and visible uncertain delivery without duplicating
    messages or automatically repeating external work. Old journals still open.
14. Tool pruning retains required outputs, permission hooks and parent communication; prompts
    reference only available tools. Existing delegation rights do not disappear implicitly.
15. Task updates preserve attribution and chronology, live activity does not flood the Thread,
    and the same factual state feeds the UI, task concierge and global digest.

`SPEC.md` (progress, Thread, MCP tools, section 17) and the UX specification describe what is implemented.
Where they differ from this document, they win.
