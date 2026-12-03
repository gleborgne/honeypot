# HoneyPot — Design system

Source of truth: the design canvas "HoneyPot — Écrans"
(https://claude.ai/artifact/1SoVLzSfH1ZhQSpuMi4jgq). A verbatim copy lives in
[`docs/design/`](docs/design/) (`*.dc.html` files, one per screen). Open them to see the
exact layout; this file extracts the rules so the desktop app (GPUI) stays consistent.

Do not edit the files in `docs/design/`: they are reference copies. Change the canvas, then
copy the new version.

## Identity (read this first)

HoneyPot is a **hive**. The agents work; the human passes by to check the hive and harvest
decisions, then leaves. The user does **not** live in HoneyPot. They come for two short gestures:

1. **Take stock** — "where is each task?" Answered in ten seconds, without a click.
2. **Decide** — answer what waits for them, fast and safely, then go back to their own work.

Every screen serves one of these gestures. Watching agents work live is possible (the task
screen) but it is never the default path. When in doubt, remove what invites the user to stay.

- **Honey amber means "your turn".** The accent (`accent`, the color of honey) marks what waits
  for the human, and nothing else: a badge, a dot, a band, a group title. It is **not** a button
  color. Buttons that answer a decision are `Primary` (dark), so that a "Yes" on a database
  command does not invite a reflex click.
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
| Review by the human | relecture | review |
| Saved point to go back to | point de reprise | checkpoint |
| Conditions a task must meet | critères de réussite | success criteria |
| One run of an orchestration | exécution | run |
| Folder of a project | dossier du projet | project folder |
| Failed / interrupted / quota-paused tasks | à reprendre | to resume |
| Waiting for a free harness slot | en attente d'une place | waiting for a slot |
| Child task in another project (SPEC §8) | chantier | workstream |
| The task that owns workstreams | tâche mère | parent task |

## Navigation

Four header entries, with their label at every width (icon + text):

| Entry | Route | Content |
|---|---|---|
| **Accueil / Home** (default) | `Home` | The dashboard: "your turn" group first, then every active task on one line. |
| **Tâches / Tasks** | `Tasks` | All tasks (to do, active, done, closed). List or kanban toggle; the task screen opens from a row. |
| **Discussion / Chat** | `Chats` | Free chats, grouped by project. |
| **Configuration** | `Config` | Projects, agents, orchestrations, this machine (sub-navigation on the left). |

Shortcuts Ctrl+1 … Ctrl+4 follow this order. The decision series ("À ton tour") and the review
are reached from Home; they are not header entries.

## Dashboard (Home)

- One line per active task: name + project · step `3/7 · implementation` · state (color **and**
  icon shape) · reason when blocked (`permission · 2 min`, `tests en échec`) · since when ·
  `silencieux depuis 7 min` when an agent went quiet.
- Groups in this order: **À toi** · **Avancent seules** · **En attente d'une place** ·
  **À reprendre** · **Terminées aujourd'hui** (folded). Empty groups are hidden.
- A summary line on top: "Depuis 9 h 10 : 2 terminées · 1 en échec · 3 t'attendent".
- The "À toi" group starts the decision series (button + keyboard). When nothing waits: "Rien ne
  t'attend" and what runs.
- Readable on a second screen: no hover needed to understand a line.
- **Workstreams** (chantiers, SPEC §8): only the parent task has a line. It shows its own project
  and a compact strip of workstreams: `2 chantiers : API avance · Site web à toi`, each with its
  state icon. The line takes the state of its most urgent part (your turn → problem → runs →
  waiting → done) and sits in that group. A child task never has its own Home line.

## Workstreams on the task screen

- Under the task title: a **Chantiers** strip. First pill = the parent task's own run (its
  project), then one pill per workstream: project name + state icon + short state
  (`à toi`, `étape 3/6`, `terminé`). The pill that needs you is amber; nothing else is.
- Clicking a pill shows that workstream's steps and agents in the same screen (the parent stays
  selected in the list). A link icon opens the child task itself.
- The decision band ("Ta décision") collects decisions of the parent **and** its workstreams.
  Each says where it comes from in small text: `Site web · agent dev`.
- A workstream waiting for launch approval is a decision: **Lancer** (Primary, opens the
  prefilled launch dialog) and **Refuser** (with an optional reason).
- "Ajouter un chantier" (icon button `git-branch-plus`, tooltip) on the strip lets the human
  create one: project, title, description, success criteria.
- A child task's own screen shows a "fait partie de <tâche mère>" link at the top.

## Task description

- The description is Markdown. A **Description** tab comes first on the task screen. It opens
  on **Preview** (rendered Markdown, inline images, readable width ~760 px, one scroll).
  A not-started task shows the same panel inside its sheet.
- The default tab stays **Activity** for a running task, because that is what you watch. A task
  with no execution has no tabs: its sheet embeds the description.
