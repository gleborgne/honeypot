# HoneyPot — agent guide

HoneyPot is a local desktop app that runs coding-agent orchestrations (Claude Code, Codex…)
on a user's projects: tasks, multi-step YAML orchestrations, human gates, checkpoints.

- Product spec: [`docs/SPEC.md`](docs/SPEC.md) (French). Section numbers (§3, §7…) in code
  comments refer to it.
- Design system and screens: [`DESIGN.md`](DESIGN.md), mockups in [`docs/design/`](docs/design/).

## Layout

The Rust code lives in `src/` (Cargo workspace). Run every Cargo command from `src/`.

| Crate | Role |
|-------|------|
| `honeypot-core` | Domain types: ids, statuses, events, harness kinds. No I/O. |
| `honeypot-config` | YAML root folder loading, validation, JSON schemas. |
| `honeypot-store` | Data folder layout, append-only JSONL event journals. |
| `honeypot-harness` | Harness contract (ACP-inspired) + fake harness for tests. |
| `honeypot-engine` | Orchestration engine and scheduler. |
| `honeypot-i18n` | FR + EN string catalogs. |
| `honeypot-service` | Local service: HTTP API on 127.0.0.1 with a Bearer token. |
| `honeypot-cli` | `honeypot` command line (validate, schema, paths…). |
| `honeypot-desktop` | GPUI desktop app — **own workspace**, excluded from `src/Cargo.toml`. |

Examples of a root folder: `src/examples/root/`. Generated JSON schemas: `src/schemas/`.

## Check your work

```sh
cargo fmt --all
cargo clippy --workspace --all-targets   # zero warnings (CI uses -D warnings)
cargo test --workspace
```

If you change the types in `honeypot-config/src/model.rs`, regenerate the schemas:
`cargo run -p honeypot-cli -- schema --out schemas` (a test fails otherwise).

## Language rules

- Code, identifiers, comments, docs comments, commit messages: **English**.
- User-visible text (CLI output, diagnostics, UI): **French and English**, through
  `honeypot-i18n`. Never hard-code a visible string. Add every key to both catalogs.
- YAML keys of the root folder follow the spec as written.

## Architecture rules

- `honeypot-core` depends on no other HoneyPot crate, no UI, no tokio.
- The UI (GPUI) is a thin layer over the core crates. No business logic in the UI.
- GPUI: use the crates.io `gpui-kit` / `gpui-pre` snapshots with **exact** versions (`=x.y.z`),
  never a Git revision of Zed at the same time. Upgrade on purpose, never by accident: snapshots
  rename APIs. Read the sources in `~/.cargo/registry` rather than writing GPUI code from memory.
- The desktop app owns the tray icon; the service stays headless.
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
