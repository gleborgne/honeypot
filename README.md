# HoneyPot

Orchestrator of coding LLM agents. You supervise **tasks** on a kanban board;
YAML **orchestrations** (spec → validation → dev → review → PR) drive the agents
(Claude Code, Codex...) through their official CLIs and the user's own subscriptions.

> Status: technical foundation. Nothing is usable day to day yet.

## Code layout

All Rust code lives in [`src/`](src) (a Cargo workspace):

| Crate | Role |
|---|---|
| `honeypot-core` | Domain types: identifiers, statuses, events. UI-independent. |
| `honeypot-i18n` | Shared translation catalogue (English + French) and locale handling. |
| `honeypot-store` | Append-only JSONL journals (`fsync`), data folder layout. |
| `honeypot-config` | YAML of agents / orchestrations / projects, `validate`, JSON schemas. |
| `honeypot-harness` | Common harness contract (ACP-inspired) + fake test harness. |
| `honeypot-engine` | Orchestration engine and scheduler (milestone 2, empty for now). |
| `honeypot-service` | Central service: local HTTP API authenticated by token. |
| `honeypot-cli` | The `honeypot` command (`validate`, `schema`, `paths`). |

Other folders in `src/`:
- `schemas/`: JSON schemas of the YAML files (generated, do not edit by hand);
- `examples/root/`: a valid example root folder.

## Getting started

Prerequisite: stable Rust (installed through [rustup](https://rustup.rs)).

```sh
cd src
cargo test --workspace
cargo run -p honeypot-cli -- validate --root examples/root
cargo run -p honeypot-service            # API on http://127.0.0.1:7420
```

The API token is created on first launch in the data folder
(`%LOCALAPPDATA%\HoneyPot\api-token` on Windows). Useful variables:
`HONEYPOT_DATA_DIR`, `HONEYPOT_PORT`, `HONEYPOT_ROOT`, `HONEYPOT_LANG`, `RUST_LOG`.

## Languages

Code, comments and logs are in English. The application is multilingual (English and French):
everything a user reads comes from the catalogue in `honeypot-i18n`. The language is chosen with
`--lang en|fr`, then `HONEYPOT_LANG`, then the system locale (default: English).

## YAML autocompletion

Add at the top of a YAML file (VS Code "YAML" extension by Red Hat):

```yaml
# yaml-language-server: $schema=<path>/src/schemas/orchestration.schema.json
```

## License

Your choice of [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE).
