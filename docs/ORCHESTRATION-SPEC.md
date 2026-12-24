# Internal orchestration, progress and concierges

Status: phase A is implemented, the core of phase B and two parts of phase C (see "State of the
implementation" just below). The rest of C and phase D are still proposals: nothing of them runs.

### State of the implementation

| Phase | State |
|---|---|
| A: trust and visibility | Done, with the gaps below. |
| B: dependable coordination | Early failures and tracked agent mail done. The rest is listed below. |
| C: useful assistance | Two parts done: questions that wait for their answer, facts in the prompt of the task concierge. |
| D: measured refinement | Not started. |

Done in A: outcomes per concierge request (5.3), `AgentPulse` (4.1, 4.2), native plan before
reports and no recurring nudge (4.3), inactivity per agent with known waits and the long-action
advisory (4.4), the live state card (7.4, first layer). Acceptance scenarios covered by tests:
1, 3, 4 and 5; 2 for the plan part.

Gaps of A:

- Messages of the human that the task concierge has not handled yet are kept in memory. When the
  service stops during a wake-up, they stay visible in the thread but nobody routes them again.
- Alerts of one task are separate cards, not grouped into one (4.4).
- A harness that gives no id to its calls has reduced coverage: the screen says so. Only its last
  call is known, when it is a wait, until the agent does anything else.
- Only `run_check` is recognized as a check. Harness adapters do not normalize tool names; the
  core recognizes a short list of them.
- The label of an agent still comes from its parent or its first report (4.3): there is no
  fallback from the step.

Done in B:

- Early failures (6.1): an agent whose child fails is woken up at once, once, and is told which
  children still work; nobody else is stopped. `wait_agent` is released the same way
  (`failed_meanwhile`). **Difference with 6.1**: every child is needed by default, whether or not it
  has a declared deliverable. `optional: true` in `spawn_agent` makes its failure wait for the
  others. After a restart of the service, an optional child counts as needed.
- Tracked mail (5.1, 5.2): each message between agents has an id and is journaled with its outcome
  (`submitted`, `answered`, `undelivered`). A request (`needs_reply`) and the answer to one
  (`reply_to`) wake their reader up, and it does not finish before it has received them. News does
  neither. The author of a request that never reached its reader is told, even in another run of the
  task (`dev-1 of <run>` is its address). An answer is accepted for the author of the request only. A
  name held by several live agents is refused with their ids. The Thread shows the requests that wait for an agent, and those
  an ended agent never received.

- A tool call that waits only looks at what arrives. It takes it, and journals it as received, once
  the slot of the agent is back: a call cut before that loses nothing. News that ends one
  `wait_agent` ends the others the same agent made at the same time.
- After a restart of the service, the journal says again how each agent that goes on stands (asleep,
  queued, waiting for the human), and unread mail reaches its reader.

Acceptance scenarios covered by tests for B: the request received before the end, the news that holds
nobody back, the lost request told to its author, the early failure, calls cut on the way, calls made
together, requests between two runs, and two restarts in a row.

Gaps of B:

- Mail is handed over between two turns, or with `read_messages`. It is not joined to tool results
  (5.1), and there are no batch limits, no deadlines and no expiry (5.2).
- Human messages, results of children and agent mail still have their own queues: the outcomes are
  shared ideas, not one module.
- A step whose `complete_step` was accepted ends even with unread requests. They are reported as
  never received.
- An answer is journaled as received when the tool returns it. If the connection of the agent breaks
  at that very moment, HoneyPot does not know that the agent never saw it.
- A `wait_agent` that starts just after another one brought news is not ended by it. Two calls made
  together can meet this when the news was already there: the second one waits for its own agents.
- No `any` mode for `wait_agent`, and no per-completion wake for pipelines (6.1).

Done in C:

- Questions between agents (6.2): `wait_seconds` in `send_message` waits for the answer, 120 seconds
  at most, and gives the slot back meanwhile. One question at a time. Refused when the other agent
  already waits for the caller, directly or through others. No answer in time: the caller is told so
  (`unanswered`). `wait_agent` ends early when another agent asks something, so a parent can answer
  the child it waits for. Acceptance scenario 10 is covered by tests.
- The prompt of the task concierge gives, for each agent, what its events show (7.1, 7.3): running
  actions, known wait, last file, last check, requests, last sign. It is told not to write to an
  agent only to learn where it is.

Gaps of C:

- An unanswered question is not shown to the human as a blocker of its own: the Thread only counts it
  among the requests that wait. The caller decides to use `ask_human`.
- An agent in the middle of a turn receives a question when its turn ends, or in `wait_agent`: a long
  turn makes the question run out of time.
- A question to an agent of another run cannot be waited for.
- Between two runs, a "lost" notice can arrive twice, when a run ends while the human still talks to one
  of its agents. It can also be missing after a restart, when the reader's run ends before the author's
  run is resumed.
- The global digest does not have the facts of each agent yet.
- The size of the prompt is neither measured nor limited to the 2,000 tokens of 7.3.
- Nothing of the optional narrative updates (`write_note` with an audience, 7.4 second layer).

Next, in this order:

1. C, optional narrative updates (7.4, second layer): `write_note` with an audience and a kind.
2. C, the same facts for the global digest (7.1).
3. B leftovers: `any` in `wait_agent`, mail joined to tool results where the harness allows it.
4. D: a baseline of usage first (8.2), then toolsets filtered by capability (8.1).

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
Repeated reminders that produce no new information are waste.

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
| Hide `report_progress` for every native-plan harness | Modify. Prefer native plans, retain a fallback when a session has no dependable plan channel. |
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
| New actionable stall occurrence | Show a factual alert immediately; an enabled concierge may add one explanation. |
| Material change to an unresolved blocker | May justify a new explanation; do not repeatedly explain unchanged evidence. |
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
   no recurring reminder session is started and no completion percentage is invented.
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

Before merging this proposal into `SPEC.md`, reconcile its progress/nudge paragraph, Thread
rules, MCP tool contracts and section 17 with the decisions above. Update the UX specification
for the live card, freshness and delivery outcomes. Keep this proposal marked as proposed until
that integration is explicitly reviewed; the main specification is not silently overridden.
