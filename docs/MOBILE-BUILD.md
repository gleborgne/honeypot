# Mobile web version: how it is built

Decisions and reasons: [`MOBILE-WEB.md`](MOBILE-WEB.md). This page is the contract between the parts.
Data types: `src/crates/honeypot-mobile/src/dto.rs` and `dto/*.rs` (phone) and `src/crates/honeypot-core/src/mobile.rs`
(desktop app).

## Parts

| Part | Where | Role |
|---|---|---|
| Phone gateway | `honeypot-mobile` | Phone listeners, closed route list, pairing, page files. Depends on `honeypot-client` and `honeypot-view`, never on `honeypot-service` |
| Page | `src/mobile-web/` | TypeScript, React, Vite. Draws and sends, computes nothing |
| Service | `honeypot-service` | Starts the gateway through the traits of `honeypot-gate`, serves `/api/v1/mobile` to the desktop app. `honeypot-cli` plugs the real gateway in |
| Desktop page | `honeypot-desktop`, Settings › Phones | Switches, pairing, list of phones |

The gateway is a client of the local API, like the desktop app: it uses `honeypot_client::http::HttpClient`
(or `MockClient` in tests and in the demo) and `honeypot_view` to word things. So the phone and the PC
cannot disagree. Client calls block: run them in `spawn_blocking`, with the language of the phone set for
that thread only.

## Phone routes

All JSON, all under the phone listeners only. `lang` (`fr` or `en`) is a query parameter of every read, and
is accepted on writes (the errors are sentences). No cookie is needed for the first four.

