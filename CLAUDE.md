# HoneyPot — agent guide

HoneyPot is a local desktop app that runs coding-agent orchestrations (Claude Code, Codex…)
on a user's projects: tasks, multi-step YAML orchestrations, human gates, checkpoints.

- Product spec: [`docs/SPEC.md`](docs/SPEC.md). Section numbers (§3, §7…) in code
  comments refer to it.
- Design system and screens: [`DESIGN.md`](DESIGN.md), mockups in [`docs/design/`](docs/design/).

## Layout

The Rust code lives in `src/` (Cargo workspace). Run every Cargo command from `src/`.

| Crate | Role |
|-------|------|
| `honeypot-core` | Domain types: ids, statuses, events, harness kinds. No I/O. |
| `honeypot-config` | YAML root folder loading, validation, JSON schemas. |
| `honeypot-store` | Data folder layout, append-only JSONL event journals. |
| `honeypot-trace` | Performance traces of a debug build: bounded files of their own, never in the journals. No text of the person in them. |
| `honeypot-git` | Git plumbing through the git CLI: checkpoints, worktrees, branches. |
| `honeypot-process` | Supervised child processes: no orphan process. |
| `honeypot-harness` | Harness contract (ACP-inspired) + fake harness for tests. |
| `honeypot-mcp` | The internal MCP server given to every agent HoneyPot launches. |
| `honeypot-scheduler` | Which agent may start now: slots, quotas, limits. |
| `honeypot-permissions` | What an agent may do: rules, command parsing. |
| `honeypot-workspace` | Where a run works: worktrees, checkpoints, release, git host. |
| `honeypot-engine` | Orchestration engine: runs the steps and the agents. |
| `honeypot-i18n` | FR + EN string catalogs. |
| `honeypot-service` | Local service: HTTP API on 127.0.0.1 with a Bearer token. |
| `honeypot-api` | What the service answers and its clients read, written once. |
| `honeypot-gate` | What the service asks of the door of the phones, as traits: the service never depends on what the screens show. |
| `honeypot-mobile` | The door of the phones: their own listeners, a closed list of routes, pairing. A client of the local API. |
| `honeypot-cli` | `honeypot` command line (validate, schema, paths…). |
| `honeypot-download` | Big files from the network: resumed after a cut, checked by their SHA-256. |
| `honeypot-update` | A new version of the app: which release to offer, its download, its installation once the app is closed. |
| `honeypot-client` | What the app knows of the service: DTOs, HTTP client, cache; the mock data behind its `mock` feature. |
| `honeypot-view` | What the screens show, worked out without drawing (no GPUI). |
| `honeypot-ui` | Visual toolbox: theme, icons, buttons, fonts (GPUI). |
| `honeypot-mermaid` | Mermaid diagram source to PNG (no GPUI). |
| `honeypot-syntax` | Which words of a source file are keywords, strings, comments… (no GPUI). |
| `honeypot-terminal` | A shell behind a terminal: its text, colours and keys (no GPUI). |
| `honeypot-dictation` | Dictation without the app: the speech models, what the listener is asked and says, where the words go in a text (no GPUI). |
| `honeypot-listener` | The program next to the app that opens the microphone, runs the speech model and downloads models (sherpa-onnx, no GPUI). |
| `honeypot-desktop` | The app and its screens (GPUI). |

`honeypot-ui`, `honeypot-mermaid`, `honeypot-syntax`, `honeypot-terminal`, `honeypot-listener` and `honeypot-desktop` are used by the app only and take long to build:
they are not **default members** of the workspace. A plain `cargo build`, `clippy` or `test` leaves them out; name
them (`-p honeypot-desktop`) or add `--workspace`.

The page of the phones is `src/mobile-web/` (TypeScript, React, Vite): `npm ci`, `npm run build`, `npm test`.
Its types in `src/api/types/` are written by `cargo test -p honeypot-mobile`; its texts are the `mobile.*` keys
of the catalogs. Routes and rules: [`docs/MOBILE-BUILD.md`](docs/MOBILE-BUILD.md).

Examples of a root folder: `src/examples/root/`. Generated JSON schemas: `src/schemas/`.

## Check your work

```sh
cargo fmt --all
cargo clippy --all-targets   # zero warnings (CI uses -D warnings)
cargo test
```

