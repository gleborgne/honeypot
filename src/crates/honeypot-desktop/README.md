# honeypot-desktop

Desktop UI for HoneyPot, built with GPUI. It is a thin layer: it shows what the service says and sends
the human's answers. No business logic lives here.

This crate is its own Cargo workspace (excluded from `src/Cargo.toml`). Build it from this folder:

```sh
cargo run -- --mock
cargo clippy --all-targets -- -D warnings
cargo test
```

## Pins

`gpui-kit =0.12.0`, `gpui-pre =0.3.15`, `tray-icon =0.27.0` (exact crates.io versions, never mixed with a
GPUI Git revision). Path dependencies on `honeypot-core` and `honeypot-i18n`.

## Run flags

| Flag | Meaning |
| --- | --- |
| `--mock` | Use the in-memory `MockClient` (default when no `--url`). |
| `--url <url>` | Use the `HttpClient` (stub for now), e.g. `http://127.0.0.1:7420`. |
| `--token <token>` | Bearer token for the HTTP client. |
| `--lang fr\|en` | Initial language (otherwise `honeypot_i18n::init_from_env()`). |
| `--screen <name>` | Start on `cockpit`, `inbox`, `kanban`, `new-task`, `orchestrations`, `chats`, `settings`. |

## Architecture

- `client/`: `ServiceClient` trait and DTOs; `mock.rs` (demo data, live log thread); `http.rs` (stub).
- `store.rs`: plain cache of projects, counters, tasks and inbox.
- `app.rs`: `Shell` (header, routing, project filter, launch overlay, event pump, tray polling).
- `screens/`: one module per screen (cockpit, inbox, kanban, new_task, review, orchestrations, settings, chats, launch).
- `components.rs`: shared widgets. `theme.rs`: colors and spacing (DESIGN.md token names).
- `viewmodel.rs`: pure, tested logic (kanban columns, drop rules, log rows, diff, ages).
- `i18n.rs`: `tr`/`trf`/`trn`; the `ui.*` keys live in `honeypot-i18n/locales/{en,fr}.yml`.
- `fonts.rs` + `assets/fonts/`: IBM Plex Sans and Mono, embedded with `include_bytes!` (SIL OFL, see `OFL.txt`).

## Remaining

- `HttpClient` is a stub: endpoint mapping, Bearer auth, DTO deserialization, WebSocket with reconnect,
  HTTP crate choice. Calls are blocking on the UI thread today (fine for the mock); the HTTP client
  needs a background thread and cache.
- New task attachments are not implemented.
- Orchestrations and Settings are read-only (only the language is editable).