| Route | Body → answer |
|---|---|
| `GET /`, `/assets/*`, `/manifest.webmanifest`, `/sw.js`, icons, fonts | The page |
| `GET /theme.css` | CSS variables of `palette.rs`, light and dark: `--hp-<name>`. The phone decides, unless the page carries `data-theme` |
| `GET /api/strings?lang=` | The `mobile.*` strings: flat map, key without `mobile.` → text, `%{name}` placeholders |
| `POST /api/pair` | `PairBody` → `Paired` (`session`, `key`), sets the cookie |
| `GET /api/session` | → `Session`, or 401 `not_paired` |
| `POST /api/unpair` | → 204, forgets this phone |
| `GET /api/board?project=` | → `BoardView`, all of it or one project; a project that is gone gives all of it, with `project` null |
| `POST /api/visit/present` | → 204, someone looks at the page |
| `POST /api/visit/seen` | → `SeenView`, "All seen", with the mark it replaced |
| `POST /api/visit/undo` | `UndoSeenBody` → 204, puts that mark back |
| `POST /api/story` | → `StoryView`, "What happened?" told by the concierge; it takes its time |
| `POST /api/alerts/{id}/hide` | → 204, hides an alert "goes in circles", nothing else |
| `GET /api/requests/{id}` | → `RequestView` |
| `POST /api/requests/{id}/answer` | `AnswerBody` → 204 |
| `GET /api/requests/{id}/diff` | → `DiffView`, the changes this review is about |
| `GET /api/requests/{id}/review` | → `GuidedView`, the guided review, when `RequestView.guided` |
| `GET /api/requests/{id}/review/diff/{what}` | → `DiffView`, what one request (its point) or one part (`core`, `tests`, `generated`) changed |
| `POST /api/requests/{id}/review/draft` | `GuidedDraftBody` → `GuidedSaved`, keeps the message of the corrections in the draft of the review |
| `POST /api/requests/{id}/review/approve` | `GuidedApproveBody` → `GuidedAnswer` (`done` or `refused` with its ways out); `seen` and `documents` are those that were shown |
| `POST /api/requests/{id}/review/corrections` | `GuidedCorrectionsBody` → `GuidedAnswer`, the same |
| `GET /api/tasks/{id}` | → `TaskView` |
| `POST /api/tasks/{id}/opened` | → 204, what is new in this task was seen |
| `GET /api/tasks/{id}/branches` | → `BranchesView`, where the code of the task stands and how it can leave; apart, because git is slow |
| `POST /api/tasks/{id}/leave` | `LeaveBody` → `LeftView`: merges into the main branch, or opens a pull request. Commits first what the sheet announced. Other code than the one on the screen: 409 `state_changed` |
| `GET /api/tasks/{id}/thread` | → `ThreadView` |
| `GET /api/tasks/{id}/request-steps/{execution}/{agent}/{seq}` | → `RequestStepView`, the evidence of a step linked from `TaskView`. Read when its fold opens. |
| `POST /api/tasks/{id}/messages` | `MessageBody` → 204 |
| `GET /api/tasks/{id}/agents/{execution}/{agent}` | → `AgentPageView`, one agent: its order, what it did, what it says; the other agents of the task |
| `POST /api/tasks/{id}/agents` | `NewAgentBody` → `NewAgentView`, a conversation with one more agent: the words start it. `place` is `null` while it waits for its turn |
| `POST /api/tasks/{id}/agents/{execution}/{agent}/messages` | `MessageBody` → 204, to that agent only |
| `GET /api/tasks/{id}/documents/{name}` | → `DocumentView`, its newest version |
| `GET /api/tasks/{id}/documents/{name}/versions/{version}` | → `DocumentView`, that version: no question, no gesture |
| `POST /api/tasks/{id}/documents/{name}/read/{version}` | → 204, someone read this version |
| `GET /api/tasks/{id}/documents/{name}/compare/{version}` | → `CompareView`, what changed from that version to the newest, whose number is `version` |
| `POST /api/tasks/{id}/documents/{name}/explain/{version}` | → `ExplainedView`, the same in the words of the concierge; about `version` only |
| `POST /api/tasks/{id}/documents/{name}/questions/{question}/answer` | `QuestionAnswerBody` (`option` or `text`, and the `mark` of the question that was shown) → 204; 409 `question_changed` when it is another one now |
| `POST /api/tasks/{id}/answers` | `AnswersBody` → 204, several answers in one message, with those no agent had yet; wakes up the agent that asks. 409 `question_changed`: none left |
| `POST /api/tasks/{id}/documents/{name}/react` | `ReactBody` → `ReactedView`, a note, a question, a remark or a point about a passage |
| `POST /api/tasks/{id}/reactions/undo` | `MadeView` → 204, takes that back |
| `GET /api/tries` | → `TriesView`, what only the human can try over all the tasks, by place |
| `POST /api/tasks/{id}/documents/{name}/tries/{try}/answer` | `TryAnswerBody` → `TryToldView`; `verdict` null undoes it, `ko` adds a point to the task. 409 `try_changed` when its words are no longer those shown |
| `GET /api/points` | → `ToCheckView`, the points to check across the tasks |
| `GET /api/tasks/{id}/points` | → `PointsView`, the points of a task by group, the private ones apart |
| `POST /api/tasks/{id}/points` | `NewPointBody` → `PointDoneView`, notes a point, shared or private |
| `GET /api/tasks/{id}/points/{point}` | → `PointPageView`, one point with its rounds; `{point}` is its id, not its number |
| `POST /api/tasks/{id}/points/{point}/judge` | `JudgePointBody` → `PointDoneView`, "good" or "to do again"; `request`: the review its button is on |
| `POST /api/tasks/{id}/points/{point}/act` | `ActPointBody` → `PointDoneView`, drop, restore, delete; `request`: the same |
| `POST /api/tasks/{id}/points/{point}/edit` | `EditPointBody` → 204 |
| `POST /api/tasks/{id}/points/band` | `PointBandBody` → `PointBandAnswer`, what the button says for the ticked points; writes nothing, and is a `POST` because the ids have no limit |
| `POST /api/tasks/{id}/points/send` | `SendPointsBody` → `PointDoneView` |
| `POST /api/tasks/{id}/points/task` | `PointsToTaskBody` → `PointsMovedView`, a new task with these points |
| `POST /api/tasks/{id}/points/undo` | `PointUndoCall` → 204 |
| `GET /api/tasks/{id}/private-points/{point}` | → `PointPageView`, a private point of this task |
| `POST /api/tasks/{id}/private-points/{point}/share`, `…/edit`, `…/delete` | Shares it (`PointDoneView`), rewrites or deletes it (204) |
| `GET /api/tasks/{id}/review` | → `AgentReviewView`, the review by an agent: its form, that it runs, why it failed, or its remarks |
| `GET /api/tasks/{id}/review/entry` | → `ReviewEntryView` or `null`, the line of the review on the page of the task; apart, because git counts the files of every repository. Asked only when `TaskView.has_review_entry` |
| `POST /api/tasks/{id}/review` | `StartReviewBody` → `Said`; `model` `null`: the advised one, or the one of the review that starts again |
| `POST /api/tasks/{id}/review/stop` | `StopReviewBody` → `Said` |
| `POST /api/tasks/{id}/review/remarks` | `DecideRemarksBody` (`fix`, `keep` or `dismiss`) → `Said` |
| `GET /api/tasks/{id}/review/code/{remark}` | → `RemarkCodeView`, the code a remark is about; `{remark}` is its number, never a path |
| `GET /api/tasks/{id}/team` | → `TeamPageView`, the offer of a team, or its agents and what they ask |
| `GET /api/tasks/{id}/team/requests/{which}` | → `TeamPageView`, the team of the run `{which}` comes from: a request, or a shared file |
| `POST /api/tasks/{id}/team` | `AnswerTeamBody` → `Said`, a team or a single agent, for the plan (`document`), its version and the code (`seen`) that were shown; 409 `code_changed` when the code moved since |
| `POST /api/tasks/{id}/team/agents/{agent}` | `ChooseForAgentBody` → `Said`, what to do of an agent that failed |
| `GET /api/tasks/{id}/versions/{which}` | → `VersionsPageView`, two versions of a file. `{which}`: the request that asks to choose, or `shared-<n>-<run>`, the nth file of `TeamDetailView.shared`, read only |
| `POST /api/tasks/{id}/versions/{which}` | `SettleVersionsBody` (`left`, `right` or `say`) → `Said` |
| `GET /api/tasks/{id}/diff` | → `DiffView` |
| `POST /api/tasks/{id}/control` | `ControlBody` → 204: pause, resume, end the run (`cancel`), close the task, or both (`end_and_close`) |
| `POST /api/tasks/{id}/snooze` | `SnoozeBody` → 204: puts the task aside for some hours, `null` wakes it |
| `POST /api/tasks/{id}/pin` | `PinBody` → 204 |
| `POST /api/tasks/{id}/reopen` | → 204: the task is open again, nothing starts |
| `POST /api/tasks/{id}/close` | `CloseBody` → 204: closes one task of "Close all"; the page sends them one after the other |
| `GET /api/tasks/{id}/deletion` | → `DeletionView`, what deleting the task would lose |
| `POST /api/tasks/{id}/delete` | `DeleteTaskBody` (what was shown) → `DeletedView`; 409 `deletion_unconfirmed` when more would be lost now: read it again |
| `GET /api/tasks/{id}/runners` | → `RunnerChoice[]`, what can start this task |
| `GET`, `POST /api/tasks/{id}/plan`; `POST …/unplan` | → `PlanView`, the date, what can start and the tasks to wait for; `PlanBody` → 204, starts later; `unplan` cancels it |
| `POST /api/tasks/{id}/waits` | `WaitsBody` → 204: waits for another task, or no longer |
| `GET`, `POST /api/tasks/{id}/logbook/{batch}` | → `NoteDraftView`, the card of a batch as it is corrected; `NoteBody` → 204, or 400 `bad_note` with the field and why. The questions of the card never change |
| `POST /api/tasks/{id}/logbook/{batch}/redo` | `RedoBody` → 204: the concierge writes the card again; 409 `edited_by_human` without `erase` |
| `GET /api/projects`, `GET /api/projects/{id}` | → `ProjectRow[]`, `ProjectPage` |
| `GET /api/projects/{id}/chats`, `…/memory`, `…/pulls`, `…/planned` | One tab of the sheet of a project each |
| `POST /api/projects/{id}/change` | `ProjectChangeBody` → `ProjectChanged`; 409 `confirmation_required` before what acts outside |
| `GET /api/tickets` | → `TicketAccountView[]`, where the PC reads tickets |
| `POST /api/tickets/search` | `TicketSearchBody` → `TicketsFound`; writes nothing. `link`: the words are the link of a ticket, to import |
| `POST /api/tickets/import` | `TicketImportBody` → `ImportedTicket`, the text of the new task; writes nothing. Its `url` goes in `NewTaskBody.ticket` |
| `GET /api/push`; `POST /api/push/key`, `…/on`, `…/off` | The notifications of this phone: `PushState`, `PushKey`, `PushBody` → 204. See "Notifications" |
| `GET /api/new-task` | → `NewTaskChoices` |
| `POST /api/tasks` | `NewTaskBody` → `Created` |
| `POST /api/tasks/{id}/start` | `StartBody` → 204 |
| `GET /api/accounts` | → `AccountRow[]`, every account and what is used of it, read only |
| `POST /api/chats` | `NewChatBody` → `Created` |
| `GET /api/chats/{id}` | → `ChatView` |
| `POST /api/chats/{id}/messages` | `MessageBody` → 204 |
| `POST /api/chats/{id}/requests/{request}/answer` | `AnswerBody` (`allow` or `deny`) → 204 |
| `POST /api/chats/{id}/stop` | → 204 |
| `GET`, `POST /api/tasks/{id}/agents/{execution}/{agent}/engine` | → `EngineView`, the models and efforts of its harness; `EngineBody` → 204 |
| `POST /api/tasks/{id}/agents/{execution}/{agent}/name` | `NameBody` → 204 |
| `POST /api/tasks/{id}/agents/{execution}/{agent}/stop` | → 204: stops what it does; the conversation stays |
| `POST /api/tasks/{id}/agents/{execution}/{agent}/messages/{message}/{edit,remove,now}` | A message it has not read: `EditMessageBody`, or nothing → 204 |
| `GET`, `POST /api/tasks/{id}/request` | → `RequestEditView`, the title, the text, the files and the linked projects of the task; `RequestEditBody` → 204; 409 `request_changed` when somebody wrote it since |
| `POST /api/tasks/{id}/credit` | `CreditBody` → 204: tries the account again (`to` `null`), or goes on with another one of `CreditView.others` |
| `POST /api/proposals/{id}/accept`, `…/dismiss` | A task an agent proposes → `Created`, or 204 |
| `GET`, `POST /api/chats/{id}/engine`; `POST …/credit`; `POST …/messages/{message}/{edit,remove,now}` | The same for a chat |
| `POST /api/chats/{id}/afresh` | → `Created`, a new chat with the same settings |
| `POST /api/chats/{id}/delete` | `confirmed` → 204 |
| `GET /api/images/{task,document,execution,chat}/…` | An image named by an `ImageLink`, or shown by the text of a document (`document`) |
| `GET /api/attention` | paired snapshot of request and chat counts |
| `GET /api/events` | WebSocket of `LiveMessage` |