Add `--workspace` to the last two when the app, `honeypot-client` or `honeypot-view` changed. Tests must not rely on
the order of the keys of a JSON text: GPUI asks `serde_json` to keep the order of insertion, so it changes with what is built.

If you change the types in `honeypot-config/src/model.rs`, regenerate the schemas:
`cargo run -p honeypot-cli -- schema --out schemas` (a test fails otherwise).

## Run the app without disturbing the person

An agent never opens the app on the person's screen: a window that takes the focus stops their work. Run it
with `scripts/drive-hidden.ps1` (Windows), which puts it on an invisible desktop, clicks, types and takes
pictures there. The steps (`click:`, `set:`, `wait:`, `shot:`…) are listed at the top of `scripts/drive.ps1`.

```powershell
scripts\drive-hidden.ps1 -Exe src\target\debug\honeypot-desktop.exe -Shot C:\tmp\check.png `
  -AppArgs '--mock','--lang','fr','--screen','thread-git' -Steps 'size:1440x1000','sleep:1','shot:git'
```

- Open the app in view only when the person asks to see it.
- What the app opens outside its window (tray icon, toast, editor, browser, folder) goes through
  `quiet.rs` / `opener.rs`, so that `--quiet` holds it back. Never call `cx.open_url` or `cx.open_with_system`.
- The clipboard is shared with the person: do not press a "copy" button in a check.

## Language rules

- Code, identifiers, comments, docs comments, commit messages: **English**.
- User-visible text (CLI output, diagnostics, UI): **French and English**, through
  `honeypot-i18n`. Never hard-code a visible string. Add every key to both catalogs.
- YAML keys of the root folder follow the spec as written.

## Fast builds, readable files

- One subject per file, **800 lines at most** (`honeypot-core/tests/file_size.rs` fails otherwise).
  Split by subject and name the file after it; never `utils`, `helpers` or `part2`.
- Put code in the lowest crate that can hold it. What needs no drawing goes to `honeypot-view`,
  what needs no running agent stays out of `honeypot-engine`.
- Integration tests of the engine and the service are one program: a new file is a `mod` in
  `tests/it/main.rs`, never a new file directly under `tests/`.
- Debug builds read the catalogs of `honeypot-i18n/locales/` from the sources at start: a text
  change needs a restart, not a build. Release builds embed them.

## Architecture rules

- Task status is for display and organization. Never gate user actions on a task being open,
  finished or closed, in the UI or in the service. Reopen a closed task automatically when
  work starts or is scheduled successfully. Keep edits possible without moving the task.
  Check actual prerequisites such as dependencies, available files and live processes.

- A type that travels as it is between the service and its clients goes in `honeypot-api`. A client keeps its own type
  only when it reads a part of an answer, or in another shape.
- `honeypot-service` never depends on `honeypot-client`, `honeypot-view` or `honeypot-mobile` (its tests may): each
  change of a screen would compile it again.
- `honeypot-core` depends on no other HoneyPot crate, no UI, no tokio.
- The UI (GPUI) is a thin layer over the core crates. No business logic in the UI.
- GPUI: use the crates.io `gpui-kit` / `gpui-pre` snapshots with **exact** versions (`=x.y.z`),
  never a Git revision of Zed at the same time. Upgrade on purpose, never by accident: snapshots
  rename APIs. Read the sources in `~/.cargo/registry` rather than writing GPUI code from memory.
- The desktop app owns the tray icon; the service stays headless.
- Only a gesture of the person closes a dialog or changes the page under it. In `honeypot-desktop`, what runs off
  the UI thread and then touches the `Shell` goes through `app/answers.rs` (`ask`): a page it opens waits.
- Event journal: one event = one line in one file. Append only, never rewrite.
  Any change to an event's format bumps `SCHEMA_VERSION` and adds a conversion in `upgrade`.
- Live state goes in the data folder (`DataLayout`), **never** in the root folder
  (the root folder may sit under OneDrive).
- Test the engine with the fake harness (`honeypot_harness::fake`), never with a real LLM.
- Dependencies are declared once in `[workspace.dependencies]` of `src/Cargo.toml`;
  crates use `name.workspace = true`.
- Errors: `thiserror` in libraries, `anyhow` only in binaries.

## Working as a parallel agent

- Stay inside the crates and files your task names. Another agent may be editing the rest.
- Do not commit unless your task says so. Do not touch `docs/design/`.
- Finish with fmt, clippy and tests green, and report what you did not finish.
