# honeypot-desktop

Desktop UI for HoneyPot, built with GPUI. It is a thin layer: it shows what the service says and sends
the user's answers. No business logic lives here.

This crate is its own Cargo workspace (excluded from `src/Cargo.toml`). Build it from this folder:

```sh
cargo run              # against the local service (`honeypot serve`)
cargo run -- --mock    # demo data, no service
cargo clippy --all-targets -- -D warnings
cargo test
```

## Pins

`gpui-kit =0.12.0`, `gpui-pre =0.3.15`, `tray-icon =0.27.0` (exact crates.io versions, never mixed with a
GPUI Git revision). Path dependencies on `honeypot-core`, `honeypot-i18n` and `honeypot-store`. The HTTP
stack uses the same versions as the CLI and the service: `reqwest =0.13.5`, `tokio =1.54.1`,
`tokio-tungstenite =0.28.0`. Dev-dependencies on `honeypot-service`, `honeypot-engine` and
`honeypot-harness` for the in-process service test (fake harness only).

## Run flags

Without `--mock`, the app talks to the local service and finds it like the `honeypot` CLI does: port from
`HONEYPOT_PORT` (default 7420), token from the `api-token` file of the data folder (`HONEYPOT_DATA_DIR`,
else the user data folder).

| Flag | Meaning |
| --- | --- |
| `--mock` | Use the in-memory `MockClient` (demo data, no service). |
| `--url <url>` | Only connect to this service (e.g. `http://127.0.0.1:7421`, the mouth of an SSH tunnel to another machine). The app never starts, restarts or stops it, and comes back by itself after a cut. For a local service on another port that the app starts, use `HONEYPOT_PORT`. |
| `--token <token>` | Bearer token, overrides the token file. With `--url` to another machine: the `api-token` file of its data folder. |
| `--lang fr\|en` | Initial language (otherwise `honeypot_i18n::init_from_env()`). |
| `--screen <name>` | Start on `board`, `thread`, `cockpit` (technical details), `new-task`, `review`, `chats`, `orchestrations`, `agents`, `settings`, `global-settings`, `appearance`, `concierge-settings`. |
| `--task <id> [--execution <id>]` | Open this task at start, and one of its older executions. |
| `--theme system\|light\|dark` | The look for this run, instead of the one this machine remembers (`--mock`: light). |
| `--window <W>x<H>` | Initial window size (default 1360x860). |
| `--quiet` | For checks: no tray icon, no toast, opens no other program, closing the window quits. Set by `scripts/drive-hidden.ps1`, which runs the app on an invisible desktop. |

### Demo screens (`--mock`)

`--screen` also takes a screen in a given state, to review or capture it:

- Thread: `thread-simple`, `thread-done`, `thread-agent`, `thread-agents-inbox`, `thread-description`,
  `thread-document`, `thread-report`, `thread-item`, `thread-tabs`, `thread-panes`,
  `thread-folded`, `thread-files`, `thread-files-search`, `thread-file`, `thread-file-whole`,
  `thread-file-markdown`, `thread-file-edit`, `thread-file-conflict`, `thread-file-leave`,
  `thread-git`, `thread-git-commit`, `thread-git-push`, `thread-git-conflict`.
- Tasks: `home-empty`, `task-waiting`, `task-failed-fix`, `task-not-started`, `task-not-started-options`,
  `task-activity`, `task-log-filtered`, `task-description`, `task-description-edit`,
  `task-description-empty`.
- Appearance: `appearance-themes` (two imported themes and a broken file).
- Dialogs and menus: `dialog-delete-task`, `dialog-new-task-paste`, `dialog-launch`, `menu-launcher`,
  `menu-project`, `tooltips`.

The other names (start-up, concierge, configuration, other dialogs) are listed in the module doc of
`src/main.rs` and in `src/demo.rs`.

## Screens

The header switches between two views of the tasks, with the settings and "New task" on the right. A
project is a label and a filter. See `DESIGN.md` at the repository root.