Refusals: `{"error": ErrorBody}` with 400, 401, 403, 404, 408 `too_slow`, 409, 413, 429, or 503 `service_down`.

## Rules of the gateway

- Off by default. One listener per channel: Tailscale → `127.0.0.1:7421`, LAN → `<address>:7422`, on the
  address of the network only, never on `0.0.0.0`. The LAN address can change: follow it.
- `Host` must be exactly the address of the channel. `Origin`, when present, must match it; it is required
  on every write and on the WebSocket. No CORS header. Writes must be `application/json`.
- The credential of a phone has two halves, two random 256-bit values kept only as SHA-256 in the data folder and
  compared in constant time. Both are needed everywhere, reads included; one alone is `not_paired`.
  - The cookie: `HttpOnly`, `SameSite=Strict`, `Path=/`, plus `Secure` on Tailscale, one year. Browsers share it
    between the ports of one host, so it opens nothing alone.
  - The `key`, given once by `POST /api/pair`. The page keeps it in `localStorage` (bound to the origin) and sends
    it as `X-HP-Key`. On the WebSocket it offers the subprotocols `hp` and `key.<key>`; the gateway selects `hp`.
  - Images are fetched with the header and shown as `blob:` URLs.
  - Mermaid diagrams are drawn on the phone, for its width, and shown as images too. The library is loaded by the first
    text that holds one; the service worker does not keep it (`vite.config.ts`).
