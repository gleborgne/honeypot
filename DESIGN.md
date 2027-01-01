# HoneyPot — Design system

Source of truth: the design canvas "HoneyPot — Écrans"
(https://claude.ai/artifact/1SoVLzSfH1ZhQSpuMi4jgq). A verbatim copy lives in
[`docs/design/`](docs/design/) (`*.dc.html` files, one per screen). Open them to see the
exact layout; this file extracts the rules so the desktop app (GPUI) stays consistent.

Do not edit the files in `docs/design/`: they are reference copies. Change the canvas, then
copy the new version.

## Identity (read this first)

HoneyPot is a **hive**. The agents work; the user passes by to check the hive and harvest
decisions, then leaves. The user does **not** live in HoneyPot. They come for two short gestures:

1. **Take stock** — "where is each task?" Answered in ten seconds, without a click.
2. **Decide** — answer what waits for them, fast and safely, then go back to their own work.

Every screen serves one of these gestures. Watching agents work live is possible (the Thread of
a task) but it is never the default path. When in doubt, remove what invites the user to stay.

- **Honey amber means "your turn".** The accent (`accent`, the color of honey) marks what waits
  for the user, and nothing else: a badge, a dot, a band, a group title. It is **not** a button
  color. Buttons that answer a decision are `Primary` (dark), so that a "Yes" on a database
  command does not invite a reflex click.
- **Strong yellow and strong blue name the open task.** `honey` behind its head and its card: it waits for
  the user. `going`, a blue: it goes on alone. Neither: it is stopped or over. On these two, red words
  would not be read: a sign says a failure. The other tasks that wait are pale yellow (`your-turn-bg`).
- **Calm and dense.** A warm off-white background, white work surfaces, thin borders.
  No shadows except on floating menus. Color carries meaning (state), never decoration.
- **The screen speaks the situation.** The main button follows the state (the reviewer asks for
  changes → "Ask for changes" is primary; a step failed → "Have the agents fix it" is primary).
  After the user answers, the place of the buttons says what was done ("Allowed at 10:42").
- **One number, one definition.** A count shown in two places is the same count, computed by the
  same function, with the same words.
- **Names from the YAML are code.** Project names, step ids, agent names, branches,
  file names and quotas use the monospace font. Show the project **display name**, not its id.
- **Every screen works from 1280 to 2560px.** Side columns wrap under the main column when
  narrow; wide screens use the space (more columns), never a narrow column lost in the middle.

## Voice

- French uses **tu**. Short, calm, factual sentences. One idea per sentence.
- Say what happens and what it costs, not how it works: "Revenir ici · annule 3 étapes".
- Empty states speak the situation and the next thing: "Rien ne t'attend. 2 tâches avancent sans
  toi." Never a bare "Aucun élément".
- Help text lives in tooltips, not under every button.
- **One word per notion**, in both languages:

| Notion | FR | EN |
|---|---|---|
| A human gate in a task | décision | decision |
| Code review by an agent step | revue (par un agent) | agent review |
| Review by the user | relecture | review |
| Saved point to go back to | point de reprise | checkpoint |
| Conditions a task must meet | critères de réussite | success criteria |
| One run of an orchestration | exécution | run |
| Folder of a project | dossier du projet | project folder |
| Failed / interrupted / quota-paused tasks | à reprendre | to resume |
| Waiting for a free harness slot | en attente d'une place | waiting for a slot |
| A point an agent handled, not yet checked by the user | à vérifier | to review |
| A point left to do in a task where nobody works | point oublié | forgotten point |
| The same failure again and again | tourne en rond | going in circles |
| What came since the last look at the Board | Nouveau | New |
| All the tasks at a glance | Tableau | Board |
| The conversation of one task | Fil | Thread |
| Page of the run of a task | détails techniques | technical details |

## Navigation

The header has the logo, a three-way switch and, on the right, the service chip (only when the
service has a problem), the "Search everywhere", chats, "Add a point" (a note with a plus), "New task" and, last, settings (a gear) icon buttons.
Under 820px the logo loses its name; under 740px the switch keeps only its icons;
under 620px the buttons on the right come closer.

A development build says so: a blue "DEV" tag beside the logo (not under 716px), and the bee in blue in the header, the
taskbar and the tray. The installed app keeps the honey bee.

It is also the bar of the window (`window_bar.rs`): the system draws none. It is 56px high (44px while
the app starts and in the first-run guide). What is not a button in it moves the window. Minimise,
maximise and close are at its right end, 46px wide each, drawn over every dialog: a window can always
be put aside. They turn `placeholder` when another window has the focus; close turns `danger` on hover.

| Entry | Route | Content |
|---|---|---|
| **Tableau / Board** (default) | `Board` | Every task at a glance, what waits for you first. |
| **Fil / Thread** | `Thread` | One task: its conversation, its agents, its description and documents. |
| **Projets / Projects** | `Projects` | The tree of the groups and the projects, with the tasks under each project. |
| **Configuration** (icon button) | `Settings` and siblings | Projects, agents, orchestrations, this machine, appearance, concierge (sub-navigation on the left). Comes back to the page you left. |
| **Discussion / Chat** (icon button) | `Chats` | The chats, in one click: a page of its own, with its project filter above the list. |

By default Ctrl+1 … Ctrl+4 follow this order and Ctrl+N opens "New task". The review and the technical
details of a run are reached from a task; they are not header entries.

For the tasks, a project or a group is a label and a filter. The filter shows the tree of the groups,
with a search. It sits on the Board, on top of the task list of the Thread, and in the Configuration
(agents, orchestrations, chats), where only a project can be chosen.

Beside it, on the Board and in the task list, a **search field** keeps the tasks whose title, ticket or
branch holds the words typed. Once words are typed, it shows the number of tasks and a clear button. With
no match, the empty state names the words and the scope, above "Clear the filters". Folded into its rail,
the list shows a magnifier in `link` colour while words filter. The filter is one state
(`screens/task_filter.rs`): a screen asks `task_filter::filtered`, it never filters by itself.

## Command palette

- Ctrl+K or the magnifier of the header. A panel 680px wide whose top stays in place while the list grows
  and shrinks; the page stays visible under the scrim.
- One line per result: icon of its kind, name, then in `text_meta` what matched (ticket, branch), the
  scope and "Closed"; the kind in a tag on the right. The letters found are bold on a light `accent`.
- The keyboard stays in the field. Up and Down move the chosen line (`surface_muted`), Enter opens it.
- `>` lists actions instead. The first line is never one that approves.

## Points

A point is a numbered remark the user leaves on a task. Its number never changes. "Handled" means
checked or dropped by the user: an agent saying "done" only moves it to **To review**.

- **The section Points** of the column of a task, under Agents, Git and Files, is the one place where they are
  listed. Its heading says what waits ("1 to review"), else "2 handled out of 9", and has a "+". Then groups, always in this order, an empty one left out: to review, to resume, sent, in
  progress, available, for me. Each has its count and one short line that says what it means. The
  handled ones are one folded line at the end.
- **A row**: sign or box, number, text on one line, then in `text-muted` what the agent said or the note
  of the user, then the place. At the right, words for what is asked now ("It is good", "Do again", "Take back",
  "Share"), a pencil, and "…" for the rest (move, drop, delete). Only what can be sent has a box, for
  several at once, and its own **"Send"** button, which is also first in "…" with the name of who gets it.
- **A place** (lines of a file, passage of a document, message, terminal, picture) is a link that opens it there.
- **An open point** shows its rounds, oldest first: what was asked, what the agent answered, the proof, the
  verdict. It unfolds under its row.
- **The band** at the bottom exists only while something is ticked: the count, the numbers, what will happen,
  and one dark button whose words follow the route ("Send to Dev", "Launch with 2 points"). The arrow beside
  it gives the other ways: next batch, with my review, new task. A promised point says when it leaves, with
  "Cancel"; the launch panel and the review say it again under **Also leaving**.
- **Redo** and **drop** open under the row, never in a dialog. Redo asks for a note and takes pictures; the
  reason of a drop is optional.
- **A notice** at the bottom says what was done, with **Undo** for a few seconds. One at a time. It is a
  dark line in the free part of the status bar, on every screen: it covers nothing and nothing moves.
  Too long, its words are cut and whole on hover. A deleted
  private point only leaves the disk when that time is over.
- **Private points** have a lock and no number. No agent sees them until "Share".

### Quick note

- Alt+N, or the list-plus icon, from anywhere. It opens near the pointer when there is a place, else in the
  middle, with the keyboard in the field. Enter saves, Shift+Enter breaks the line, Esc closes. A
  click beside it closes it only while it is empty. Saving starts no agent, and the note says so.
- **Send to …**, beside the save button, saves the point and gives it at once to the agent named. It shows for a
  point shared with the task, when an agent can receive it. When the sending is refused, the point stays saved and the
  reason shows.
- The place is filled from what is selected: lines in the changes, passage of a document, text of a message,
  text of a terminal. "Remove the place" takes it off. A pasted picture is added to the point.
- The task is the one on screen, and can be changed: this drops the place. With no task on screen, the
  search of tasks comes first, drafts and finished ones included, closed ones not.

### From anywhere

- One shortcut works outside HoneyPot, hidden in the tray included. It is off until the user records keys
  in Keyboard shortcuts, under the shortcuts of the app: at least two modifiers or a function key, never
  Alt+N. Keys that another program has, or that type a character (AltGr), are refused and the old ones stay.
  `--quiet` and `--mock` ask no key of the computer. Linux says that it cannot.
- It opens a small window of its own (540px, a fifth down the screen in front, above the rest). On top, in
  place of a title, one choice of two segments, **Point on a task** or **New task**, then "Ctrl+Tab" in
  small grey, and the cross. The text and the pasted pictures stay when the choice changes. The choice is
  never remembered: the window opens on the point, except for a draft not sent, which reopens in its choice
  with its project, and with no open task, where it opens on the new task. No dictation there.
- A draft whose task or project is no longer there keeps its words and asks for another ("Choose a task",
  "Project not found"), its button off: it never goes elsewhere without a word. While a note is on its way,
  its words fade and nothing in it can change. When the disk refuses the words, a red line says that they
  are lost if the app quits; a close that finds that line not shown yet shows it and stays open.
- **Point on a task**: the task opened last, changeable with the search of tasks, the text, who reads it,
  Enter. With no open task, the list says to choose "New task".
- **New task**: the field above the text is the project: that of the task shown on the point side until one
  is picked by hand, "Name · Machine" on another machine (a long name is cut, never the machine), "No
  project" as the last line of the list, a grey line for a machine that does not answer. No project at all:
  "No project", no chevrons, nothing to click. No share choice; the button is "Create the task"; one line
  under it says that the first line is the title and that no agent starts. The title and the creation are
  those of the New task dialog.
- **Keys**: Ctrl+Tab changes the choice from the text and leaves the cursor there; on the choice, the arrows
  change it without leaving it. Changing closes the open list, except the list of tasks of a point that has
  none yet. Enter notes or creates, Escape leaves the list, then closes.
- After a task: "Task created in <project>" (or "without a project") and its title, then the window closes.
  Created but a file refused: it says that files are missing, stays open, and cannot create a second time.
- It takes the keyboard because the keys were pressed, and gives it back to the program that had it.
  Enter notes or creates, says so, and closes; Escape closes and keeps the text for next time. When the service
  refuses or is away, the text stays and the reason is under it.

## Board

- One list of all tasks. The title says first what waits: "7 tasks wait for you", then small, "of 14 in progress".
- **"7 points to review"** is a filter above the groups, there only when a point waits. It turns the Board into
  the points themselves, by task, with "It is good" and "Do again" on each. At the last one the Board comes back and
  the notice says "Everything is reviewed".
- **"5 to try"** is a quiet entry beside the cards/list switch, there only when something is left to try. It opens one
  dialog with what only the user can check, over all the tasks, grouped by place: on your phone, on your PC, elsewhere.
  A row: a box, the text, the title of its task (opens it), and a thumb down that opens one optional field under the row;
  sending it adds a point to the task. What was answered stays in its place, ticked, until the dialog closes: a second
  click undoes it. On the phone the entry is a line above the groups, and "Undo" is said at the bottom for 8 s. The rules
  are in `honeypot_view::tries`.
- **"Since your last visit"** is one band above the groups. First what is new (decisions, finished
  tasks, documents), then, after a rule, what stays there until it is dealt with (going in circles,
  points to review, forgotten points). A count at zero is left out; with nothing at all, one
  sentence says so. A click on a count filters the Board: the title says the filter, and "Show
  everything" removes it. The double check marks the news as seen, with "Undo" for a few seconds.
  "What happened?" asks the concierge and unfolds its text in the band: one paragraph per sentence,
  the tasks it names are links, then who wrote it and when, **Redo** and **Close**. While it writes, the
  text before stays; a refusal says why in the same place. Nothing is written before the click, and
  without a concierge the button is not there. The mark of the visit does not move while the Board is being read.
- The groups fold: a click on their title. The folds are remembered, and shared with the task list of
  the Thread. **For later**, **Snoozed** and **Closed** start folded. Folded, **Your turn** shows its
  count on amber, so that it is not forgotten.
- Every group takes the whole width, one under the other. The wider the window, the more columns. At
  1000, 1440 and 1920px: two, three, three for **Your turn**; one, two, four for **Moving without
  you**; two, three, four for the small cards. A row that is not full gives its room to its
  cards. The widths where it changes are in `honeypot_view::board_layout`.
- The search field and the project filter are right beside the title, not at the other end of the
  window. When work goes on and nothing waits for the user, a green check says so after them, unless
  a filter hides tasks.
- **The first task that waits is one large card on `honey`**, as high as the cards beside it: what it asks for and since
  when, its title in Funnel Display, the request, the last words of the agent, the tests, the points and the files, then its
  answers. It is the only strong yellow block of the page (`board/first.rs`).
- **Your turn** comes first, as cards that take the answer on the spot: title (two lines at most), the request (two lines), at most two answers (and an "open" icon), project,
  progress, agent and worktree counts. After the first one, cards are white, with a `honey` square that holds the icon of the request. Failed, interrupted and
  to-review tasks are here too.
- Then **Moving without you**, as quieter cards: title, since when, one sentence, the measure, the
  chips. All have the same form, whatever their number.
  - **The sentence** is what matters most now: an alert, a failure, the last result, else the last
    words of an agent in quotes, with who said them and when. Red when something is wrong.
  - **The measure** is a bar in pieces, one per step or point: done, in progress (lighter), to do.
    Steps added on the way are hatched. The words beside it name what is counted ("Plan: 4 of 7
    done"). Without a plan there is no bar: "no plan announced".
  - **The chips**: what needs a look first, in `text` (to decide, points to do), then in
    `text-muted` the points to review, what an agent does now, the files, the agents, the other plans.
  - **An alert** (going in circles, no progress…) has three icons at the end of its sentence: see
    the tries, write to the agent, hide. Hiding answers with "Undo" for a few seconds. A task that
    goes in circles comes first in its group.
- **"New"** is a grey pill beside the time, on what changed since the last visit. It goes away when
  the task is opened.
- **Waiting**, **Snoozed** and **Finished** are small cards: the icon of the state, title,
  since when, project, documents, worktrees kept. Only a task that waits or was cancelled has a
  sentence: "finished" is already the name of the group. **Closed** (the last closed first) has the
  same columns, as grey lines without a card. Empty groups are hidden. A click opens the task.
- **Actions on a task** are in the head of its preview, the same on the Board and in the Thread, whatever the
  state of the task: one bar of small icons with a tooltip, never over the name of the task. The bar does not scroll.
  In order: open in its own window (a click on the card opens it in this one), the answers to what the task asks, a line, add a point, then the actions. The options of
  a question keep their words, under the text. The rules are in `honeypot_view::task_tools`.
  Only what the task allows now is there: launch, pause, resume,
  relaunch, close, reopen, delete. Close and delete still ask first. Deleting keeps the user on the
  same screen: when the open task goes, its neighbour in the list opens in its place.
- **Pin** keeps a task in the **Pinned** group, right after **Your turn**. A pinned large card shows its pin,
  which releases it.
- **Snooze** (`AppIcon::Snooze`) opens a menu, 4 to 72 hours, and puts aside a task that waits for the user or
  is finished until then. It goes to its own
  group, **Snoozed**, and calls for nobody: no amber, not in the counts of what waits. **Cancel the snooze**
  brings it back. It also comes back by itself when the user acts on it, when its run ends, or when an
  agent asks something new. Everything finished is in one group, **Finished**: the time of each task
  says the hour, "yesterday", or how long ago.
- **The preview.** Resting the pointer 500 ms on any task, or Space on the card that has the
  keyboard, shows more of it: the step in progress, the last words of an agent, what is to decide
  and to do, who works on what, the last facts. It never repeats the sentence of the card.
  - It opens under its card, else beside it, else above, over a card of **Your turn** only when no
    other place is free. When it would hide the answers of its own card, only Space shows it.
  - It is 360px high at most (400px in the Thread): its body scrolls under the bar of actions.
  - The pointer can go onto it. It closes 200 ms after the pointer left the card and the preview, on
    a click or on Esc; one opened by Space stays. Tab goes from the card into it.
  - **The panel icon**, at the end of the bar, keeps it on the right, 380px wide, up to date, one at a time; the columns are counted
    on what is left. Esc or its button closes it. A window under 1100px has no such icon.
  - The rules are in `honeypot_view::{board_preview, preview_place}`.
- **The compact list** is the same Board with one line for each task: the switch *Cards / List* at the end
  of the title line, remembered. A line holds the sign, the title, "New" as a dot, the sentence, the measure
  and the time. Same groups, same order, same counts as the cards.
  - **The filters** are at the top, none ever hidden, each with its count: all, your turn, blocked, points to
    review, new. One at zero is in the placeholder colour. A filtered group says "1 of 4".
  - **Keyboard**: Up and Down go from line to line, Enter opens the task, Space its preview, Esc
    closes it. The line chosen by the keyboard or the pointer shows its two answers.
  - "Work through N tasks" stays a light button here: the lines lead, not the button.
  - Only the lines in view are drawn, so that 120 tasks scroll as well as 40. All plain lines have the same
    height. `--screen board-list-120 --frames <file>` measures the frames of a scroll.
  - The words, the counts and the filters are in `honeypot_view::board::list`; the phone and the task
    bar call the same functions.
- **Several machines**: each has its own mark of the visit. The band names the machine only when there
  are several.
- **The icon in the task bar** (Windows) has the number of tasks that wait for the user, "9+" at most,
  and no mark at zero. `--quiet` holds it back.
- **For later** is a drawer at the bottom, outside the scroll: one line when folded, half of the page
  at most when open. It holds the tasks not started (the last line written in them, how long ago,
  a launch icon), then the tasks the agents propose. The age reads "just now" or "5 min ago", never
  a bare count of seconds: nothing runs, so nothing must look like a stopwatch.
- **A review by an agent** is one phrase on the card, the same in the list, the head of the task and the
  notices: "Review in progress" (among the tasks that move without you), "To review, 3 remarks from the review",
  "To review, the review failed". The words are in `honeypot_view::agent_review`.
- Tasks stopped together offer one "resume all" button.
- The heading of **Your turn** ends with the order of the cards (two choices, only when a task holds
  others) and the primary button "Work through N tasks".
- A card that holds other tasks says so in one quiet line above its progress. A click lists them.

## Decision queue

- One request at a time, in a centred column of a readable width (nothing else would fill it), on its usual card. Nothing competes with it: the
  title is the position ("Task 2 of 8 · request 1 of 3"), "Pass" and "open the task" stay at the top
  right, away from the answers.
- Under the card, quieter: the alerts of the task, what an approval starts, the tasks that wait.
- The keyboard goes to the title with each request, never to an answer. For 400 ms after a request
  comes, the answers do not take a click: it may be the end of a double click.
- While an answer is on its way its card says so and its buttons are off. An error is written on the
  card, above the buttons.
- On the task, its details or its review, an `accent` bar under the header leads back to the queue.

## Projects

- One tree: groups, groups inside groups, projects as leaves, tasks under the projects. A thin
  vertical line per level. Groups before projects, both by name; "Tasks without a project" at the end.
- The title says first what waits: "7 tasks wait for you", then small, "in 3 projects out of 5".
- Four columns of counts, those of the Board: your turn (a `honey` pill), moving (a pale blue pill), waiting, later. The
  pills stay when the line is open. A zero is left blank. A folded project that waits for you has a second line: the title
  of its first task, in the order of the Board, and what it asks.
- Groups have a soft background and their name in Funnel Display; projects are in Sans semibold.
- Groups start open, projects folded, the finished tasks folded under "3 finished". The folds are
  remembered. "In progress only" hides the projects where nothing is left to do.
- A task is one line: status (written once, on the first of its kind), title, sentence, progress,
  since when. A task linked to a group is right under that group. A task linked to several projects
  shows under each of them, with "also in…", and counts once in their common group.
- **Worktrees** are under their task, one line each: a branch icon (blue when an agent is in it),
  its name, its branch, its repository, who works there, and an icon that opens its folder. The line of
  the project says how many its tasks hold.
- **The name** in the New task dialog is optional, over the text: left empty, the task takes the first words of the
  text. The keyboard starts in the text.
- **"+" on a project** opens the New task dialog, already linked to it. The project unfolds, so that
  the new task shows.
- **"…" menus** hold the rest. Group: new task, its tasks on the Board, new project here, new group
  inside, rename, move, undo. Project: its sheet, its own window, new task, its tasks, move, edit, open
  the folder, open a terminal of the system (one line for each repository), remove from HoneyPot.
- **Right click**, everywhere: what has a "…" opens the same menu where the mouse is (`context_menu.rs`): a group
  or a project here, the title of a group of tasks, a point, the head of a document, the foot of a review
  and its open request. A new "…" gets its right click too.
- **Editing stays on the page**, in a dialog. A project ("Edit the project…" in its menu): name, agents at
  once, repositories; saved with a button, and closing with unsaved changes asks first. "All settings"
  opens its page. A task (the pencil at the end of its line, not on a finished one): name, what to do,
  files, links, criteria; saved by itself as on its page.
- **Moving**: drag a line onto a group, or "Move to…", which shows the tree without the impossible
  places. **Undoing a group** destroys nothing: its content goes up one level. Both answer with a
  notice at the bottom that offers "Undo".
- **A folder dropped on the window**, on any page, is proposed as a project. While it is over the
  window, a frame and one dark line at the bottom say so. The dialog asks for the name (that of the
  folder) and the group; dropped on a group of the tree, that group is already chosen. Several
  folders make one project each, in the same group. "More options" opens the full form with the same
  values. Files alone do nothing, except where a task takes attachments.
- **Two projects may have the same name**, in different groups. Where the group is not in sight (cards,
  chips, filter), such a project says it: "master / apis". The same name twice in one group is refused
  when a folder is dropped.

## Sheet of a project

- A window (1120 x 800 at most) over the screen, never a page: the work in progress stays behind it. Esc or the cross
  brings back the same screen. Something typed and not saved asks first, in a line at the top of the page.
- **It opens from** the name of the project on a card of the Board and in the title bar of the Thread (its icon alone
  when narrow), the button of its line in Projects, and the button of its line and of its page in the Configuration.
- Head: the group in small, the name, "New task" already linked to it, open the folder, edit, close.
- Five pages in a menu at the left: Overview, Conversation, Memory, Pull requests, Planned. Under 860px the menu keeps
  only its icons. A `honey` count says how many things wait for the user on a page.
- **Honey only for what waits for the user**: a decision, a fact to keep, a pull request to look at. The rest is in
  white boxes.
- **Conversation**: the ideas of the agent are cards with their button; under the box, "Nothing starts without your
  click". A card done says so and links to its task.
- **Pull requests**: a remark of someone who cannot write in the repository carries a red warning. The two rules that
  let agents repair alone are boxes at the bottom, unticked at first.
- **Planned**: launch now, pause, change and delete are icons on the line; "Resume" is written, because its sign would
  be the one of "launch now". Deleting asks in place of the line.
- An error shows inside the window: the banner is behind it.

## Thread

- Left to right: the task list, the agents of the open task, the main area.
- **Task list**: one line with the search field, the project filter as a funnel icon (the chosen project is
  named under it) and the arrow that folds the list, then the groups of the Board, with the same folds, and the
  drawer **For later** at the bottom. J / K move to the next or previous task of the open groups.
  Folded into its rail, the list shows the tasks in progress and the open one.
  **The more a task needs the user, the more room it takes.** Your turn: a pale
  yellow card, what it waits for, then since when for the open one. Moving: a white card with a thin border,
  one sentence that says what it obtained last, then its measure: a bar in pieces and its words ("4 of
  7 done"). Waiting: one line, with why it waits in a few words. Finished, snoozed and closed: one grey line; the
  action icons take the place of the time under the pointer or with the keyboard focus. The open task is
  a card in the colour of its head; closed or snoozed, it stays a line, on a light grey. On the cards, the
  progress is also a ring around the initials of the task, as in the rail. The arrow that folds a group
  is always in sight. In the rail, the cell of the open task has that colour too, edge to edge. An unknown progress shows no bar. The words come from
  `honeypot_view::board`: the list, the head of the task and the preview say the same thing.
  An agent that **goes in circles** gives its task the `InCircles` icon in `danger` in place of the dot,
  and a sentence in `danger`; the task stays where it is, because it still works.
  A question that can wait is a pill beside the measure ("1 to decide"): the card keeps its colour.
  The titles of the finished and closed groups, here and on the Board, hold a menu **…**: **Close all**
  (finished only) and **Delete all**. It acts on the tasks the filter shows. One question lists them, those
  whose work would be lost first and in `danger`; they go one after the other, and a refusal does not
  stop the rest. The dialog stays open only to say what was kept or refused.
  A task that waits for you says since when, not its progress. A permission request takes **Allow**
  and **Deny** on the spot; the tooltip of Allow holds the exact command.
  Resting the pointer on any task opens a light card beside it, in the rail too: its projects and
  groups, the whole title, the start of the description, then where it stands. When it waits for
  you, the request comes last instead (commands, question and answers, steps of the plan, error),
  with the same bar of actions as on the Board: the pointer can go to the card, which stays open under it.
- **Titles of the groups, in the task list**: in Funnel Display, with their count in a pill: yellow for
  "Your turn", blue for the tasks that go on alone, grey for the others.
- **Marks of the task list**: a dot in the colour of the group before the title of a card, `accent` or
  `running`; the `InCircles` icon in `danger` replaces it. A line has an icon: clock or pause in gray
  (waiting), check in `success` (finished), cross in gray (cancelled), archive in gray (closed). In
  the rail, the border of the square says it: `accent`, `danger`, or thin.
- **Marks of the cards on the phone**: a bar of 4 px on the left edge of the card, `honey` for what waits
  for the user, `running` for a task at work, a pinned one included. No icon tile there: the title needs the width.
- **A permission request reads as a sentence**, on the Board too: what the agent says it is for, else
  the programs it runs, never the raw command line. A deletion or a push is always said first; in
  the task list it is in red.
- **Agents**: "The task" comes first when there are several (back to the conversation), then the agents
  either as a **tree** (without a worktree, one group per worktree, finished, earlier runs) or as an
  **inbox** (who asks you first, then latest activity). Under the name of an agent: what it does now or
  what it waits for, in the words of the preview, on two lines at most, and for how long at right.
  Only an agent that works has a turning icon; the one that goes in circles has `InCircles` in `danger`.
  An agent that asks is always on pale yellow, with a `honey` square: it waits for you. The **"+"** of the heading launches an agent in the task, through the launch dialog, also while others
  work. It is off when the task is closed or waits for another one, and its tooltip says why.
- **Widths**: 272 for the task list, 264 for the open task's column, 52 for each once folded. Their right
  edges can be dragged (220 to 640), or moved with the arrow keys; a double-click gives the usual width back. The widths are kept
  between runs. In a small window the columns shrink, so that the conversation keeps its room.
- **Agents, Git, Files and Points** are the sections of the column of the open task. One is open at a time:
  it takes all the height, and the headings of the others stay in sight. A closed Git section says
  what waits ("5 files not committed").
- **Git**: the branches of the task. A branch shows up to three lists: changed files, commits to
  push, commits to merge. Each has its count and the one button that moves it; the first button is
  the black one, and its question opens right under it. A file reads name first, then folder, then
  what changed. Eight lines per list, then "show the others". With several branches, each one folds
  to its name and one line; the branch in conflict, else the first with something to do, is open.
  Above them, the pull requests of the task: the open ones with their tests and their review, then the trace of those
  merged or closed. A click opens the site. The heading has a push button while commits wait, even folded. A
  project folder with nothing to do says that everything is on the server.
- **Head of the task**: one line of 60px over the whole width of the open task, above its column and its
  tabs, `honey`, `going` or plain. At left, the name, the project and a pencil that changes the name in
  place. At right, the state in words ("To review", "4 of 7 done"), one small square per step, then the actions.
  A full square is a step done, a half-full one is at work, an outline is to come, a dashed one was added since
  the plan was agreed. A dot in the outline is a point an agent did and the user has not checked: the words then
  count those first ("6 points to review, 1 not sent"). Once the task is finished or closed, that square is full
  like the others: its card still says that the point was not checked. A question answered without a new plan keeps the steps of
  before. A work already in the main branch says **"Already in main"** instead of "To review", on a quiet
  background, and goes to the finished tasks: it waits for nobody, but only the user closes it, and its review
  can still be opened. The pointer on a square says which step it is and what it holds. In a
  small window, the project goes first, then the details of the state, then the words; the squares stay.
  **One dark button at most** on the page: the buttons of the head are light.
- **Its own window**: the last button of the head (`OwnWindow`) opens the task in a window beside the main
  one, or brings back the window it has. That window has the title of the task and a bar of 44px: the logo, the
  title, the service chip when there is a problem, the way to the main window. No list of the tasks, no sections
  of the app, no levels of the accounts in the status bar. What is not about its task (another task, the Board,
  the settings, a new task) opens in the main window, which comes back when it was closed. A closed task keeps
  its window; a deleted one closes it. Closing it asks first when a command runs in one of its terminals, or when
  a file is not saved.
- **The window of a project** (from its "…" menu or its sheet): its Board and its tasks, with the name of the
  project beside the logo and no filter of projects. A new task starts linked to it. The other sections open in the
  main window. It closes when the project leaves HoneyPot.
- **Home of the task**: the state bar over the whole width, then columns that follow the width of
  the page, not of the window:

  | Width | Columns, left to right |
  |-------|------------------------|
  | under 1080 | one: the band "Where it stands", what waits for you, then the conversation |
  | 1080 to 1699 | the conversation, then one column: "Where it stands", then "The request" |
  | 1700 to 1899 | "The request", the conversation, "Where it stands", each with its own scroll |
  | 1900 and more | the same, then "Technical details" in short: steps, runs, folders, signs of progress per agent, checkpoints |

- **Conversation**: one thread for the whole task (you, the concierge, the agents, documents,
  questions and their answers), as a chat. The concierge and the agents speak in bubbles at left
  (`bubble`) with a round sign, you in bubbles at right (`bubble-you`); who and when in small text.
  What happened (a launch, a step) is a small centred line. Once answered, a question stays as a
  quote with the answer. The box at the bottom writes to the task. A short conversation sits at the
  bottom, over the box.
- **What to answer**: when the agent has finished and proposes an answer, it is in `text-subtle` in the empty box,
  with a small "Tab" key after it. Tab, or a click on the key, writes it in the box; nothing is sent before Enter.
  Typing hides it. Claude Code alone proposes one.
- **Commands**: "/" opens the list of the commands at the start of the message or after a space.
- **Logbook**: a **batch** is what you asked in one go and what came of it. When it ends, its card
  takes its place between the messages, as wide as the box to write.
  - The card: "Batch 3: what you asked", how long and when it ended, then named lines: Done, Left, To
    decide (or the answer you gave), Now (the latest batch only), and in grey who wrote it: the
    concierge, you, or HoneyPot, which then only quotes the agent. The foot holds the facts, which are
    never written by a model: files, tests, documents, points. An underlined fact opens: Git, the
    document, the points in the column beside. The latest batch is open, the others are one line.
  - Two icons, **correct** and **redo**. Correcting turns the lines into fields; the question asked keeps its
    text. Redoing a note you corrected asks first, in the card: "Redo will erase your correction."
  - Without a text, the card says why in one line; when the concierge is off, a button turns it on.
  - The batch at work is one line at the end: a turning icon only when somebody works.
  - The index of the batches is a column of small marks at the right of the conversation, as in a chat. The
    pointer on a mark says its batch, a click shows the card, open. The icon
    `OnlyLogbook` (`list-filter`) leaves only the cards in the conversation; "Show the whole
    conversation", at its end, brings the rest back.
- **What waits for you** (a review, a question, a permission, a failure): cards answered in place, first
  what holds the task, then the alerts, then what can wait. They never scroll away with the
  conversation: fixed at the top of the column "Where it stands", or above the conversation when there
  is one column. They take 55 % of the height of the column at most (45 % above the conversation), then
  scroll on their own. With several, a heading counts them: "2 to decide, none of them holds the work".
  - Every request is on pale yellow with a `honey` border, and what is asked is its title, in Funnel Display.
    **"Your turn"**: nothing goes on without the answer. **"To decide"**: the work goes on.
    With one column, a question that can wait and whose words and answers fit takes one line; its explanation and
    its document go on a small muted second line.
  - A question: its first line, the explanation, who asks (a link to that agent), the answers as light
    buttons, since nothing says which one is right, then **Answer something else**, which opens a field
    under them with the keyboard in it. Enter sends, Escape folds it and keeps the words. The one dark
    answer is the one its author recommends. A question asked in a document and in the conversation
    is one card, and its answer goes to both; "in Plan, version 3" opens the document. Writing to its
    author in the conversation answers it too: the card leaves. Once answered on the card, it says your answer and **Change**, until the agent has read it.
  - **One card for one problem**: the alerts of a stuck task are lines of its first request, with a quiet link "Dismiss
    this alert". Without a request they have a card of their own, in the same style.
  - **An agent that goes in circles**: a white card with a title in `danger`, one sentence with the count, then
    each try with its time, what failed and what had changed. Three icons: open the agent, write to it
    (the keyboard goes to its message box), hide. A hidden alert leaves one line with **Undo** for 6
    seconds; the service only hears of it after that. It comes back after 3 new failures.
- **Where it stands** opens with four labeled lines for the latest user request:
  **Request**, **Done**, **Now**, and **Awaits**. Done uses the results of finished steps,
  or their titles when there is no result, or the last words of the agent when it gave no steps. Now gives the step and its elapsed time.
  When the agent has gone quiet, the screen names the action HoneyPot saw and how long
  the agent has been quiet. Blue marks ongoing work; honey marks what awaits the user.
  The answering cards stay above the summary.
  - **The steps** lists results and durations, with one line per agent when several work.
    It opens by default in a desktop side column and starts folded on the phone and
    in the desktop band. **Earlier requests** starts folded and shows the step counts,
    end times and recorded results. A step opens its recorded files, commands, checks,
    and agent messages. The screen reads those details on opening the step.
  - Tests and files, documents, points, and notes keep their own places. Forgotten
    files stay below the documents with **Publish** and an action to ignore each file.
  - When the task is over (finished, failed, cancelled or closed, nobody at work),
    **What was done** stays below the latest request, with its tests and files.
  - **Latest report** is a card of its own: its title, its conclusion, what it asks of the user, and
    **Read the report**, dark until the last version is read. It comes before everything else of the column,
    except while an agent works: then it goes under what happens now. In one column it is one line above the
    conversation. The documents under it are the "Other documents". It says
    how many files changed since. On the Board, a task to review has **Read the report** beside **Review**: before
    it, and dark, until it is read. One dark button at a time: **Review** is then light, there and in the task.
    The phone has the same card, before the request to review.
  - **Where the code stands** is under the report and in the summary: short facts read from Git when shown, a green
    check for what is settled, a clock for what is not (committed, in main, sent). Two buttons follow, **Merge into
    main** and **Make a PR**. Each one asks first, in place on the PC and in a sheet on the phone: what will
    happen, and the commit message when files are not committed. A PR already open gives **Open the PR**, and
    **Update the PR** when there is something new. Merge is dark only once the report is read. Neither shows while an
    agent works there. A conflict changes nothing and offers **Ask the agent to solve it**. A merge, whoever did it,
    and a PR each leave one line in the conversation.
    Without a summary it gives the last words of an agent, when known.
- **An agent at work** has two layers. What it announced itself (its step) comes
  first. Under it, smaller, what its events show: up to 5 running actions with
  their time, then the number of others; what it waits for; files changed; its last check, red
  when it failed. When nothing runs, its last action ("Last action: Runs cargo
  test. Last sign: 12 min"), or "No visible action": never "is thinking", never "almost done".
  After 5 minutes of work without news from it, say so, in grey: "No news of its progress for 25 min
  (18 actions)". The point or item it handles shows the same two lines: its action and its silence.
- **Agent**: its work opens in a tab, next to the conversation or beside another agent.
  - The head, its open tab and its card in the list share one colour: `honey` when it waits for you ("Waiting for your
    answer for 6 min"), `going` when it works, plain when it is over.
  - Head: its state, its steps (small squares, "Step 3 of 5, …", a click lists them all), the pictures only, the
    search (Ctrl+F; Enter goes to the match before, Shift+Enter to the next one, Escape closes),
    the reading width.
  - **Reading width**: the conversation is a centred column: narrow (660), normal (796, the
    default), wide (1100) or all the room. One choice for every agent and task, kept between runs.
  - What it was asked is a card, what you wrote a bubble at right, what it answers plain text
    with its time and a copy button. A line marks what is new since your last visit.
  - The work of a finished turn is one folded line ("Worked 49 s, 6 actions, 1 failed"). Unfolded,
    one row per tool: a file opens its changes in colours, a command its output. Failures are red.
  - A background command is one row where it started: a spinner and its time while it runs, then
    how it ended. The ones that run also stay over the message box. When the agent only waits for
    them, the last line says so, not "thinking".
  - After a turn, one card lists the changed files.
  - At right, one tick per message. Resting on a tick shows, beside it, the message of that turn and
    the start of its answer, between the messages before and after, paler the further they are. The
    card follows the pointer from tick to tick; a click on a tick or on a message goes there.
    "Go to the end" shows as soon as you scroll up.
  - Foot: your messages the agent has not read yet (send now, edit, remove), the box to write to it
    (Enter sends, Shift+Enter makes a new line), then its project and branch. While it works, the
    box has its model, its rights and the stop button. Once it has finished, the box stays, with
    its model, its effort and its rights: a message makes it take its conversation up again. Only
    closing the task takes the box away.
    In a low window, the empty box folds to one line until it takes the keyboard.
    Those messages also show in the task's thread.
  - The name of a document of the task, written as code in a message (`plan`, `plan#P2`), is a
    link: a click opens the document in a tab.
  - Signed out of Claude: a bar on top of the app offers to sign in again. The agents wait and go
    on by themselves afterwards.
- **Permission card**: one sentence (who wants to do what), why, then the command, one simple
  command per row. The rows that act stand out; the ones that only read are grey, and folded when
  there are many. For a file outside the working folder, a row above the buttons says how far
  "Always" goes: this file, its folder, or a wider one. Under the buttons, exactly what "Always"
  will remember.
- **The request**: the description, the success criteria (a list, changed in place), the linked
  projects and groups, and a quiet red "Delete the task".
- **Document**: opens in a tab of the task (`screens/thread/document_*.rs`).
  - Head: the title, the version (a menu of the others), who wrote it and when, then compare, write
    and "more" (my notes, the agent's conversation). Open, a menu has the keyboard: arrows, Enter,
    and Escape gives it back to its button.
  - First, what is left to decide: a card on `honey` with the open question, "To decide, 1 left out of 2". One dark button at
    most, the choice its author recommends. An answered question folds to one line, with **Change** until the agent reads it.
  - Then the essential, and what changed since the last reading.
  - Points to review have a pale yellow pill, and so has their filter.
  - Then the points to handle, then the text, with its outline at the side when there is room.
  - Passage: select text with the mouse, or walk the paragraphs, points and table rows with the
    arrows and Enter. Four gestures: add a remark, note for me, ask, follow as a point. What
    was done is said over the page, with "Undo" when it can be undone.
  - Remarks: the passage keeps a pale blue mark. Its card is beside it, in a column that shares its
    place with the outline ("3 remarks | Outline"); without room beside, the card goes under the
    passage. A click on a card makes its passage stand out. When the version on screen no longer has
    the passage, the card goes first, with the words it was about.
  - While remarks wait, a bar stays under the text: how many, a word for the whole, and the dark
    **Send to Dev**. Approving the work says how many are not sent.
  - Comparing: added words on green, removed ones struck on red, unchanged parts folded.
  - Old version: says so, has no pencil, and shows its points "as published" or "as followed now".
  - Writing: a newer version never replaces the words being written. The conflict is shown, and the
    person chooses. Words not sent stay with the page when the person leaves it.

## Review by an agent

A second agent reads the request and the changed code, changes nothing, and gives its opinion. In French
"revue" is always the one of an agent and "relecture" the one of the user.

- **Ask for a review** is in the head of a task to review, beside **Review**: a light button, because reading
  the work yourself stays the first answer. It opens a small window under it, not a dialog: the agent
  and its model, the whole task or only the last batch, what the last reviews cost, or "Cost: unknown".
  When the model of the role cannot be used now, one line says which one replaces it.
- **While it runs**, the head says "Review in progress", since when, with a stop button. The task moves
  without you: no amber. **Review** stays there: nothing has to wait for the reviewer.
- **The page** has the report of the agent at the left and the remarks at the right from
  1080px of width on, one above the other under it. It takes the place of the conversation, which one link
  brings back. The two columns (`agent_review::side_by_side`) are made for any "report left, opinion
  right" page.
- **A remark** has a box, a number, a title, a sentence, a weight (serious, medium, minor) and its place.
  Serious and medium are ticked at first. A click on the place opens the line in the changes, or the
  criterion in the guided review. A remark without a place says so.
- **Three gestures** act on the ticked ones: **Have N remarks fixed**, **Keep as points**, **Dismiss**, which asks
  for a reason without requiring it. A line says which ones stay. With nothing ticked the three are off, and
  **Review** becomes the dark button. Once handled, a remark loses its box and says what became of it,
  with a link to its point.
- **A failure** is one red sentence in the head, with **Start the review again**. It never blocks the review of
  the user.
- **At a launch** (New task, Prepare, Launch), "Ask for a review at the end" is a box above the folded
  options, with the model and, once ticked, the cost. It starts as at the last launch of the project.
- In the guided review the opinion is the first card of the left column, with the same boxes. Its first gesture
  is a light button there: the decision keeps the dark one.

## Team

Several agents share a plan, a supervisor leads them. The words, counts and choices come from
`honeypot_view::team`: the app and the phone page say the same.

- **The offer** takes the place of the welcome tab when a plan can be shared out: one row per part,
  with its model. A click on the model picks another one of the same harness. "Start the 3 agents"
  leads, "Start a single agent" stays plain. The title and the two buttons are always in sight: only
  the parts scroll between them, with a scroll bar as soon as one is out of sight. In a low window
  (under 900px), the words under the parts scroll with them.
- **The same offer on an idle task** (its plan is no longer asked about) is a card above the rest of its
  usual page, with a plain edge. "Relaunch" in the head is then a light button: the start of the team
  is the only dark one of the page.
- **The timeline** fills the page while the team works: one row per agent, from the start to now.
  Blue is work, a dashed line is a wait, the end is a green or red mark. The tooltip of a wait says
  for whom and how long. A click on a row opens the conversation of the agent. In a narrow window,
  the name and the words go above the bar.
- **Amber cards come first**, and only when nothing goes on without the user: an agent failed, the
  supervisor failed, two versions of a file change the same lines. Each choice says what it does.
  The task is then in "Your turn", and its Board card says the same words.
- **A file in two copies** is not amber: HoneyPot told the agents, the supervisor unites them.
- **The comparison** covers the page: both versions side by side, the lines each one adds in green,
  then the choices. Esc closes it and the focus goes back to its button. While the agents still
  write, it is only read, and it says why.
- **What an agent gave back** (done, left, risks, files) is under the timeline, last one first.
- **Once over**, the task has its usual page again and the team moves to a "Team" tab.

## New task, preparation, deletion

- **Links**: a task is linked to projects, to groups, or to both. Each is a chip (a folder icon marks
  a group); "+" opens the tree, with a search. A linked group covers all its projects, also those
  that join it later: they read "in the group" in the tree and cannot be ticked one by one.
- **What to do is a Markdown editor**, the same one (`markdown_box`) in New task, Prepare and the
  task description. Its bar of icons writes the Markdown: heading, bold (Ctrl+B), italic (Ctrl+I),
  the three lists, quote, code, link, attach a file; the eye at the right shows the result. Enter
  goes on with a list and ends it on an empty point.
- **A pasted screenshot goes into the text**, on its own line at the cursor, and is drawn under
  that line while you write. Moving or removing the line moves or removes the picture; a click on
  it enlarges it. Other files stay chips under the text.
- **New task** is a dialog over the current screen (Ctrl+N or "+", from anywhere): a task is often
  written down in the middle of another one, so it never takes you away. It holds what to do,
  files (paste, drop or attach), links, who does it (one agent or a recipe). **Create** keeps the
  task for later; **Create and launch** starts it at once. Both close the dialog, leave you where
  you were with the cursor back in its field, and a dark card under the header says what was done,
  with an icon that opens the task. The card goes away after 10 s, or stays when a file is missing
  or the launch failed. Closed with Esc or the cross, the dialog keeps the text for next time.
  The name is the first line of the text. Files are uploaded after the creation; if one fails, the
  task is kept and is not launched.
  **Import a ticket**, above the text, shows the open tickets of an account in the same dialog (a
  search, or the link of a ticket). The one chosen fills the text, after what was already written, and
  its link takes the place of the button. The cross unlinks it. Esc goes back to the text. The accounts
  are the tab **Tickets and projects** of Configuration → Accounts. **Add an account** is a guide: the site, then how to
  connect this computer and which address to read, then the result of a first reading, with what to do when it fails.
- **Prepare** is the page of a task never launched, shown in place of its thread: name, what to do,
  files, links, then folded options (planned launch, dependencies, success criteria, working
  mode, repos, ticket). It saves on its own shortly after you stop typing. The top bar holds back,
  delete, who does the work and **Launch**. The **points** of the task are listed there and in the
  Launch dialog, all ticked: an unticked one is not given to the agents and stays for later. A click
  on its text changes it. A planned launch keeps the choice.
- **A review** can be answered without opening it, on its card (Board and Thread): **Review** leads,
  then **Approve and close**, which opens the "Close the task" dialog. When steps are left after the
  review, the second button is **Approve** and the task stays open.
- **Delete the task** first says what would be lost (uncommitted files, unmerged commits) before
  it removes everything. If the work changes meanwhile, it asks again with the new list. Its trash
  icon is next to "Close the task" once the runs are over, and next to "Reopen" on a closed task.

## Error banner

A red line under the header: one plain sentence and a cross. When the service gave a technical reason,
a chevron comes first and a click anywhere on the line unfolds it: the exact words of the service, and
an icon that opens its log.

## When the service no longer answers

- The last known state stays on the screen, with its hour. **Nothing is hidden and no answer is kept
  to be sent later.** A grey band says it: since when, that the agents may go on, when the next try is.
- What may no longer be true fades to `FADED` (0.45): dots, bars, and the buttons that write. Texts
  keep their color, to stay readable. No loader turns: a grey crossed cloud takes its place.
- What only opens or reads still works.
- A screen asks `store.known()` (is there a cut, since when), then `store.is_here(task)`: the tasks of
  another machine still answer, they do not fade.

## Update

An update is never urgent, and never starts by itself: a neutral chip, no color and no badge.

- **The chip** ("Update ready", download icon, bordered) comes first among the buttons of the header.
  Under 1000 px of window it keeps its icon only. It opens a panel of 400 px: the version, the one
  the person has, what is new, and **what a click does to the agents at work**.
- **While the agents end their action**, a card stands at the top of the Board, above its title: one
  line for each agent (blue spinner, green check, grey hand), "Cut now" in red and "Cancel". It has no
  time limit. The card of a task says "ends its action", then "paused". Elsewhere the chip leads to
  the Board.
- **Cutting asks first**, and names what is lost: the action, since when; never the files.
- **While it installs**, the service is stopped on purpose: no red line, no crossed cloud.
- **After**, the same place says the new version and who went on, or why it failed, with "Try again"
  and the words of the installer on demand. A cross removes it.
- Settings › This machine holds the check, the download in advance and the restart of the agents. A
  copy built by hand says that it does not update itself. On Linux, the command to run.

## Technical details

The page behind a task (`Cockpit`), with a back button to the thread: decision cards on top, step
and agent lanes, tabs (Description, Activity by default, Raw log, Diff, Artifacts, one agent's
chat), message bar, side panel (task, run history, next decision, checkpoints, artifacts).

Under the task header, the page scrolls as a whole; the message bar stays in view and the side panel
scrolls on its own. The raw log and the diff keep a fixed height and their own scroll: at their end,
the wheel moves the page.

## Copy as PR description

- From the bar of a finished task in the Thread, and from the review. The text is shown before
  it is copied, in the language chosen for it: what changes, what is left, the checks.
- Beside it, what the text holds, and what it never holds (the conversation, the private notes). When
  the small model does not answer, HoneyPot makes the text alone and says so.
- Each language has its own text, kept while nothing new happens in the task: choosing one costs a call
  only the first time. **Write again** always makes a new call. The text on screen stays until the new
  one is there, and stays when the call fails; a line says so, with "Try again".
- The rules are in `honeypot_view::pull_request`.

## Guided review

The review of the code of a run. It goes through the requests of the user, not through the files. Plan
reviews, the other decisions, and a service too old to give the guide keep the screen of "Review", below.

- **The head of the left column** is on `honey` and never scrolls: back, the title of the task, "1 of 4 looked at" with a bar.
  Requests that did not change, or that wait for an agent, are not counted there.
- **The left column** (a third of the window, 380 to 560 px), in this order: the summary of the batch (its text, who
  wrote it, files, tests, the opinion of the reviewer with a link to read it whole), **Your requests** with "3 to
  check", then **The rest of the code** by kind of file. The bottom never scrolls: one line that says what is left,
  then the decisions.
- **A request** is one row: state icon, number, words, state. "To check" is a pale yellow pill. The open one is on pale yellow with a
  `honey` bar at its left, its last round (what was asked, what the agent answered, the proof), and its two answers, "It is good"
  and "Do again". Do again opens the note of the points under the row. A second review shows only what was sent
  back last time, and what the agent did since.
- **The code at the right** is the code of the open request: "Point 14, 2 files changed during this point".
  **This point / All the code** switches to the whole changes, with the file list. A click on a line opens
  a comment, in both. When the code also holds the work of other points, or was changed by hand, or is
  gone, one line above it says so. Moving to another request keeps the code on screen until the new one is there.
- **One dark button at a time.** "It is good" while requests are left, then the decision: "Request changes"
  as soon as one correction would leave, else "Approve".
- **When the reviewing agent asks for changes**, the bottom says it above the buttons, "Approve" reads "Approve
  anyway" and is never the dark one. `A` then opens the explanation; only the button approves. When no agent
  gave an opinion, the bottom says so.
- **What cannot be saved** is said at the bottom with "Try again", and stays written. An answer that waits for
  the save can be cancelled until it leaves.
- **Request changes** and **Approve** open a panel in place of the bottom, never a dialog. The first has the
  message and the list of what leaves with it. The second shows only when requests are still open, and gives three choices:
  approve and make a follow-up task, send them back, approve anyway.
- **After a decision**, the user goes to the task, or back to the decision queue when they came from it, and a notice says what happened, with the
  link to the follow-up task when there is one.
- **"…"** has "Copy as PR description" and "Reject and go back to the checkpoint", which asks first.
- **Keys**: Up and Down move, `V` it is good, `X` do again, `R` request changes, `A` approve. Escape closes the
  note, then the panel, and only then leaves.
- A quick approval from the Board or the decision queue that finds open requests opens this screen on the three choices.
- The words and the rules are in `honeypot_view::review`; the drawing is in `screens/review/guided/`.

## Review

- Left: the title on `honey`, the verdict of the agent reviewer, the report, the user's comments, the message
  and the decisions, pinned at the bottom. Right: the files, then the changes.
- **Go back**: a square button before the title returns to the screen the user came from, the task
  when there is none.
- **The bar of the file** lies over the code and never scrolls away, in the guided review too: the path, what changed,
  "2 / 10", the previous and the next file (`P`, `N`), **Read** (`L`) and one or two columns. "Read" goes on to the next
  file left; a file that changes again is to read again. The marks last until the app closes.
- **The code**: a long line goes on under itself, never cut. Between two lines that face each other, the words that
  changed are on a stronger ground. Two columns show where the code has 1000 px; the choice is kept between runs.
  Going back to code already read shows it where the user left it.
- **Files**: the list marks the file under the eyes and those read. The right edge of the list is dragged like the other columns of the Thread ("Widths"),
  and its width is kept between runs. The changes keep their room in a small window.
- **All changes / Since my last review**: a switch above the changes, shown when the task was already
  reviewed. A repository whose last review is gone says so and shows all its changes.
- **Comments**: a click on a line, or on the path of a file, opens an editor under it. For several
  lines: drag over them, or Shift+click the last one. With the keyboard, `C` goes to the changes, the
  arrows choose a line (left and right a side), Shift+arrows take more lines, Enter opens the editor.
  In the editor, Enter keeps the comment, Shift+Enter starts a new line, Escape or Cancel drops what
  is typed. One comment per place. It shows under its line and in the left column, where a click goes
  to the line; the file list counts them. "Ask for changes" then leads.
- The comments leave with the answer, after the message, each with its file, its line and its code.
  Until then they and the message stay when the user goes elsewhere, but not when the app closes.
- **The last review**: its message and its comments are in the left column. Each comment is also under
  its lines, with a clock icon, and says whether these lines changed since.
- **Changed by hand**: when the user changed the code while the review waited, a block above the
  decisions lists the files and the commits, before any answer leaves. It folds in a small window.
- **A fresh look**: when the code moved after the review was opened, the answer is held and the block
  says so: "Look again" shows the new changes, "Approve with these edits" sends it as it is. Outside
  of the review, a dialog asks: see the changes, or send the answer.

## Task description

- The description is Markdown. It is in **The request** of the Thread, and the first tab of
  the technical details (where **Activity** stays the default). It opens on **Preview**
  (rendered Markdown, readable width ~760 px). The images of the text show as small pictures
  (168 × 105); a click enlarges one.
- Toolbar: two icon buttons, `pencil` (Write) and `eye` (Preview). In the Thread, the preview
  shows the pencil alone, beside the title "The request". In Write mode they are
  followed by a hint, an unsaved dot with its label, then `undo` (discard the changes) and
  `save` (Ctrl+S), which is disabled while nothing has changed.
- Empty: a short invitation and a "Write the description" button.
- Write mode is the Markdown editor of New task, with its bar of icons. **Ctrl+V of an image** or a drop of
  png/jpg/gif/webp files inserts `![capture N](attachments/capture-N.png)` on its own line at
  the cursor. The upload runs in the background and shows "Uploading…" under the editor. A
  taken name retries with the next N. On failure the line is removed and an error stays until
  dismissed. Other files are attached without a link. Text paste is unchanged.
- No autosave here. Agents read the description when a step launches, so half-typed text must not
  leak into a run. Each task keeps an in-memory draft instead. Switching tabs or tasks keeps it,
  and the technical details tab shows an unsaved dot (aria "Description, unsaved changes").
  A task never launched has no run to leak into: its Prepare page saves on its own.
- Images strip: "Images · N" thumbnails of the task's files. A click enlarges the image, or
  inserts its link in Write mode. A `trash` overlay asks for confirmation before deleting.
- A closed task is read-only: Preview only, no delete.
- New task and Prepare take any file type: a picture gets its line in the text, any other file is
  a chip. A pasted screenshot is named `capture-N`.

## Dictation

- **Microphone button**: every field where the person writes sentences has one: at its right, or after the
  paperclip in the message boxes. The large editors (the text of a task) show it with its name, « Dicter »,
  at the right of the bar: an icon alone is lost among the formatting ones. Searches, paths and settings have
  none; the key works there. While it listens, the button is red and shows the stop icon.
- **Sign**: a floating line at the top centre, under the header, over the dialogs too: the
  microphone, « J'écoute », how loud the sound is, and a stop button. It never covers the text
  being written. When dictation cannot start, the same line says why and leads to the settings.
- **Settings › Dictation**: one row per model (name, what it is good at, size, licence) with one
  main action: download, resume, use. Then the microphone, then a field to try.

## Screens

| Screen | Purpose | Mockup |
|---|---|---|
| First-launch guide | Welcome, agents, folder, projects, tastes, first task | none |
| Board | Every task, decisions first | none (`Kanban.dc.html` is superseded) |
| Projects | Tree of the groups, projects and tasks | none |
| Sheet of a project | Window over any screen: overview, conversation, memory, pull requests, planned | canvas of the task (2026-12-29) |
| Thread | Conversation, agents, description and documents of one task | none |
| New task | One box, launch now or keep for later | `NouvelleTache.dc.html` (older form) |
| Prepare | A task never launched | none |
| Technical details | Steps, agent lanes, log, diff, checkpoints | `Main.dc.html` |
| Guided review | The requests one by one with their code, then approve or request changes | none |
| Review of a plan, other decisions | Diff + artifacts, approve or reject with comments | `Relecture.dc.html` |
| Configuration: chats | Free chats | `Chat.dc.html` |
| Configuration: orchestrations | Browse and edit orchestrations | `Orchestrations.dc.html` |
| Configuration: projects | List of the projects, then one project: only what is its own (name, limit, repos, instructions, its own agents, permissions learned for it), with a back arrow to the list | `Projet.dc.html` |
| Configuration: team | The model of each role: supervisor, developers, reviewer, small jobs. 960px at most, each choice saved at once, "Saved" beside the title, the recommended model at the right | none |
| Configuration: appearance | Choose the theme, import, export and delete one | none |
| Header | Logo, Board/Thread/Projects switch, settings, "New task" | `Header.dc.html` (older) |

The mockups predate the Identity, Navigation, Board and Thread sections above. Where they
disagree, this file wins.

## First-launch guide

It opens when the machine has no root folder. "See the first-launch guide again", in the configuration,
opens it later. Five numbered steps follow the welcome page: agents, folder, projects, tastes,
first task.

- **Honey is allowed here, and only here.** The welcome page and the column of the steps wear the
  colors of the logo (`honey-*`): nothing waits for the person yet, so honey cannot be mistaken
  for "your turn". The buttons stay `text`, never honey.
- **The comb fills up.** Each finished step gets a honey cell with a check, and what was chosen
  is written under its name.
- **Every step after the folder can be skipped**, and nothing found on the computer is added
  before the person says so.
- **Only what can work is offered.** The lists hold the tools that are installed and signed in;
  the concierge's list leaves out those that cannot run it.
- **Starting with the session is off until the person asks.** The switch is in the step "tastes"
  and in the machine settings, with the same words. The app then opens without a window.
- Demos: `--mock --screen onboarding`, and `onboarding-…` with `tools-found`, `tools-missing`,
  `installing`, `sign-in`, `setup-failed`, `root`, `root-existing`, `projects`, `projects-none`,
  `tastes`, `ready`, `ready-none`, `again`.

## Themes

A theme holds every color, font, text size, radius and shadow of the app. HoneyPot has two, light
and dark, and "System" follows the computer. The user picks one on the Appearance page; it applies
at once and this machine remembers it.

- **A screen never writes a color, a size or a radius.** It names a role (`theme::SURFACE`,
  `theme::text_body()`, `theme::radius()`). The test `honeypot-view/tests/styles.rs` refuses a
  value written by hand. Spacing is not part of a theme.
- **A new role gets a value in both themes** (`honeypot-view/src/palette.rs`). A test checks that
  every text reads on what is behind it, with a contrast of 4.5 at least.
- **Dark is warm, like light.** Near-black browns, never a blue grey. A surface above another is
  lighter. The primary button is light on dark, and honey still means "your turn" and nothing else.
- **Fading is not a role.** What is off or no longer sure takes `components::FADED`, never a lighter
  color picked by hand. A text to be read is never faded, the label of an unavailable button is.
- **Check a new screen in both**: `--mock --screen <name> --theme dark`, then `light`.

A theme can be exported to a YAML file, changed, and imported:

```yaml
version: 1
name: Ocean
base: dark          # light or dark: gives everything the file does not say
colors:
  bg: "#0B1620"     # always between quotes
fonts:
  sans: Georgia     # a font installed on the computer
  display: Georgia  # the titles
text_sizes:
  body: 15
radii:
  card: 4
shadows:
  scrim: 0.6
```

A wrong file is refused with its line. An export has every value, so it is also the list of the
names. Importing a theme with the name of another one replaces it.

## Color tokens

The values are those of the light theme; `palette.rs` has the dark ones beside them.

| Token | Value | Use |
|-------|-------|-----|
| `bg` | `#F6F5F1` | App background, side columns, lane tracks |
| `surface` | `#FFFFFF` | Main column, cards, inputs |
| `surface-soft` | `#FCFBF8` | Tab bars, form footers, pill buttons |
| `surface-muted` | `#F1EFE9` | Neutral chips |
| `bubble` | `#F1EFE9` | Chat bubble of the concierge or an agent (same as `surface-muted`) |
| `bubble-you` | `#DCE8FF` | Chat bubble of the person |
| `text` | `#1C1B19` | Body text, primary button background, selected border |
| `text-strong-muted` | `#3D3A34` | Chip text, icons |
| `text-muted` | `#5F5C55` | Secondary text |
| `text-subtle` | `#6A665E` | Meta lines, group titles |
| `placeholder` | `#76726A` | Input placeholders, timestamps |
| `border` | `#E4E1D9` | Card and column borders, dividers |
| `border-strong` | `#D6D2C8` | Buttons, inputs, pending steps |
| `accent` | `#E9A422` | Human gates, "your turn" items (user can pick `#3E7BFA` or `#2F7D4F`) |
| `accent-soft` | accent + `33` alpha | "Next decision" callout |
| `your-turn-bg`, `your-turn-border` | `#FEF0C7`, `#F3D98A` | What waits for you: a request, an agent that asks, a task of "Your turn" |
| `going`, `on-going`, `on-going-muted` | `#2F5FC4`, `#FFFFFF`, `#DCE8FF` | Behind the open task that goes on alone, and the texts on it |
| `on-accent-muted` | `#3D3A34` | Quiet text on `honey` |
| `link` / `link-hover` | `#7A4B00` / `#4F3000` | Links, HoneyPot MCP tool lines |
| `honey`, `honey-deep`, `honey-end` | `#F8B806`, `#F59709`, `#F58207` | `honey`: behind the open task that waits for you. The three: gradient of the logo, welcome page and finished steps of the guide |
| `honey-page`, `honey-cell`, `honey-line`, `honey-edge`, `honey-drop` | `#FEF7E4`, `#FBEBC2`, `#E6D6A8`, `#D9C48F`, `#FFFBF0` | Column of the steps, empty cells, their lines, the drop zone |
| `honey-logo`, `honey-full`, `honey-ready` | `#FFFDF6`, `#FFE9B0`, `#2F7D4F` | Cells of the welcome page; the same in both themes |
| `running` | `#3E7BFA` | Running step border/icon; bg `#EEF4FF` |
| `write` | `#2F5FC4` | "Writes" log lines and agent status |
| `success` | `#2F7D4F` | Done steps, "running fine" dot; chip bg `#E3F1E8`, chip text `#1F5A37` |
| `danger` | `#9A2C20` | Destructive buttons (border `#E0B4AE`), errors; bg `#FBECEA` |
| `read` | `#C9CDD5` | "Reads" blocks in agent lanes |
| `code-type` / `code-function` | `#6B3FA0` / `#0B5F6E` | Types and functions in source code. The other words reuse a token: keywords `write`, strings `success` text, comments `text-subtle`, values `link`, properties `running` text |

## Typography

The values of HoneyPot's own themes; an imported one may change them.

- **Display:** Funnel Display 600/700, for titles (`theme::display()`).
- **Sans:** Funnel Sans 400/500/600/700, for the rest. Body 14px, line-height 1.5.
- **Phone page:** the same two fonts, also for the figures of progress. Its files are in
  `src/mobile-web/src/styles/fonts/`.
- **Mono:** IBM Plex Mono 400/500. Code-like names (13px), log (12.5px), quotas (12px).
- Sizes: page title 26px/600 (letter-spacing −0.02em); section title 18/16/15px/600;
  body 14px; secondary 13px; meta 12px; group heading 12px/600 in sentence case, `text-subtle` (`section_label`). No text is
  written in capitals.

## Shape and spacing

- Radii: 8px (small buttons, menu items), 10px (buttons, inputs, cards, task items),
  12px (menus), 14px (sections), 999px (chips, pills), 50% (status dots).
- Borders: 1px. A running step uses 2px. The selected task uses a `text` border plus
  `box-shadow: 0 1px 0 text`.
- Padding: buttons 8px 14px; cards 10px 12px; sections 16px 18px; main column 24px 28px;
  side columns 22px 20px. Gaps: 6–8px inside groups, 18–22px between groups.
- Floating menu shadow: `0 12px 32px rgba(28,27,25,0.14)`.

## Components

- **Buttons.** Primary (`BtnKind::Primary`): `text` background, white 600 text, hover
  `#3A3833`. Secondary: white, `border-strong`. Destructive: white, `danger` text, `#E0B4AE`
  border. Small: 4px 10px, 12px, radius 8px. Answers to a decision (Approve, Allow) are
  `Primary`; `BtnKind::Accent` is not used for buttons (see Identity).
- **Selection.** Selected tabs, choices, toggles and nav items are neutral: `text` color and
  weight, `surface-muted` background or `text` border/underline. Never `accent`: the accent
  means "waiting for you".
- **Chips.** Pill, 2px 10px, 13px. State chip = colored dot + label + duration.
- **Status dot.** 7–8px circle. Filled = state color; ring (1.5px `text-subtle`) = to do.
- **Step timeline.** Vertical list, one row per step with a 22px round marker. Done: check icon
  on `success-bg`, quiet text. Running: number on `running`, the row in a `running-bg` band with a
  `running` border and a pulsing "Running" dot. Waiting for the user: hand icon on `accent`, the
  row in an accent-soft band with a "Your turn" pill. Failed: cross on `danger-bg`. Upcoming:
  outlined number (hand icon for a human gate), `text-subtle` text.
- **Run actions.** The likely next action keeps its label (Resume, Open the review, Relaunch).
  On the Thread, pause, skip step and stop are icon buttons; on the technical details page they
  keep their labels. Edit, close and (technical details only) IDE, terminal and folder are icon
  buttons. Agent rows of that page open their chat with a chat icon; checkpoints rewind with an
  icon.
- **Agent lanes.** Name (mono) + harness, then a 22px track of colored blocks:
  reads `read`, writes `running`, commands `text`, HoneyPot tool `accent`, idle `bg`.
- **Log.** Mono 12.5px rows: time (`placeholder`), kind (colored), text.
  Kinds: read `text-subtle`, write `write`, command `text`, mcp `link`, you `success`.
- **Tabs.** 13px, 2px `text` bottom border on the selected tab, selected text 600.
- **Header.** Logo, Board/Thread switch, then on the right the service chip, the settings,
  "Add a point" and "New task" icon buttons with their current shortcuts in tooltips. No counters,
  no quotas. The service chip shows only when the service has a problem; its tooltip gives the
  details, the root folder and the app version.
- **Status bar.** 28px line at the bottom, `surface-soft`, `text-subtle`: per harness its logo
  (16px, `harness_logo`) and the share used (mono 12px) of its tightest limit, no word and no name
  at any width. Gray while all is well;
  a circle-alert from the threshold, `danger` only when nothing is left, a clock for an old
  reading. Hover gives the name and the windows; a click opens the
  details above the bar, Escape closes them and gives the keyboard back.
- **Task disk usage** (the brush of the status bar). A box per finished or closed task, one per group for all of them.
  Nothing is ticked at first. The foot says how many are ticked and their size; its dark button opens the question that
  says what would be lost.
- **Model picker** (`engine_picker.rs`). One button: the logo of the harness, the model, its effort. For a role of the
  team, "Like the agent" stands above the models.
  A 40px field in a form, flat at the right of a message box. It opens a search over all the models, the
  harnesses at the left (a click only shows their models), and the effort as stops on a line at the
  bottom, which leaves the box open. No separate fields for the harness, the model and the effort.
- **Name of an agent.** A pencil on its row, under the pointer, and at the top of its page. Enter keeps
  the name, Escape drops it.
- **Message bar.** "To <agent>" label + input + primary "Send": talk to an agent without stopping it
  (technical details; the Thread has its own write box).

## Motion

A motion answers "where does this come from?" or "was my press heard?". Otherwise there is none.

- **Only on opening.** What closes goes at once. It slows down at the end: no bounce, scale or cascade.
- **Only opacity and place** change.
- **Never in the way.** The keyboard, clicks, taps and Escape work from the first image. A second
  navigation wins over the one that is still moving.
- **Only the zone that changes.** Another tab, view or chosen item fades in where it is; the list, the tabs
  and the header beside it stay still. A section that unfolds fades in, without a motion of its height.
- **Only after a gesture,** a pointer that rests included. Nothing at the start, at a first load, when the data is read again, or when the
  same tab is pressed again. On the desktop, changes less than 250 ms apart fade once.
- **Still:** rows of the task lists, live conversations, counts, search while typing, the
  command palette, the marker of the chosen tab, banners that come by themselves.
- **A tap during a page change of the phone** only follows links: nobody allows, deletes or sends on a screen
  they have not seen.
- **"Reduce motion" of the system** cuts all of it (on Linux, the desktop app does not read it yet).

| What | Desktop | Phone |
|---|---|---|
| Press | - | tint of 12 % of the text color, 100 ms |
| Dialog, sheet | 160 ms, 8px up | 200 ms, from the bottom |
| Menu | 110 ms, 4px away from its button | as a sheet |
| Tooltip, hover preview | 160 ms, 6px down from the pointer | - |
| Message | 110 ms, 4px | 200 ms, 12px up |
| Page | 120 ms, a veil that goes | 220 ms, 24px from the right, from the left on the way back |
| Tab | 120 ms, a veil that goes | 220 ms, the content alone, 48px from the side of the tab pressed |
| View, unfolded section | 120 ms, a veil that goes | 120 ms fade |
| Next request, next step of a review | as a tab | as a page |

A loading icon of the phone waits 150 ms: before that, it would only flash.

Desktop code: `components::modal` for a dialog, `floating::floating` for a menu, `zones` (`turning`,
`unfolding`) for what takes the place of something else, in the color behind it, `motion::tip` for the view of a
tooltip, `motion::appear` for the rest. Never `with_animation` for an opening: it draws the whole window again at each step. Phone:
`styles/motion.css` has every duration, `state/navigation.ts` the way a page goes, `state/appear.ts` what a
tap makes appear inside a screen.

## Focus and keyboard

- **Focus ring.** Every interactive element shows a ring when focused from the keyboard
  (`focus_visible`): 2px white gap then 2px `text` (`theme::focus_ring`). Mouse focus shows
  nothing. `Btn`, icon buttons, tabs, choices, nav items and menu rows already have it, with a
  tab stop. A custom clickable div goes through `components::focusable(div().id(..))`. A
  disabled element sets `.tab_stop(false)`. Tab / Shift+Tab move between them (gpui-kit root);
  Enter and Space fire `on_click`.
- **App shortcuts** live in Configuration → Keyboard shortcuts. Each can be reassigned or
  disabled. Defaults are Ctrl+N for a new task, Ctrl+1 … Ctrl+4 for navigation, Ctrl+K for the
  palette and Alt+D to dictate (a terminal that has the keyboard keeps both), Alt+N for point
  capture. One more, off by default, works from any program (Points → From anywhere). Use Cmd for Ctrl on macOS. Esc closes
  the top dialog. Text editing and screen-specific commands keep their local bindings.
- **A menu without a search** is drawn last, so Tab from its button would go through the page first.
  `screens/menu_keys.rs` gives the keyboard to its chosen line at the opening, Up and Down move
  inside, and its button has the keyboard again after a choice or Esc.
- **What covers the page** (dialog, confirmation, drawer with a scrim, picture enlarged) is a layer,
  made with `components::modal` or, for another place or shape, `layers::over`. Never a scrim by
  hand: a test of `honeypot-ui` refuses it. A layer has all this without a line of its own:
  - it takes the keyboard when it opens: its first text field, else the dialog itself. Never a button,
    so that Enter pressed too soon approves, deletes, launches or publishes nothing;
  - Tab and Shift+Tab go around inside, and the page behind hears no key;
  - when it closes, the control that opened it has the keyboard again, else the page itself. Over
    another dialog, it goes back to where it was in that one.

  Three cases need a call: `layers::come_back_to` when the page changed meanwhile and the opener is
  now about something else, `layers::filled` when the fields come after the opening, `layers::forget`
  when another screen opens. A new layer also adds its line to `Shell::close_top_dialog`, innermost
  first, so that Esc closes one layer at a time. What sits beside the page without covering it (side
  panel, banner, question inside a card) is not a layer: Tab goes through it like the rest.
- **Screen shortcuts.** A screen that wants its own keys (A/R to approve or reject, J/K to move):
  1. declare `actions!(thread, [NextTask, PreviousTask])` in the screen module and a
     `pub fn key_bindings() -> Vec<KeyBinding>` with a context such as `"TaskList && !Input"`
     (`!Input` keeps letters for text fields);
  2. add `cx.bind_keys(screens::thread::key_bindings())` in `app::bind_keys`;
  3. give the screen root `.key_context("TaskList").track_focus(&focus)` and
     `.on_action(cx.listener(..))` handlers;
  4. in render, call `layout::claim_focus(shell, &focus, window, cx)` so the screen gets the keys when
     nothing else is focused;
  5. a dialog owned by the screen adds one line in `Shell::close_top_dialog` so Esc closes it.
  Show each shortcut in the tooltip of its button (`ui.header.shortcut` style).

## Icons

- **Library.** [Lucide](https://lucide.dev) through `gpui_kit::assets` (gpui-kit-assets). The app
  embeds only the icons it uses: add a variant to `AppIcon` in `components/icons.rs`, which
  feeds `icon_assets!` and `AppAssets`. No other icon set, no copied SVG files, and never a
  unicode glyph (`✓ × ▸ •`) as an icon. Status dots and bullets are drawn as divs.
- **An agent that goes in circles** is `InCircles` (`refresh-cw-off`) in `danger`, everywhere: never the turning
  loader, which says that it moves forward.
- **Sizes.** 16px inline and in buttons, 14px in small headings, chips and dense rows, 28px in
  empty states and round badges (decision kinds, step kinds).
- **Icon button.** Ghost square of 28px, radius 8px, `text-subtle` icon; hover `surface-muted`
  and `text`, or `danger-bg` and `danger` for a destructive one; disabled `border-strong`.
  Every icon button has a tooltip and an accessible name, both from the i18n catalogs.
- **Page of the configuration.** One shell for all of them (`screens/config_page.rs`): 960px wide,
  1200px for a table of several machines; title, one line under it, "Saved" beside the title, the
  action of the page at the right. Then cards with a padding of 16px, whose title is a group heading
  inside the card. A setting is one row (`setting_row`): name and help at the left, control at the right.
- **Switch and stepper.** `toggle` asks for a name, for screen readers. `stepper` has two square buttons,
  minus and plus, with a tooltip; the one that cannot go further is disabled.
- **Disabled.** Always `disabled` (or `disabled_primary` for a dark button): never an opacity of its own.
- **Forms.** Cancel then the main action, at the right. Neighbours on a line have the same height.
- **A chosen row does not move.** Its border is always there, transparent when it is not chosen.
- **Icon or text.** A view keeps text on its main action (an icon may lead the label: Send,
  Approve, Launch). Secondary and repeated row actions are icon buttons on the right of their
  row. Destructive actions keep their confirmation dialog.
- **Same icon, same meaning.** Clock with an arrow: since the last visit. Crossed turning arrows: goes
  in circles. Checked list: points. Dashed circle: forgotten points. Double check: all seen. Crossed
  cloud: no answer. An eye in a frame: review by an agent. Pin and crossed pin: keep and release a preview. Flask: test files.
- **Leading icons.** Only where they help scanning: decision and step kinds, tool chips, file
  rows, section headings of side panels, criteria states. Not on every label.

## States → colors

Five families, the same everywhere (Board, task list, steps, chips). Each state also
has its own icon shape, so color is never the only signal.

| Family | States | Color |
|-------|-------|-------|
| Runs | running (task and step) | `running` (blue) |
| Your turn | answer, review, permission | `accent` (amber) |
| Done | succeeded | `success` (green) |
| Waiting | to do, waiting for a slot, paused (human or quota) | `text-subtle` (gray) |
| Problem | failed, interrupted | `danger` (red) |

A task that waits for a harness slot is **not** running: gray, "en attente d'une place".

The Board colors the dot by group instead: `accent` your turn, `running` moving,
gray waiting, `border-strong` for later, `success` finished.

## Language

The mockups are in French. The app ships in **French and English**: every visible string
comes from the i18n catalog (`honeypot-i18n`), never hard-coded. Keep labels short; check
that the English and French versions both fit.
