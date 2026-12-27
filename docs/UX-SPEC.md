# HoneyPot — Usability improvements

Proposed product behavior · 23 December 2026 · Desktop (GPUI)

**Implemented** under a title below: the behavior is in the app. No mark: to do, or not checked in full.

[Product scope and priorities](SPEC.md#later-next-steps) · [Design system](../DESIGN.md) · [Follow, understand, act](#follow-understand-act) · [Acceptance scenarios](#acceptance-scenarios)

A person returning to HoneyPot should know within ten seconds how many tasks need them, why the first one is waiting and what they can do next. After answering, they can continue through the remaining decisions or return to their previous work.

This document specifies the target interactions. [SPEC.md](SPEC.md) defines task states, permissions and execution rules. [DESIGN.md](../DESIGN.md) defines visual tokens and existing controls. The examples below use French copy. Ship both French and English through `honeypot-i18n`.

| Order | User outcome | Scope |
|---|---|---|
| P0 | Read the main content, understand consequences and respond safely | Board layout, verdicts, permissions, launch, recovery, Discussion and editors |
| P1 | Work through several tasks without losing context | Settings autosave, queue, compact list, search, excerpts, evidence and feedback |
| P2 | Compare changes and manage parallel work | Files, worktrees, conflicts and previews |

## 1. Board

### B1 · First screen · P0

**Partly implemented:** the digest starts folded when it would hide the actions of the first row, and a manual choice wins for that digest.

Keep the Board as the default destination. The initial reading order is the same at every width.

1. **Live summary and scope.** Show active tasks and tasks needing the human, with the current project or group filter. If none need attention, say so explicitly.
2. **Since the last visit.** The band of counts (F2). When a concierge digest is available, show its publication time and keep refresh accessible.
3. **Your turn.** Count, queue entry and view controls, followed by the first actionable row. Hide the group and queue entry at zero. Keep the view controls available above the remaining groups, preserving their order and remembered folds.
4. **To watch.** Tasks that stopped or slowed down without needing an answer yet. The band is absent when it is empty.
5. **For later.** A separate bottom drawer. Keep drafts and agent proposals distinguishable. Reserve its height when sizing the main view.

Illustrative layout with a collapsed digest and two columns. The examples describe actions and hierarchy, independent of exact label widths.

```text
14 tâches en cours, 8 t’attendent                         [ Tous les projets ▾ ]
Depuis ta dernière visite · 3 tâches terminées       [ Point d’il y a 2 h ▾ ]

À toi · 8                           [ Traiter les 8 tâches ]   [ Cartes | Liste ]

Thème sombre du back-office      5 h     Vider le cache des projections   11 min
Inwink Front · Relecture                 HoneyPot · Tests en échec
Le thème est perdu au rechargement.      2 tests de projection ont échoué.
[ Voir le blocage ]                      [ Réessayer ] [ Voir les erreurs ]

Pour plus tard · 5 brouillons · 3 propositions                                ▴
```

**Fit the first row before expanding the digest.** Measure the available client area after the header, banners, filter, group controls and drawer. Use the actual localized button heights. If an expanded digest would hide any first-row action, start it folded. If space is still short, reduce intervening gaps and secondary metadata, then reduce the number of columns to avoid wrapped buttons. Keep the decision, project and consequences readable.

- Keep one to three columns based on usable width. Changing a window's size must preserve the focused task.
- A manual fold or expansion wins for that digest, including after navigation. Reconsider the default for a new digest. Never move a button under the pointer when a digest arrives or expands automatically. Defer the layout change if a person is interacting with a card.
- A collapsed “Your turn” keeps its amber count and queue entry. A manually opened “For later” uses at most half the page and has its own scroll. Closing it restores the prior card position.
- A missing, disabled or failed concierge never delays the Board. Keep any refresh error beside the digest. Keep service disconnection visible even in a short window.

### B2 · Counts and time · P0

Use the same counting rules on the Board, in the Thread's task list and in Projects. Count a task once per scope, even across several linked projects or runs.

| Label | Count or time reference |
|---|---|
| Active | Your turn + Moving without you + Waiting |
| Your turn | Distinct tasks requiring a human decision or recovery. A task with three requests counts once and shows “+2 autres demandes”. |
| To watch | Tasks taken out of Moving without you or Waiting because something looks wrong. They stay in the active count, once, and never in “Your turn”. |
| Waiting | Tasks waiting for a slot, quota reset, scheduled launch or resume. A scheduled task waiting on a prerequisite stays here. |
| For later | Unscheduled drafts, including blocked ones, and proposals counted separately. Neither inflates the active count. |
| Since your last visit | New requests, finished tasks and documents published after the visit mark (F2). On first visit, omit the comparison. |
| Concierge digest | A historical snapshot with date and scope. Label an installation-wide digest when viewing a single project. Keep its old totals inside the expanded text. |

Apply a filter to the heading, groups, queue and recent activity together. A historical link opens the task in its current state. An answered question can be read but cannot be answered twice. With no matches, show the selected scope and “Effacer les filtres”. With no projects, offer to add one. With projects but no tasks, offer to create one.

The expanded activity view links each event to its task, agent or decision. Keep this available from the journal even when the concierge is off. Returning from a decision to the Board continues the same visit.

When the service disconnects, mark counts as last known, retain unsent text and disable actions that require live state. On reconnect, refresh pending requests before enabling answers.

### B3 · Decision cards · P0

Lead with the task title, project, wait time and reason. Put the consequence before any approval. Keep the first blocker visible even when the summary is long. Show at most two direct responses and a route to the full context. Opening the card never submits an answer.

| Situation | First action | Other action or detail |
|---|---|---|
| One or two short, complete choices | Show the choices with equal weight | Keep the full question accessible |
| More choices, long text or free answer | Open the complete question | Never present a subset as the complete choice |
| Permission with clear, limited scope | Allow once or deny | Show the exact command and scope on request |
| Deletion, publication, broad or unclear permission | Inspect the command and its target | Decide in the full permission card |
| Plan | Read the plan and the steps that follow | Keep direct approval when the consequences fit |
| Result review | Apply R1 below | Include the next step or closure |
| Failed step | Show the failing check and a recovery action | Expose the error and the effect of retrying |
| Interrupted run | Resume | Offer the existing group resume only for eligible runs |

While the concierge checks a question (§17), keep it accessible in the Thread. It joins the queue when handed back or timed out, unless already answered. An active alert on the same run accompanies the request. An alert from another run names that run. The alerts of one task share one card: their count first, then each cause with its agent and its actions. Remove resolved alerts from the decision area. Use words and icons for state, amber for attention, and the normal primary button for the next action.

### B4 · Compact list, filters and dependencies · P1

**Partly implemented:** the compact list, with its filter chips and their counts (F1); the search by title, ticket or branch on the Board and in the task list of the Thread, with its count, its clear action and its empty state; the count of the tasks that wait only for this one, with its links and its sort.

- Switching between cards and list preserves scope, order, folds, selection and the top visible task. In a row, keep title, project, wait reason, age and next action visible. Move progress and counts into details first. Keep the card's safety rules in both layouts.
- Keep the project picker searchable. Separate filter choices from project creation. Constrain the menu to the available height with a scrolling result list, visible search and reachable footer. Distinguish project counts from active task counts. A project with zero active tasks stays selectable.
- Search within the current scope by title, ticket or branch. Display the filtered count and a clear action. When a multi-project task matches several branches of the tree, open the same task from any match.
- Default to overdue requests, then longest waiting. Allow sorting by number of tasks whose **only remaining direct prerequisite** is this task. Keep overdue items first. Link to the dependents. For A → B → C, A counts B only. If approval starts a push, B still waits until A succeeds.

### B5 · Work through decisions · P1

**Implemented.**

1. **Enter.** “Traiter les 8 tâches” starts with the filtered tasks in Board order. Save scope, scroll anchor and focus. Identify each request by its run and request ID. Include recovery cards without requests by task and run. Use separate task and request positions, e.g. “Tâche 2 sur 8 · demande 1 sur 3”.
2. **Inspect.** Open the task, command, report or diff and return to the same queue item. Show the submitted response inline while saving. Disable duplicate submissions. A failed submission preserves the draft and keeps the item selected.
3. **Continue.** Advance only after confirmation from the service. Focus the next heading, never an answer. Skip requests already handled elsewhere. Keep new requests behind a visible “Nouvelles demandes” control until the user includes them.
4. **Pass.** Move the current request to the end of this visit's queue. After one pass through the other items, show the deferred count and offer to revisit them. Never cycle indefinitely or change the underlying task priority.
5. **Leave.** Show handled, deferred and newly arrived counts separately. Restore the original task or its nearest surviving neighbor. Exiting early, changing filter or pressing Escape leaves unanswered requests open. No bulk approval.

## 2. Review and permissions

### R1 · One verdict across entry points · P0

**Partly implemented:** one rule for the Board, the task list, the Thread, the review and the command palette, first blocker included. The revision is checked when submitting: an answer to code that changed is held back until the human saw the changes.

Match the verdict to the pending review, run and code revision. The Board, compact list, Thread, queue, palette and keyboard all apply the same rules.

| State | Card and Thread | Full review |
|---|---|---|
| Approved, final gate | “Relire” and “Valider et fermer” | Confirm closure and wait for the run to finish |
| Approved, more steps | “Relire” and “Valider” with the next step named | State whether this will publish changes |
| Corrections requested | First blocker and “Voir le blocage” | Lead with “Demander des corrections”. Make “Approuver quand même” an explicit override. |
| No agent verdict | “Aucun avis de revue” and “Relire” | Allow an informed human decision |
| Verdict loading, unavailable or files changed | State the reason and offer to refresh | Resolve freshness before accepting an approval |

A refresh during review preserves the comment. Revalidate the pending request and revision when submitting. If either changed, show what changed and leave the new decision unanswered. The `A` shortcut cannot silently override a blocker. When an override is required, focus its explanation and require explicit confirmation.

### R2 · Full review and return · P0 / P1

- **P0.** Provide “Retour au Tableau”, “Retour au Fil” or “Retour aux décisions” according to entry point. Escape closes the innermost menu, draft editor or dialog first. From the review itself, Escape returns to the origin. Retain the unsent draft for the same request, including after a cancelled navigation.
- **P0.** Keep verdict, primary action and access to the diff visible. When the file index crowds the code, collapse it into a searchable file picker. Retain the selected file and line. Prefer a single diff column before forcing two narrow ones. Support horizontal scrolling for long code lines.
- **P1.** Put failed and unverified criteria first. Show separately what an agent claims and what a check demonstrated. Open the linked test output, screenshot or diff at the relevant location. Mark evidence tied to earlier code as outdated. Offer a guided order with mechanical edits last.
- **P1.** Collect range comments alongside the global message. Prefill blockers only in an empty draft. Show the count and preview the combined message before one submission. On the next pass, offer “Depuis ma dernière relecture” and the full diff. Preserve original excerpts for comments whose lines have moved. **Implemented**, except the preview of the combined message: ranges with the mouse and the keyboard, changes and comments of the last review, files changed by hand listed above the buttons.

### R3 · Permission details · P0

Show the requesting agent, task, reason, repository, effective working directory and target before the response. Distinguish the agent's stated intent from the commands. A directory change inside a command must be visible. Keep writes, deletions and publication expanded. Repeated reads may fold.

For long commands, scroll the details within the available area. Keep the target and response bar in view. Reduce an empty conversation composer before hiding permission controls. Show the effect and saved scope of any persistent permission next to its button. Never preselect a permanent grant.

## 3. Start, follow and finish a task

### T1 · New task, Prepare and Launch · P0

**Implemented.**

- Say what each choice does. “Créer” saves for later. “Créer et lancer” starts after validation and attachment upload. Keep one paste hint. Use the other line for the selected recipe's effects, e.g. “2 validations · envoi de la branche · création d’une PR”.
- Selecting a recipe, repository or working mode updates the summary. Use checkboxes and a selected count for multiple repositories. Show the branch for each repository when working in place. Explain that concurrent edits may appear in the same diff.
- Show a planned start, outstanding dependency, quota pause and unsupported action as distinct conditions. Identify the affected step and offer a remedy in place. Keep draft creation available. Apply [the pre-launch rules](SPEC.md#before-launch) even if a run starts from Projects or a shortcut.
- Keep the user's text, attachments and project links after a failed launch. If a task already exists, retry against it. Return to the source with the original input focused and a link to the new task.

### T2 · Thread, agent and technical details · P0 / P1

- **P0.** While a decision card's action is visible, omit its duplicate in the header. When the card leaves the viewport, show the same action there. Preserve the focused control while the user is tabbing. An empty unfocused composer collapses to one line in a short view (implemented). Never collapse typed text or pending attachments.
- **P0.** Distinguish sending a task message from answering a question. If the service will treat the message as the answer, identify the question and recipient before sending. In an agent tab, show who receives the message and whether it is queued, sent immediately or resumes a finished agent.
- **P1.** Keep search, selection, reading position and draft per tab. When the user scrolls up, signal new content without moving the viewport. In a collapsed rail, reveal title, project and reason on keyboard focus as well as hover.
- **P1.** “Joindre la sélection” puts only the selected terminal output, file lines, diff or message in a draft. Show source folder, recipient and excerpt. Allow editing, redaction and removal before sending. Preserve the excerpt if the source changes.
- **P1.** A failed step links to the relevant error in Technical details. Identify the run and step, preserve the log filter and provide a return path to the decision. Put raw diagnostics behind a short explanation.

### T3 · Stop, roll back, close or delete · P0

State the consequence in the confirmation. Distinguish stopping work, restoring a checkpoint, releasing resources and deleting history. List affected repositories and any uncommitted changes. Reconfirm if the loss estimate changes.

After closing, group the report into released, kept intentionally and failed. Keep the task closed on cleanup failure. Offer to retry cleanup and open the affected folder. Recheck retained work on retry. Never present an unmerged branch kept for safety as an error.

## 4. Navigation, setup and configuration

### N1 · First run and recovery · P0

Keep the next useful action visible while install instructions scroll. When no supported CLI is detected, show “Vérifier à nouveau”. With one working CLI, allow setup to continue and identify which recipes require a missing tool. Distinguish installed, signed in, unavailable and unknown status.

On service failure, lead with a remedy supported by the diagnostic. For a known invalid YAML location, show the relative file and line, offer to open the file, then retry. For an unknown failure, keep the exact message accessible. Only offer a log link when the app can open it. Preserve the chosen root on retry.

### N2 · Projects and search · P1

**Partly implemented:** `Ctrl+K`, its results and the actions after `>`. To do: the counts of the Projects page that open the Board, and the “+” of a project row.

- In Projects, let a count open the corresponding scoped Board group. Returning restores the expanded tree, query and row. Keep the full wait reason available on focus when a row truncates it.
- Reserve the project row's “+” for creating a task in that project. Keep adding a project and changing its settings separately named. A new task from a group shows which projects it covers before launch.
- `Ctrl+K` searches tasks, closed history, tickets, branches, projects, agents and documents. Show scope on each result. A leading `>` offers actions on the selection. Opening a result never approves, publishes or deletes anything. Preserve terminal bindings when it owns focus.

### N3 · Discussion · P0

**Implemented:** the two drawers, the picker of the chats, the title on two lines, and the draft kept through a resize.

The conversation keeps priority over both side panels. Size it from the space **after** Configuration navigation. When space runs out, adapt the layout in this order.

1. Move project details, changed files and permissions into a labelled drawer.
2. Collapse the chat list into a picker that retains the selected chat and project.
3. Move secondary actions to a menu. Limit the title to two lines with its full text available on focus. Keep Stop reachable while an agent works.

At every supported width, show the current conversation and composer together. A long word or filename cannot turn the heading into a vertical stack of characters. Resizing and opening either drawer retain the draft and scroll position. “Créer une tâche” opens a draft linked to the chat for inspection before launch.

### N4 · Settings and editors · P0 / P1

- **P0.** In Orchestrations, measure the form after navigation and item list. Collapse “Déroulé” before it overlaps fields or YAML help. Switching between form, graph and YAML keeps one draft and the same selected step. Jump from a validation error to its field or YAML line.
- **P1.** In Agents, put a missing CLI notice on affected agents and recipes. When the selected agent uses a working CLI, show its own status first. Show whether editing changes a shared definition or a project override, with affected recipes accessible.
- **P1.** In Project settings, distinguish removing a repository link from deleting files. Keep paths, inherited concurrency limits and effective values available without forcing the user into YAML.
- **P1.** In Concierge settings, distinguish the global digest from task-level questions. For a disabled concierge or exhausted budget, show which alerts continue and when processing can resume. Muting notifications leaves unread markers and pending decisions visible.

<a id="settings-autosave"></a>

### N5 · Autosave throughout Configuration · P1

Every editable setting saves automatically. Remove Save and Apply buttons, disk icons, dedicated save bars and routine “Save before leaving?” dialogs. Keep the space for the actual settings. The rule covers Projects (including repositories and `AGENTS.md`), Agents, Orchestrations, chat preferences, This machine and Concierge (including the digest time and agent definition). Form and raw YAML views share one draft per definition.

| Interaction | When to persist |
|---|---|
| Toggle, picker, stepper, completed reorder | Immediately after the choice. Save dependent changes such as harness, model and effort together. |
| Text, numbers, time, instructions and YAML | After 600 ms without typing. Restart the timer on each edit. Wait for text composition to finish. |
| Leave a field, switch item or page, close the window | Flush pending valid edits immediately to their original target. Do nothing if unchanged. |
| Switch between form and YAML | Keep the latest draft, selection and validation messages. Never regenerate invalid YAML from an older form. |

**Quiet feedback.** Show nothing at rest. For a slow write, show “Enregistrement…” beside the affected section. A brief “Enregistré” may appear there after confirmation. No toast, layout shift or focus change on success. Allow ordinary Undo after autosave. Reverting an edit follows the same validation and autosave rules.

**Protect the user's text.**

- Validate the whole affected document before atomic replacement (§4). Keep incomplete input in the editor and the last valid configuration in effect. Show the problem at the field or YAML line. Correcting it resumes autosave automatically. An invalid document does not block unrelated settings.
- Serialize writes per target. If the user keeps typing, persist the newest valid draft after the current write finishes. A late reply cannot replace newer input, reset the caret or mark a different item as saved.
- On a write failure, keep the draft, show “Non enregistré” with the cause and offer “Réessayer”. On an external edit, pause writes to that document and offer comparison, reload or explicit conflict resolution. Never overwrite another editor's changes silently.
- Changing pages keeps unresolved drafts attached to their original item, with a visible error marker and a way back. On exit, wait for pending writes. Only interrupt if an unresolved edit would be lost. Offer to return to the edit or explicitly discard it.

**Actions stay intentional.** Creating or deleting an object, revoking a permission, restarting the service, sending a message and launching work still require their own action. Explain when a saved setting takes effect, such as the next run, next concierge wake-up or service restart. Keep the existing editing rules for task descriptions and repository files outside Configuration.

## 5. Files, Git and previews

### G1 · Concurrent edits and conflicts · P0 / P2

- **P0.** When a file changes during editing, offer “Comparer” before replacing either version. Label the in-memory draft and on-disk version with repository and branch. Keep the draft recoverable and recheck the disk version before overwriting. Cancelling leaves the file untouched.
- **P2.** Distinguish a possible overlap in two worktrees from a confirmed Git conflict. The first links to both changes without blocking work. The second names source and target branches, lists unresolved files and opens the first conflict. Refresh status after an external resolution.
- **P2.** Display repository, source branch, destination and scope beside Commit, Push and Merge. After an action, update only the affected branch and keep failures beside the action. Link to the PR, latest tested revision and failed check when available.

### G2 · Preview · P2

Label the preview by task, worktree, branch and actual listening port. If two variants run, distinguish them before opening the browser. When no server is ready, show starting, stopped or failed and link to its output. A selected component or screenshot opens as reviewable context in a correction draft.

## 6. Shared interaction rules

**Implemented for what covers the page:** every dialog, confirmation, covering drawer and enlarged picture takes the keyboard, keeps it, closes one layer at a time with Escape and gives the keyboard back. See “Focus and keyboard” in [the design system](../DESIGN.md).

- Tab order follows the reading order. Give each icon an accessible name, a tooltip and visible keyboard focus. Expose status in text as well as color. A tooltip may explain a control, but consequences of approval or data loss must be visible without hovering.
- Keep shortcuts local to their context. Letters such as `A`, `R`, `J` and `K` remain text while typing. Escape dismisses one layer at a time and restores focus. Preserve the existing macOS modifier convention.
- Keep the selected object stable when updates arrive. If it disappears, explain why and move focus to a neighboring heading. Never move focus to a destructive or approving control.
- Preserve the current language, long names and scaling when measuring available space. Use the actual pane width. When space runs out, fold secondary panels before clipping controls or obscuring the main content.

<a id="follow-understand-act"></a>

## 7. Follow, understand, act

The rules are in [SPEC.md](SPEC.md) §8 and §17; here, where the human does each thing. The words and the counts are worked out in `honeypot-view`, so the app and the phone say the same.

### F1 · Read the Board · P0

**Implemented.**

- A card carries one sentence and one measure. Resting the pointer on it, or Space, opens its preview, which can be kept on the right. Enter or a click opens the task.
- A switch shows **cards** or **one line per task**. The list keeps its filter chips over it, the arrows move from line to line, and a permission can be answered on the line.
- On Windows, the icon on the task bar shows how many tasks wait for the human.
- When the service stops answering, the page stays, says from when its state is, and reconnects by itself.

### F2 · Come back · P0

**Implemented.** Open the Board → the band says what is new since the mark and what is still to look at → a count keeps only these tasks → open one (its card is marked as new until then). “Mark all as seen” moves the mark and can be undone. “What happened?” asks the concierge to tell it.

### F3 · Understand a task · P0

**Implemented.**

- The first page of a task shows the conversation, with a **logbook card** for each batch of work: the latest is open, the others take one line. A card of text can be corrected in place; its facts cannot.
- Beside it, “Where it stands”: who works, the steps, the logbook, the documents, the points, the private notes, and the files an agent wrote without publishing them. In a narrow window it is a band over the conversation.
- An agent that goes in circles has its card: what shows it and its tries; look, write to it, or hide the alert.

### F4 · Read a document and react · P1

**Implemented.**

1. Open the document tab: what it says in short, what changed since the last reading, the questions that wait, then the text and its outline. Two versions are compared in one text.
2. Answer a question with one click or one's own words. An answer no agent read yet can be changed.
3. Select a passage: keep a private note, ask the author, keep a remark for the review, or add a point. What was done is said, with “Undo” while unsent.

### F5 · Note, send and judge points · P0

**Implemented.**

- **Note**: in the “Points” tab of the task, from a selection in a document, a file, a message or a terminal, or from any program with the shortcut (a small window; the choice is a point or a new task). Pictures go beside the words. Noting never starts an agent.
- **Send**: tick points → the band says who gets them and offers the other ways (now, at the next batch, with the review, as a new task).
- **Follow**: the tab lists what waits for the human first, then what can be sent, then what is handled. An open point shows each round: the answer, its proof, the opinion of the human.
- **Judge**: “good”, or “to do again” with a note. The points to review of all tasks have one page, from the Board.

### F6 · Look over the work · P0

**Implemented.** The review shows the requests one by one, the code of the open one at the right and the decision at the bottom (§8, “Guided review”). Asking for corrections takes the promised points along. Approving with points open asks what becomes of them. A service that sends no guide gives the review without it.

### F7 · Ask an agent to read it first · P1

**Implemented.** In the head of the task, or “Ask for a review at the end” at launch → the window says who reads what → the task moves forward alone, and the review can be stopped → its summary and remarks beside the report of the agent → tick remarks: fix, keep as points, or set aside. A remark opens its place in the changes. The human still gives the answer.

### F8 · Work with a team · P2

**Implemented.**

- A plan whose parts can move at once offers “Start 3 agents?”, with the parts, the model of each, and keeping a single agent.
- The team takes the place of the conversation: one row per agent, when it worked and waited. A failed agent, two versions of a file to settle, or a file changing in two copies has its card.
- Once over, the team keeps a tab of its own.

### F9 · Hand the work over · P2

**Implemented.** On a task that succeeded or waits for review, “Copy as a pull request description” opens on a text at once; the concierge then writes it better. Choose the language, read, copy.

### On the phone

**Implemented:** F2, F3, F4, F5 (no shortcut), F6, the compact list of F1, the review by an agent and the team. Two versions of a file are read on the phone, which says what to keep; they are edited on the PC. What a phone may not do is listed in [phones.md](phones.md).

## Acceptance scenarios

These are targets for the proposed changes. Use [the hidden desktop driver](../scripts/drive-hidden.ps1) with `--mock` for layouts. Scenario names below are `--screen` arguments. Use controlled service fixtures and the fake harness for races, failures and state changes that a static demo cannot exercise.

Check both languages. Start at 1440 × 920 screen pixels and repeat layout cases at 1280 × 820 and 1920 × 1050. Include a wide 2560 × 1400 pass and Windows scaling at 100% and 150%. Record the scale with each capture. The first-row targets assume default folds, a closed drawer and no blocking service banner.

| ID | Starting point and action | Pass condition |
|---|---|---|
| B1 | `board`, eight tasks waiting, dated digest | At 1440 × 920 the first two cards' actions are fully visible without scrolling. At 1280 × 820 at least the first action and reason fit above the drawer. Manual digest expansion survives a round trip. |
| B2 | `home-empty` with an older digest mentioning pending decisions | The live heading explicitly says nothing awaits the user. No queue entry appears. Historical text is dated. |
| B2/B4 | `menu-project`, filter to one group, then clear it | Counts agree with distinct task IDs. Switching views keeps the filter. Every menu action remains reachable. |
| B3/R3 | `task-waiting`, inspect a multi-command permission | The command target, scope and response controls remain accessible. The empty composer never covers them. |
| B5 | Two requests for one task, one answered elsewhere, one deferred | No duplicate answer or automatic approval. Deferred work stays open. New arrivals leave the focused item stable. |
| R1/R2 | `board` → review the dark theme → Escape | The lost theme preference is visible before approval. The override requires deliberate action. Escape returns to the same Board card. |
| R2 | `review-changes`, edit feedback, then change revision | Preserve the draft, flag outdated evidence and retain the original locations of comments. |
| R1/R2 | `review-moving`, wait 3 s, approve | The answer waits. The files changed by hand are listed. “Regarder” and “Approuver avec ces changements” are offered. |
| R2 | `review-again` and `review-again-gone` | The last comments sit under their lines. A missing base is said, and all changes are shown. |
| T1 | `new-task` and `dialog-launch`, select two repositories and an unsupported step | Both repositories and the unavailable step are named. Saving remains possible. No agent starts. |
| T2 | `thread`, scroll past a decision, then open `thread-agent-working` | One primary review action is visible at a time. Recipient, draft and position survive tab changes. |
| T3 | `dialog-approve-close-edits`, `dialog-approve-close-points` | One dialog says everything and takes the answer. No other dialog follows. |
| T3 | `dialog-close-task-report` with a retained branch and a failed release | The report distinguishes both outcomes and offers recovery without reopening the task. |
| N1 | `onboarding-tools-missing` and `connection-failed-other` | Each missing tool can be installed from its row, and "Continue without an agent" stays available. The YAML error identifies the file and line. Retrying preserves the root. |
| N2 | `tree-open`, open the waiting count and return | Same project, expanded ancestors, search and keyboard focus. |
| N3 | `chats`, resize from 1920 to 1440 to 1280 and back | The title stays within two lines. A message and the composer remain visible together. The draft survives. |
| N4 | `orchestrations`, `agents`, `project`, `concierge-settings` | No overlapping controls. Each setting shows its scope. Unrelated warnings do not displace the active editor. |
| N5 | Visit every Configuration page. Change a machine switch, the digest time and project instructions, then reopen. | No Save or Apply control. Each value persists without a prompt. Editing chat settings sends no message. |
| N5 | Type rapidly in an agent, switch agents before the delay expires, then edit the second agent while the first write is pending. | The latest values persist on their respective agents. Neither reply resets focus or replaces newer text. |
| N5 | Break orchestration YAML, navigate away, return and correct it. Simulate an external edit and a failed write. | Invalid text stays recoverable. Valid edits resume saving automatically. Conflicts preserve both versions. Failed writes offer retry. Exit never silently drops edits. |
| G1 | `thread-file-conflict` and `thread-git-conflict` | Compare without losing text. Identify both branches and reach the affected file directly. |
| G2 | Two active previews, then stop one | Open the intended branch each time. The stopped link cannot silently open the other preview. |

**Usability check.** Show the default Board for ten seconds, then ask for the live waiting count, first blocker and next action. Record wrong answers, scrolling and the first click. Repeat with a project filter and a stale digest. Run a second task asking the person to explain what approval will do before they press it. Keep these observations separate from automated layout checks.