- A phone paired on a channel is refused on the other one.
- Pairing: 6 digits from a secure random source, 2 minutes on a clock that cannot be set back, one use, dead after
  5 wrong tries in all, constant-time comparison. No window open: `pairing_closed`, and nothing is counted.
- Revoking refuses the phone and closes its WebSockets at once, even if the list cannot be written: the removal is
  then tried again. Pairing and revoking write `DevicePaired` and `DeviceRevoked` in the global journal, the
  second once the phone is out of the file.
- Every change a phone asks of the service goes through `Pc` (`pc.rs`), which checks right before it leaves that the
  phone is still paired and its door still open. A call of several changes stops at the first one refused:
  `not_paired` for a revoked phone; for a closing door `service_down`, or `not_confirmed` when an earlier change was
  done. A new task or chat too: only an ordinary failure after its creation is a `warning`.
- `POST /api/unpair` leaves the cookie, which opens nothing any more. Clearing it in a late answer would erase the
  cookie of a tab that paired again meanwhile.
- "Always allow" does not exist. What cannot be undone, what ends a run for good (stop after a failure, changes
  asked at a gate that has no `on_reject`, `cancel` of a task), what closes a task, and a review followed by a push, a pull request or a
  command (a reply to a question of the recipe too), has a `Confirm` (for `cancel`, `close` and `end_and_close`, the page words it and sends `confirmed`); without `confirmed` the server answers 409 `confirmation_required`. The server
  works it out again from the request itself, never from what the page says.
- An answer is recorded with the phone it came from.
- Second answer: 409 `already_answered` with who and when.
- The same `key` twice from one phone does the thing once and gives the same answer. The body must be the same,
  byte for byte, on the same route: otherwise 409 `key_reused`. A failure after something was done (`not_confirmed`, `partly_sent`)
  keeps its key: what is sent next needs a new one.
- `phones.json`, `api-token` and `tailscale-entry.json` are trusted only if nobody else could write them. On Unix the
  service takes the data folder back at start, once it holds its port and before it reads anything there: others may not write in it, nor open
  `global/`. What they could write until then is set aside as `<name>.untrusted`: the phones pair again, the
  token is new.
- A listener holds 128 connections (16 per address on the LAN). The head of a request has 10 s, its body 10 s, or
  5 minutes from a paired phone. A connection lives 10 minutes, a WebSocket as long as it likes.
  A connection carries one request: a phone that wakes up never sends one on a connection that is gone.
- The Board has every task of the PC, also what was done before today and what is closed. Two "changed" signals
  are at least 1.5 s apart there, 0.5 s on the page of a task. The first one after a pause leaves at once.
- The page says "your PC does not answer" only when a read failed three times (once if it took 20 s), nothing else
  was answered meanwhile, and `GET /api/session` gets no answer either. When only one read fails, that part of the
  screen tries again by itself every 4 s, and nothing is approved from it. A write is never sent twice by itself.
- Headers of every answer: strict `Content-Security-Policy` (`default-src 'none'`, own files only, `blob:` for
  images, no inline script), `X-Content-Type-Options`, `Referrer-Policy: no-referrer`, `X-Frame-Options: DENY`. API answers:
  `Cache-Control: no-store`.
- While an agent works again on what there is to review, `ReviewPart.seen` is `null` and an approval is
  refused with 409 `code_changed`: read the request again.
- A question asked in a document and in the conversation is one card. The phone answers the document; the gateway finds
  the request that waits for the same answer and answers it too. The phone never names it.
- The Markdown of a document is sent with its links already sorted: the web, another document of the same task, and
  nothing else. The page never draws the HTML it holds.
- A phone names neither a file, a repository nor a run of its own: the gateway finds them again from the task. What it
  sends back (`review`, `run`, `request`, `version`) is only compared with what is there: 409 `state_changed`, or
  `already_answered` when somebody chose first. Another task, another request: 404.
- The two versions of a file are cut at 2,000 lines of 500 characters, and the page says so. Uniting them on the PC has no
  route here: `ui.team.compare.unite.on_phone` says it when nobody leads the team.
- Other refusals of a review and of a team: 400 `not_a_choice` (a model, a scope or a choice that is not offered), 400
  `words_needed`, 409 `place_gone` (the code of a remark is no longer in the changes).
- Never in an answer: a path of the PC outside the text written by agents, the token of the local API. The gateway
  asks the service which folders the PC has (`GET /folders`), at most once a call, and leaves only the last name of a
  path in one of them; a path with a drive letter or on another machine is always cut. `/home/v1/users` stays whole
  when it is in none of them. The service does not say: every absolute path is cut. A folder
  that does not answer within a second (a share that is gone) is hidden as it is configured, and under the real name it had last.

## Screens