- Toolbar: two icon buttons, `pencil` (Write) and `eye` (Preview). In Write mode they are
  followed by a hint, an unsaved dot with its label, then `undo` (discard the changes) and
  `save` (Ctrl+S), which is disabled while nothing has changed.
- Empty: a short invitation and a "Write the description" button.
- Write mode is a Markdown editor with syntax highlighting. **Ctrl+V of an image** or a drop of
  png/jpg/gif/webp files inserts `![capture N](attachments/capture-N.png)` on its own line at
  the cursor. The upload runs in the background and shows "Uploading…" under the editor. A
  taken name retries with the next N. On failure the line is removed and an error stays until
  dismissed. Text paste is unchanged.
- No autosave. Agents read the description when a step launches, so half-typed text must not
  leak into a run. Each task keeps an in-memory draft instead. Switching tabs or tasks keeps it,
  and the tab shows an unsaved dot (aria "Description, unsaved changes").
- Images strip: "Images · N" thumbnails. An image that the text does not use shows `unlink` and
  "unlinked". A click enlarges the image, or inserts its link in Write mode. A `trash` overlay
  asks for confirmation before deleting.
- A closed task is read-only: Preview only, no delete.
- New task dialog: a pasted image inserts its link right away and is held in memory ("Images to
  upload · N", removable). The images upload after the task is created. A failure is reported
  and the task is kept, with the broken link removed.

## Screens

| # | File | Screen | Purpose |
|---|------|--------|---------|
| 1 | `Main.dc.html` | Pilotage d'une tâche / Task cockpit | Task list, step timeline, agent lanes, live log, checkpoints, artifacts |
| 2 | `Decisions.dc.html` | À toi de jouer / Your turn | All pending human decisions (questions, approvals, permissions) |
| 3 | `Relecture.dc.html` | Relecture humaine / Human review | Diff + artifacts review, approve or reject with comments |
| 4 | `Kanban.dc.html` | Kanban | Tasks by computed column |
| 5 | `NouvelleTache.dc.html` | Nouvelle tâche / New task | Create a task, choose an orchestration |
| 6 | `Chat.dc.html` | Chat libre / Free chat | Chat with an agent outside an orchestration |
| 7 | `Orchestrations.dc.html` | Orchestrations | Browse and inspect orchestrations |
| 8 | `Projet.dc.html` | Réglages du projet / Project settings | Repos, harnesses, limits, permissions |
| — | `Header.dc.html` | Shared header | Logo, project switcher, sections, live counters, "New task" |

The mockups predate the Identity, Navigation and Dashboard sections above. Where they disagree,
this file wins (the Home dashboard has no mockup; the nav has four entries, not seven).

## Color tokens

| Token | Value | Use |
|-------|-------|-----|
| `bg` | `#F6F5F1` | App background, side columns, lane tracks |
| `surface` | `#FFFFFF` | Main column, cards, inputs |
| `surface-soft` | `#FCFBF8` | Tab bars, form footers, pill buttons |
| `surface-muted` | `#F1EFE9` | Neutral chips |
| `text` | `#1C1B19` | Body text, primary button background, selected border |
| `text-strong-muted` | `#3D3A34` | Chip text, icons |
| `text-muted` | `#5F5C55` | Secondary text |
| `text-subtle` | `#6A665E` | Meta lines, group titles |
| `placeholder` | `#76726A` | Input placeholders, timestamps |
| `border` | `#E4E1D9` | Card and column borders, dividers |
| `border-strong` | `#D6D2C8` | Buttons, inputs, pending steps |
| `accent` | `#E9A422` | Human gates, "your turn" items (user can pick `#3E7BFA` or `#2F7D4F`) |
| `accent-soft` | accent + `33` alpha | "Next decision" callout |
| `link` / `link-hover` | `#7A4B00` / `#4F3000` | Links, HoneyPot MCP tool lines |
| `running` | `#3E7BFA` | Running step border/icon; bg `#EEF4FF` |
| `write` | `#2F5FC4` | "Writes" log lines and agent status |
| `success` | `#2F7D4F` | Done steps, "running fine" dot; chip bg `#E3F1E8`, chip text `#1F5A37` |
| `danger` | `#9A2C20` | Destructive buttons (border `#E0B4AE`), errors; bg `#FBECEA` |
| `read` | `#C9CDD5` | "Reads" blocks in agent lanes |

## Typography

- **Sans:** IBM Plex Sans 400/500/600/700. Body 14px, line-height 1.5.
- **Mono:** IBM Plex Mono 400/500. Code-like names (13px), log (12.5px), quotas (12px).
- Sizes: page title 26px/600 (letter-spacing −0.02em); section title 18/16/15px/600;
  body 14px; secondary 13px; meta 12px; group heading 12px/600 uppercase, letter-spacing 0.06em.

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
- **Cockpit actions.** Only the likely next action keeps its label (Answer, Resume, Open the
  review, Relaunch); pause, edit, IDE, terminal, cancel step, cancel execution and close are
  icon buttons. Agent rows open their chat with a chat icon; checkpoints rewind with an icon.
- **Agent lanes.** Name (mono) + harness, then a 22px track of colored blocks:
  reads `read`, writes `running`, commands `text`, HoneyPot tool `accent`, idle `bg`.
- **Log.** Mono 12.5px rows: time (`placeholder`), kind (colored), text.
  Kinds: read `text-subtle`, write `write`, command `text`, mcp `link`, you `success`.
- **Tabs.** 13px, 2px `text` bottom border on the selected tab, selected text 600.
- **Header.** Logo, project switcher (chevron-down icon, ellipsis, full name in the tooltip),
  nav (the four entries of Navigation, Lucide icon + label at every width), counters, "New task".
  The counters read `2 actifs · 2 en attente` (never `+2`); from 1900px they are inline with the
  harness quotas. The service chip shows only when the service has a problem. The counters chip tooltip lists the details and says whether they cover
  "All projects" (they are machine-wide). The "Your turn" badge (`accent`) counts the decisions
  the inbox lists for the current project filter. The service chip reads "Service OK" and its
  tooltip gives the state, the root folder and the app version.
- **Message bar.** "To <agent>" label + input + primary "Send": talk to an agent without stopping it.

## Focus and keyboard

- **Focus ring.** Every interactive element shows a ring when focused from the keyboard
  (`focus_visible`): 2px white gap then 2px `text` (`theme::focus_ring`). Mouse focus shows
  nothing. `Btn`, icon buttons, tabs, choices, nav items and menu rows already have it, with a
  tab stop. A custom clickable div goes through `components::focusable(div().id(..))`. A
  disabled element sets `.tab_stop(false)`. Tab / Shift+Tab move between them (gpui-kit root);
  Enter and Space fire `on_click`.
- **App shortcuts** (`app::bind_keys`, context `HoneyPot`): Ctrl+N new task, Ctrl+1 … Ctrl+4
  the nav entries in order, Esc closes the open dialog (`Shell::close_top_dialog`). On macOS
  the `primary!` macro turns Ctrl into Cmd.
- **Screen shortcuts.** A screen that wants its own keys (A/R to approve or reject, J/K to move):
  1. declare `actions!(inbox, [Approve, Reject, Next, Previous])` in the screen module and a
     `pub fn key_bindings() -> Vec<KeyBinding>` with a context such as `"Inbox && !Input"`
     (`!Input` keeps letters for text fields);
  2. add `cx.bind_keys(screens::inbox::key_bindings())` in `app::bind_keys`;
  3. give the screen root `.key_context("Inbox").track_focus(&focus)` and
     `.on_action(cx.listener(..))` handlers;
  4. in render, call `shell.claim_focus(&focus, window, cx)` so the screen gets the keys when
     nothing else is focused;
  5. a dialog owned by the screen adds one line in `Shell::close_top_dialog` so Esc closes it.
  Show each shortcut in the tooltip of its button (`ui.header.shortcut` style).

## Icons

- **Library.** [Lucide](https://lucide.dev) through `gpui_kit::assets` (gpui-kit-assets). The app
  embeds only the icons it uses: add a variant to `AppIcon` in `components/icons.rs`, which
  feeds `icon_assets!` and `AppAssets`. No other icon set, no copied SVG files, and never a
  unicode glyph (`✓ × ▸ •`) as an icon. Status dots and bullets are drawn as divs.
- **Sizes.** 16px inline and in buttons, 14px in small headings, chips and dense rows, 28px in
  empty states and round badges (decision kinds, step kinds).
- **Icon button.** Ghost square of 28px, radius 8px, `text-subtle` icon; hover `surface-muted`
  and `text`, or `danger-bg` and `danger` for a destructive one; disabled `border-strong`.
  Every icon button has a tooltip and an accessible name, both from the i18n catalogs.
- **Icon or text.** A view keeps text on its main action (an icon may lead the label: Send,
  Approve, Launch). Secondary and repeated row actions are icon buttons on the right of their
  row. Destructive actions keep their confirmation dialog.
- **Leading icons.** Only where they help scanning: decision and step kinds, tool chips, file
  rows, section headings of side panels, criteria states. Not on every label.

## States → colors

Five families, the same everywhere (task list, dashboard, kanban, steps, chips). Each state also
has its own icon shape, so color is never the only signal.

| Family | States | Color |
|-------|-------|-------|
| Runs | running (task and step) | `running` (blue) |
| Your turn | answer, review, permission | `accent` (amber) |
| Done | succeeded | `success` (green) |
| Waiting | to do, waiting for a slot, paused (human or quota) | `text-subtle` (gray) |
| Problem | failed, interrupted | `danger` (red) |

A task that waits for a harness slot is **not** running: gray, "en attente d'une place".

## Language

The mockups are in French. The app ships in **French and English**: every visible string
comes from the i18n catalog (`honeypot-i18n`), never hard-coded. Keep labels short; check
that the English and French versions both fit.