- **Board** (default): one list of all tasks, what waits for you first as cards you can answer on the spot.
- **Thread**: the task list, the agents of the open task (tree or inbox), and its conversation or
  description and documents. An agent's work opens in place of the conversation, with a way back.
- **New task**: one box; create for later, or create and launch.
- **Prepare**: the page of a task never launched, shown in the Thread.
- **Delete the task**: a dialog that shows what would be lost.
- **Technical details** (cockpit): steps, agents, log, diff, checkpoints of a run; opened from the Thread.
- **Configuration**: projects, agents, orchestrations, chats, this machine, appearance, concierge.

## Architecture

Four crates, from the data to the drawing. The first two know nothing of GPUI: they build and test
with the main workspace (`src/`).

- `honeypot-client`: `ServiceClient` trait and DTOs, one module per domain.
  - `http`: `HttpClient` (REST, Bearer, blocking calls on its own tokio runtime) and
    `ServiceAddress` discovery. The token file is read again after a 401.
  - `api`: service JSON to DTOs (pure, unit-tested). `facts`: small facts read from the DTOs.
  - `ws`: the `/api/v1/events` WebSocket, reconnecting with exponential backoff (0.5 s to 10 s). It
    sends `Connected` / `Disconnected` (connection banner) and `Changed`.
  - `cache`: `CachedClient`, so the UI thread never waits on the network. Reads answer from a
    snapshot (or `Loading`), worker threads fetch, events and writes invalidate it, `Changed` tells
    the screens to read again.
  - `mock`: demo data, live log thread.
- `honeypot-view`: what the screens show, worked out without drawing.
  - `board`: the Board and the task list (groups, one sentence per task, progress).
  - `thread`: the Thread (agent groups, conversation blocks, document points).
  - `viewmodel`: other logic (task states, log rows, diff, ages).
  - `palette`, `style`: the colors and the icons, as names.
  - `theme`: the light and the dark theme. `theme_file`: a theme as a YAML file. `theme_library`:
    the imported ones, in `themes/` of the data folder.
  - `tests/service.rs`: the client against the real service, with the fake harness.
- `honeypot-ui`: the visual toolbox. `components`: shared widgets. `theme`: colors and spacing
  (DESIGN.md token names). `i18n`: `tr`/`trf`/`trn`; the `ui.*` keys live in
  `honeypot-i18n/locales/{en,fr}.yml`. `fonts` + `assets/fonts/`: Funnel Display and Sans, IBM Plex Sans and Mono, embedded
  (SIL OFL, see `OFL.txt` and `OFL-Funnel.txt`).
- `honeypot-desktop`: the app.
  - `store`: what the shell reads (projects, tasks, the board, pending decisions) and the error and
    connection banners.
  - `app`: `Shell` (header, routing, project filter, dialogs, event pump, `call` to run a write off
    the UI thread, `reload_live`).
  - `screens/`: one module per screen or dialog.
    - Tasks: `board`, `thread`, `new_task`, `prepare`, `cockpit`, `review`.
    - Shared by the tasks: `pickers` (who does the work, projects), `description`, `conversation`,
      `lifecycle` (run actions, confirmations), `launch`, `close_task`, `delete_task`, and the
      decision cards in `decisions`.
    - Configuration: `config` (sub-navigation), `settings`, `agents`, `orchestrations`, `chats`,
      `global_settings`, `concierge`.
    - `onboarding`: first launch and connection screens.
  - `demo`: the `--screen` demo states.

## Remaining

Gaps of the service API v1. The screens degrade: the action shows a "not available with this version
of the service" banner, or the panel stays empty.

- A launch "when the quota comes back" does not exist: only a launch at a given time (`2026-12-02
  09:00`, local time) is planned by the service.
- Lanes exist only while the execution runs in the service process (its agents are not journaled).
- No repo rules in the project page.
- Streaming `delta` frames are not shown.