The sentences, the counts, the measure and the order of the tasks come from `honeypot_view::board`, as on the PC
(what only the phone shows is in `board/phone.rs`). The page draws them and works out nothing.

- `#/`: the Board. Your turn, the pinned tasks, since the last visit, what goes on without you (the task that goes in circles first),
  finished, then the folds (waiting, later, snoozed, closed).
  - The card of a finished or closed task starts small: its title, its project, its date, and its sentence when it is an
    alert. A chevron shows the rest; the page remembers it until it is closed (`state/open-cards.ts`).
  - The "⋮" of a card opens the menu of the task (`CardMenu`), the same as in its header, with pause and resume. It
    opens at once, from `TaskRow.menu`: nothing is read first, and the PC checks each action again. Every task has it: the
    yellow card, the lines, the compact list. It also previews, notes a point, pins, snoozes and reopens (`TaskMenu.shelf`
    says what is possible). `TaskView` holds the same `TaskMenu`, made by the same code (`views/menu.rs`).
  - What was done is said at the bottom of the screen for 8 s, with "Undo" (`state/told.ts`).
  - The funnel keeps one project (`hp.project` in the storage of the page). Its name stays over the tasks.
  - A new task, chat or agent starts from the project and the agent chosen last on this phone (`hp.last-choice`,
    `state/last-choice.ts`). A project chosen with the funnel counts too: the latest choice wins.
  - "Close all" on the finished tasks names them first. Those the PC refuses stay in the sheet with the reason.
- "Add" in the bar at the bottom: a point on a task (the last one read is proposed), a new task, a chat.
- `#/settings`: the theme (as the phone, light, dark: `hp.theme`) and the language. `public/look.js` puts the theme before
  the first drawing, so that the page does not flash.
- `#/only/<filter>`: the Board reduced to one count of "Since your last visit". It is an address, so that "back" works.
- The Board is seen as cards or as a compact list (the icon in the header; `hp.board` in the storage of the page).
  The list has its chips under the header: all, `yours`, `blocked`, `points_to_check`, `new`, each an address `#/only/…`.
  - `BoardView.filters` gives each chip its label, its count, its title and its sections with the ids of their tasks:
    the page counts nothing. `views/tests/counts.rs` compares the counts of the Board, the list, the task bar and the phone.
  - A line has its two buttons only for a permission the phone may answer on the spot; any other task opens.
  - Your turn: the first thing to answer is a yellow card with its buttons, the next ones are a line each. "Skip" puts
    the first one after the others, on this screen only.
- `#/tasks/<id>`: a task. Its header is blue while it goes on alone and yellow when it waits for the user or stopped, without
  colour once it is over (`TaskView.tone`, the rule of the PC). It says the step under way (`TaskView.now`) above a bar of the steps, and opens their list. Under it, five views:
  - `#/tasks/<id>`, the summary: what is urgent, an agent that goes in circles, what is to decide, who works, where it
    stands (or what was done), what the last run gave, the answers already given. A task that stopped and asks nothing
    starts with a card that says so and makes it go on.
  - The header holds in two short lines, so that the views have the screen: a tap on the title shows it whole. Its "…" menu
    starts, ends, closes and deletes the task. A deletion first says what would be lost.
  - `…/thread`: the thread. The name of an agent opens its page. A long press on a message, or its "⋮", notes a point that
    quotes it, answers its author or copies it.
  - `…/points`: the points, below.
  - `…/agents`: the team, then the agents (`TaskView.crew`): at work, waiting, over. "Add an agent" leads to `…/agents/new`:
    who, and the first message. It then opens the page of the new agent.
  - `…/file`: the changes, the documents, the logbook (the last batch whole, the others on one line), the request.
- `#/tasks/<id>/agents/<execution>/<agent>`: one agent. Its order, its actions by group (the latest unfolded, never their
  output), what it says, and a message box that writes to it, also once it is over. A row of chips goes from one agent to another. When it waits
  for the user, "Answer" leads to the summary of the task, where the question is.
  - Its "…" changes the model and the effort, says its rights (changed on the PC only), renames it and stops what it does.
    `AgentPageView.session` says what is possible. The list of models is asked of its CLI by the service, which keeps it 10 minutes.
- A message the agent has not read (`ThreadBlock::Mine.unread`) has its buttons in every conversation: edit, take back, send now.
- A task an agent proposes (`ThreadBlock::Proposal`) is created, created and started, or ignored from the conversation.
  "Create and start" opens the new task on who takes it (`state/to-start.ts`).
- An account without credit (`TaskView.credit`, `ChatView.credit`): the sheet tries again, or names the other accounts of
  the same harness with what is used of each.
- `#/tasks/<id>/request`: the request of the task is written again, its files and its projects taken away or added.
- The "⋮" of a chat, in the list and in its header: its model, start afresh, delete.
- `#/requests/<id>` of a guided review: the start. The report of the batch, the requests (those unchanged since the
  approval folded), the rest of the code, the criteria, and "Corrections" and "Approve". Today, the Board, a task and a
  notification lead there.
  `…/review/<point>`: one request alone, with its two buttons. `…/review/code/<part>`: one part of the rest.
  `…/review/diff/<what>`: a diff.
  - The words, the order, the dark button and the ways out of a refusal are those of `honeypot_view::review`
    (`narrow`). "It is good" and "To do again" use the routes of the points.
  - The message of the corrections is saved in the draft of the review while it is typed, and before an answer
    leaves. Another device wrote meanwhile: the person takes that version or keeps theirs, and nothing is sent before.
  - A note of "to do again" stays when its sheet closes or the connection is cut.
  - With points still open, "Approve" shows the three choices.
  - A review with nothing to go through (no request, no batch, no rest) is shown as one request, as before.
