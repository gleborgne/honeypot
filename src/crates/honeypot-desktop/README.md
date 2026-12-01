# honeypot-desktop

Desktop UI for HoneyPot, built with GPUI. It is a thin layer: it shows what the service says and sends
the human's answers. No business logic lives here.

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
| `--url <url>` | Service URL, overrides the discovery (e.g. `http://127.0.0.1:7420`). |
| `--token <token>` | Bearer token, overrides the token file. |
| `--lang fr\|en` | Initial language (otherwise `honeypot_i18n::init_from_env()`). |
| `--screen <name>` | Start on `cockpit`, `inbox`, `kanban`, `new-task`, `orchestrations`, `chats`, `settings`. |

## Architecture

- `client/`: `ServiceClient` trait and DTOs.
  - `http.rs`: `HttpClient` (REST, Bearer, blocking calls on its own tokio runtime) and
    `ServiceAddress` discovery. The token file is read again after a 401.
  - `api.rs`: service JSON to DTOs (pure, unit-tested).
  - `ws.rs`: the `/api/v1/events` WebSocket, reconnecting with exponential backoff (0.5 s to 10 s). It
    sends `Connected` / `Disconnected` (connection banner) and `Changed`.
  - `cache.rs`: `CachedClient`, so the UI thread never waits on the network. Reads answer from a
    snapshot (or `Loading`), worker threads fetch, events and writes invalidate it, `Changed` tells
    the screens to read again.
  - `mock.rs`: demo data, live log thread.
- `store.rs`: projects, counters, tasks and inbox of the shell, plus the error and connection banners.
- `app.rs`: `Shell` (header, routing, project filter, launch overlay, event pump, `call` to run a
  write off the UI thread, `reload_live`).
- `screens/`: one module per screen (cockpit, inbox, kanban, new_task, review, orchestrations, settings, chats, launch).
- `components.rs`: shared widgets. `theme.rs`: colors and spacing (DESIGN.md token names).
- `viewmodel.rs`: pure, tested logic (kanban columns, drop rules, log rows, diff, ages).
- `i18n.rs`: `tr`/`trf`/`trn`; the `ui.*` keys live in `honeypot-i18n/locales/{en,fr}.yml`.
- `fonts.rs` + `assets/fonts/`: IBM Plex Sans and Mono, embedded with `include_bytes!` (SIL OFL, see `OFL.txt`).

## Remaining

Gaps of the service API v1. The screens degrade: the action shows a "not available with this version
of the service" banner, or the panel stays empty.

- Chats: no harness or model choice (the root folder's `chat` agent, else Claude), no stop button,
  no image thumbnails (a count per message), no "files changed by the chat".
- A launch "when the quota comes back" does not exist: only a launch at a given time (`2026-12-02
  09:00`, local time) is planned by the service.
- Lanes exist only while the execution runs in the service process (its agents are not journaled).
- No raw YAML of an orchestration (the file at `path` is read when local, else pretty JSON); no repo
  `setup`, rules or notification settings.
- A project is added from the project menu of the header (projects of the root folder not added
  yet); removing one is not in the UI.
- Task proposals and streaming `delta` frames are not shown. The kanban fetches each latest execution
  (ended ones are kept in memory).

Also: new task attachments are not implemented; Orchestrations and Settings are read-only.
