# HoneyPot — Design system

Source of truth: the design canvas "HoneyPot — Écrans"
(https://claude.ai/artifact/1SoVLzSfH1ZhQSpuMi4jgq). A verbatim copy lives in
[`docs/design/`](docs/design/) (`*.dc.html` files, one per screen). Open them to see the
exact layout; this file extracts the rules so the desktop app (GPUI) stays consistent.

Do not edit the files in `docs/design/`: they are reference copies. Change the canvas, then
copy the new version.

## Principles

- **Calm and dense.** A warm off-white background, white work surfaces, thin borders.
  No shadows except on floating menus. Color carries meaning (state), never decoration.
- **The human is the bottleneck.** What waits for the user ("À toi de jouer") is the only
  thing painted with the accent color.
- **Names from the YAML are code.** Project names, step ids, agent names, branches,
  file names and quotas use the monospace font.
- **Every screen works at narrow widths.** Side columns wrap under the main column.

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
  border. Accent (`BtnKind::Accent`): `accent` background, `text` 600 label; only for the answer
  that unblocks an agent (Approve on a gate, Allow on a permission). Small: 4px 10px, 12px,
  radius 8px. The accent is never the generic "primary" color.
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
  nav (Lucide icon + label), counters, service chip, "New task". Three tiers on the window
  width (`HeaderSize` in `app.rs`): below 1560px the nav is icon-only with a tooltip
  (label, shortcut) and the counters fold into one chip (`2 running +2`); from 1560px the labels
  come back and the chip reads `2 running · 2 queued`; from 1900px the counters are inline with
  the harness quotas. The counters chip tooltip lists the details and says whether they cover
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
- **App shortcuts** (`app::bind_keys`, context `HoneyPot`): Ctrl+N new task, Ctrl+1 … Ctrl+7
  the nav sections in order, Esc closes the open dialog (`Shell::close_top_dialog`). On macOS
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

| State | Color |
|-------|-------|
| Queued / to do | ring `text-subtle` |
| Running | `running` (steps), `success` dot (task) |
| Waiting for the human (answer, review, permission) | `accent` |
| Succeeded | `success` |
| Failed / cancelled | `danger` |
| Paused (quota) / interrupted | `text-subtle` |

## Language

The mockups are in French. The app ships in **French and English**: every visible string
comes from the i18n catalog (`honeypot-i18n`), never hard-coded. Keep labels short; check
that the English and French versions both fit.