- `#/tasks/<id>/documents/<name>`: a document. `…/versions/<n>`: one of its versions. `…/compare/<n>`: what changed since.
  - What is on the screen does not move while it is read: a newer version is announced, and shown when asked.
  - A passage is selected with the selection of the phone itself, or picked in a list ("React to a passage"). Then come
    the gestures, and a sheet to write in. What was written stays when the sheet closes or the sending fails, and the
    same `key` is sent again. It can be taken back for 8 s, unless it already left.
  - The concierge is asked to explain a comparison once for each version compared, and to tell what happened only by a button.
- `#/to-try`: what only the human can try, over all the tasks. The Board leads to it (`BoardView.to_try`).
- `#/tasks/<id>/points`: the "Points" tab of a task: its points by group, the private ones last. `…/points/<id>`: one point;
  `…/points/private/<id>`: a private one. `#/only/points_to_check`: the points to check, task by task.
  - The words, the groups and the counts are those of `honeypot_view::points`, as on the PC.
  - A new point is noted, or noted and sent at once to the agent at work (`NoteWordsView.send`): two calls, each with
    a key kept for a second try.
  - The band under the list names who receives the ticked points and when. A run that cannot be started from the
    phone (an interrupted one is resumed, not started) keeps the other ways only.
  - What was judged, noted, sent or dropped can be taken back for a few seconds. Deleting a private point is held
    back that long: nothing is sent before, or before the page is left.
  - A point can be noted from a passage of a document.
  - A private point is read and changed only under its own task. No agent reads it.
  - Photos join a new point (shared or private) and the note of "to do again": `images` of `NewPointBody` and
    `JudgePointBody`, the same checks and limits as for a message (4 pictures, 5 MiB each, type read from the bytes;
    the service sets no limit per point). They are stored as the desktop does: attachments `hp-point-…` of the task,
    linked from the text, so an agent gets one only with a text that links it. `keep` of `JudgePointBody` and
    `EditPointBody` names the pictures of the old text that stay (none named: all). A picture that only a private point
    showed is deleted with the point, or when removed from it. A refused or cut sending writes nothing and the page
    keeps the text and the photos. The list of points and the note take the larger request body.
- `#/tasks/<id>/review`: the review by an agent, `…/review/ask`: its form, `…/review/code/<n>`: the code of a remark.
  The words are those of `honeypot_view::agent_review` (`agent_review/phone.rs` for what only the phone shows).
  - `DecideView` has one text per number of ticked remarks: the page takes the one at that place and counts nothing else.
    The ticks stay while the reader goes to the code and comes back.
  - One dark button: "Have 2 remarks fixed", or "Review it yourself" when none is ticked.
  - The option of a new task is that of the project (`ProjectChoice.agent_review`). A task that exists is started without
    the question: `agent_review` is `null`: no review is asked, and the choice kept for the project stays.
- `#/tasks/<id>/team`: the offer, then the agents by group; `…/team/<request>`: the team of the run of that request. `…/versions/<which>`: two versions of a file.
  The words are those of `honeypot_view::team` (`team/phone.rs`).
  - A request of a team opens there (`RequestCard.team`), never on its own page: each choice needs the line that says what
    it does. The models are changed on the PC only.
  - An agent opens the thread of the task.
  - The versions are read only while one of their two agents works. "Say what to keep" needs a supervisor.
  - `views/tests/said_alike.rs` compares the sentences of the Board, the list and the task with those of the PC.
- Amber, and "your turn", only when nothing goes on without the user. A request or a question that does not hold up the work is
  "to decide", without amber.
- The visit is one for all the screens of the person. The page says `present` when it comes on screen, then every
  minute while it is, never in the background; it says `opened` when a task opens and when it is left. These two are
  quiet: a failure is not shown and not tried again.
- "All seen" can be undone for 8 s: the old mark is sent back. Hiding an alert can be cancelled for 6 s: nothing is
  sent before that, or before the page is left.
- When the PC does not answer, the page keeps what it last read, says at what time, and its buttons that write stop.
  Nothing is kept once the page is closed.

## What a phone may approve

- What is shown is what is approved. A tool HoneyPot knows is shown in short; any other one with its full name and its
  full input, escaped. A network request shows the host and the command behind it, and that command's effects count.
- Commands: the names of programs are normalised before they are judged. Code that cannot be read (a script given
  to a shell, an encoded command) asks for the confirmation. A plain unknown command does not, but the Board offers
  "Allow" only for commands understood in full as harmless.
- Git commands that lose work ask for the confirmation: `reset --hard`, `clean`, `checkout -- <path>`, `restore`,
  `stash drop`, `branch -D`… In doubt (`checkout src`: a branch or a folder?), it is asked.
- "Allow" means once. When the agent offers only "always", HoneyPot refuses for it and the thread says so. An answer is
  never turned into one that lasts: an agent (ACP) that has no "refuse once" gets a cancelled request.
- Codex may ask for a whole folder until the end of its session. The phone shows which one, and can only refuse:
  409 `only_on_pc` on an "allow".
- Code: an answer to a review, or to a question of the recipe, sends back the `seen` it was shown. The engine compares
  it while it holds the answer, and also checks that the run still waits at that gate: otherwise 409 `code_changed`.
  Changes that cannot be read cannot be approved.
- An answer carries what was on the screen, never what was read since: the page remembers the first `seen` and the first
  `documents` it showed of a review, and changes them only when the person opens the changes again or says to send anyway.
  The `mark` of a question is the one of the text that was being answered.
- A question of a document and one of the conversation are the same only when an agent asked it there
  (`views/same_question.rs`). A review, a permission, a failure or a gate of the recipe never takes the words given to
  a document.
- An answer to a gate and an agent of the run that goes back to work exclude each other: whichever comes second sees
  what the first one did.
- Changes the person made by hand are listed in the review. When a refusal puts them aside, it needs `confirmed`: all
  those the return to the checkpoint would remove, also the ones made before the gate opened again (`leaves_code`).
- Starting a task: `RunnerChoice.confirm` says what the recipe does before its first human gate, when it cannot be
  undone. Without `confirmed`: 409 `confirmation_required`, and nothing is created.
- What starts is what was shown: `RunnerChoice.revision` goes back with the start. It covers the recipe, those it calls,
  the agents, and the repositories of the projects linked to the task (with their `setup`). So a task that exists is
  started with its own runners (`GET /api/tasks/{id}/runners`), not those of the new-task form. The words of a runner
  come from the same reading of the configuration as its revision. Another one now, or none sent: 409 `recipe_changed`, and nothing is created. The service compares it
  again with the very plan it starts. `StartBody.project` is the project on screen: a task moved since is refused the same way.
- `control` names the run (`TaskView.execution`). Another run is there now: 409 `state_changed`.
- A recipe that goes on with `run_checks` asks for no confirmation, on purpose. It runs the project's own checks, which
  its agents run all the time without asking; the phone can neither choose nor change them. A question there would
  teach people to say yes without reading.
- `partly_sent` on a message: its images left, its text did not. Send the text alone. `not_confirmed`, on any write:
  nobody knows how it ended. Do not send it again; read the thread.

## Desktop routes (local API, `/api/v1`)

| Route | Body → answer |
|---|---|
| `GET /mobile` | → `MobileStatus` |
| `PUT /mobile` | `MobileChange` → `MobileStatus` |
| `POST /mobile/pairing` | `MobilePairingRequest` → `MobilePairing`; replaces the window already open |
| `DELETE /mobile/pairing` | → 204 |
| `DELETE /mobile/devices/{id}` | → 204 |

What the gateway reads and says besides, on the same local API:

| Route | Body → answer |
|---|---|
| `GET /projects/{project}/launch-effects` | → for each recipe and each `agent:<name>`: `revision`, and `actions`, what it does before its first human gate or when that gate fails; `description` and `steps` of a recipe, `harness` and `model` of an agent |
| `GET /tasks/{task}/launch-effects` | → the same for what this task would start, linked repositories included |
| `POST /projects/{project}/tasks/{task}/executions` | takes `revision`, the one that was shown; 409 `recipe_changed` |
| `GET /executions/{execution}/review` | `leaves_code`: the hand edits a refusal would take out of the code |
| `GET /folders` | → the folders of the PC a phone must not read about: data, configuration, projects, home |
| `GET /harnesses/{harness}/models` | → `HarnessModels`, the models the CLI of this machine offers, kept 10 minutes; 404 `unknown_models` when it gives none |
| `GET /requests/{request}/answer` | → who answered, from which phone, however old |
| `POST /tasks/{task}/messages` | takes `device`: when the message answers a question, the journal names the phone |

409 `mobile_channel_off`: pairing on a channel that has no address now. 404 `unknown_device`. `PUT /settings`
never changes the channels. A channel that cannot open is tried again every 10 s (30 s for Tailscale).

Turning Tailscale on runs `tailscale serve --bg --https=7443 http://127.0.0.1:7421`. Before that, the entry is
written down in `tailscale-entry.json` (global data folder) as `creating`; once Tailscale said it was added, as
`ours`. Turning it off removes the entry only if it is `ours` and still exactly what HoneyPot set; one the person made
is used and never removed, one changed since is left. A `creating` one left by a crash or a failure is settled by
looking at the status: absent, it is forgotten; present, nobody knows who added it, so it stays, with a warning in
the log. An address `7443` used by something else is left alone (`tailscale_failed`). A removal that fails shows
`on: false` with `tailscale_failed`; it is tried again every 30 s, at the next start, and on
`PUT /mobile {"tailscale": false}`. Nothing else waits for a command of Tailscale. The entry stays when the service
stops: it leads nowhere until it is back. HTTPS on Tailscale publishes the name of the PC in a public log: the desktop app
says it before turning it on.

The gateway speaks to the local API with a token of its own, made at each start and never written. When the service
stops, the doors close first, then the calls of the phones end (5 s), and only then the API gives its port back.

## Build

```sh
cd src/mobile-web
npm ci
npm run build     # type check + dist/
npm test
npm run dev       # page alone, talks to the gateway of `cargo run -p honeypot-mobile --example demo`
```

The demo takes the name of a review case, to see the states that are rare: `… --example demo -- review-held`,
or for the guided review `review-guide`, `-redo`, `-corrections`, `-approve`, `-mixed`, `-no-points`, `-again`,
`-gone`. For the review by an agent: `agent-review-ask`, `-running`, `-done`, `-failed`, `-nothing`, `-handled`,
`-fallback`. For a team: `team-proposal`, `team`, `team-failed`, `team-supervisor`, `team-versions`, `team-alone`,
`team-over`, `team-none`. The task is `t-intervenants`.
Use `--example demo -- stands` for the six request views, with the tasks `stands-working`,
`stands-waiting`, `stands-quiet`, `stands-new`, `stands-team`, and `stands-done`.
The desktop mock opens the same cases with `--mock --screen thread --task <id>`.
`HONEYPOT_DEMO_PORT` takes another port than 7431.

`honeypot-mobile` embeds `src/mobile-web/dist/`. Without it, Cargo still builds and tests everything and the
phone sees "page not built"; the release scripts build it first and stop if it is missing.
`scripts/start.ps1` builds it at each start. A debug service reads `dist/` from the disk at each request, and Cargo
never builds it: after a change to the page, `npm run build` is enough, then reload the page on the phone.

## Foreground updates and native notification contract

The network of a phone may be slow, full of holes and paid by the megabyte: nothing the phone already
holds is sent again.

- **Every JSON answer to a GET has an `ETag`.** A matching `If-None-Match` gives 304, after the same access
  and view checks as any read.
- **Only what changed.** With `X-HP-Patch: 1` beside `If-None-Match`, an answer may be a change instead of
  the whole: it then carries `X-HP-Patch: <the version it starts from>`. Its format is in
  `honeypot-api/src/patch.rs`; the cases of `patch-cases.json` are played by both sides. The gateway keeps
  the last answers in memory (24 MB at most). When it forgot the version, the whole answer comes.
- **What is long is squeezed** (gzip), the files of the page too.
- The page keeps its last 24 answers in memory, and clears them on unpairing. `no-store` stays on each one.
  During a full outage, the readers share one probe of the session, 30 seconds apart at most.

On `GET /api/events` the page says what it shows and which version of it it holds:
`{"watch": "<task id>" | null, "views": [{"path", "tag"}]}`, again each time this changes.

- `{"type":"view", path, base, tag, patch}`: this view changed. The page applies `patch` to the version
  `base` and answers `{"got": {path, tag}}` with the version it now holds. The next change of that view
  leaves only then: a slow network gets the last state, not each step to it.
- `{"type":"stale", path}`: it changed too much, or the version is not known any more: read it over HTTP.
- `{"type":"revision", revision}`: something changed in what was not named. `changed` says the same to a
  page that named nothing.

The list of the views that can be named is closed (`live_views.rs` and `live/followed.ts`): the board, a
request, a task, its thread, the page of an agent, a chat. Each one goes through its own route with the
phone that asks, so a live connection never gives more than a read does. Close the socket while hidden.

An agent's message is shown paragraph by paragraph while it writes it: a paragraph changes the page of that
agent and nothing else.

`GET /api/chats/{id}?from=<block>` gives the blocks from that one on, `start` says which one came first.

GET /api/attention is a paired, read-only snapshot for an optional native wake-up.
It returns only counts, for example `{"requests":2,"chats":1}`. Replace the badge
with the current sum. Never increment it on receipt of a notification. Counts
do not identify a request. Fetch the board before offering an action. On 401
clear the badge and paired state. On timeout mark the state unknown and retry
in the foreground. An unreachable PC does not imply zero requests.

Native delivery is optional, and does not exist yet: only the page has notifications (below). A future
APNs/FCM sender should deliver a generic hint without task content, credentials
or URLs, after explicit enrollment and with revocation tied to the paired device.
Reconcile on foreground entry even if notifications are disabled, missed or
duplicated. Keep the existing paired credential in the OS credential store and
use the HTTPS channel. Do not keep a background socket or poll for badges.

## Measuring the effect

Run `npm test -- traffic.test.tsx` from src/mobile-web for the simulated
summary and visibility sequence. Enable debug tracing for honeypot_mobile::caller
to see service reads and elapsed milliseconds per gateway operation. These
are application calls, not packets. For a device comparison use the same
workload, brightness, and network for three 15-minute trials per build.
Record bytes on the device, radio active time, energy and time until a new
decision appears. Repeat on Wi-Fi, cellular via the tailnet, and idle.

## Notifications

Web push, over HTTPS only (Tailscale), and only for a phone whose owner turned it on in the settings of
the page. On an iPhone, the page must be on the home screen (iOS 16.4 or later).

- `push.rs`: the PC posts an **empty** message to the push service of the browser, signed with a key
  (VAPID, ES256) made for that phone alone. Only the services of Apple, Google, Mozilla and Microsoft are
  called: the address comes from the phone, and must not make the PC call anything else.
- `push_watch.rs`: after each change, the PC looks at what waits. A phone is called when a request or a
  chat waits that did not before, and when its page is not open. What waited when it subscribed, or when
  HoneyPot started, is not news.
- The key and the address stay in the private file of the phones, and go with the phone. An address the
  push service no longer knows (404, 410) is dropped.
- `public/sw.js` shows the notification. Its words are kept by the page, in its language
  (`src/state/push.ts`), because the message has none. A tap opens the page.
