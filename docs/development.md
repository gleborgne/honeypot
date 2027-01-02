[Documentation](README.md) / Development

# Development

## Build from source

Install Git, then install stable Rust with [rustup](https://rustup.rs). For Linux, see the
[build dependencies](../scripts/linux-build-deps.txt).

The **desktop app** connects to a local **service** that runs agents in the background.

On Windows, double-click `start.cmd` at the top of the repository, or run it from a terminal. It
builds both and opens the app, which starts the service itself. Run `.\start.cmd --mock` for the demo.
This version has a blue bee and a "DEV" tag; the installed app has a yellow bee. Both use the same data.

For the demo alone, run `cargo run -p honeypot-desktop -- --mock` from [`src/`](../src).

## Run the service separately

Open two terminals at the repository root.

```sh
# 1. Build the CLI (from src/)
cd src
cargo build -p honeypot-cli

# 2. Create a starter configuration once, then start the service
./target/debug/honeypot init "$HOME/HoneyPot"
./target/debug/honeypot serve --root "$HOME/HoneyPot"     # Ctrl+C stops it
```

In the second terminal, start the app.

```sh
cd src
cargo run -p honeypot-desktop
```

The app finds the service on its own (port and token from the data folder). The service listens
on `http://127.0.0.1:7420`. Its API token is created on first launch in the data folder
(`%LOCALAPPDATA%\HoneyPot\api-token` on Windows).

## Code layout

All Rust code lives in [`src/`](../src), in one Cargo workspace. The crates that only the app uses are not
default members: a plain `cargo build` or `cargo test` leaves them out.

| Crate | Role |
|---|---|
| `honeypot-core` | Domain types: identifiers, statuses, events. UI-independent. |
| `honeypot-i18n` | Shared translation catalogue (English + French) and locale handling. |
| `honeypot-store` | Append-only JSONL journals (`fsync`), data folder layout. |
| `honeypot-trace` | Performance traces: their lines, their bounded files, their summary. |
| `honeypot-config` | YAML of agents / orchestrations / projects, `validate`, JSON schemas. |
| `honeypot-git` | Git plumbing: checkpoints, worktrees, branches (through the git CLI). |
| `honeypot-process` | Supervised child processes: no orphan process. |
| `honeypot-harness` | Harness contract (ACP-inspired), connectors (Claude Code, Codex, Antigravity, OpenCode, Pi, any ACP agent), fake harness. |
| `honeypot-mcp` | Internal MCP server given to every agent HoneyPot launches. |
| `honeypot-engine` | Runs workflows and agents. |
| `honeypot-scheduler`, `honeypot-permissions` | Agent slots, quotas and permission rules. |
| `honeypot-workspace` | Worktrees, checkpoints and Git hosting. |
| `honeypot-service` | Local service: HTTP and WebSocket API on 127.0.0.1, Bearer token. |
| `honeypot-api` | What the service answers and its clients read, written once. |
| `honeypot-gate` | What the service asks of the door of the phones, without knowing how it is made. |
| `honeypot-mobile` | The door of the phones: their own listeners, pairing, and the page of `src/mobile-web/`. |
| `honeypot-cli` | The `honeypot` command. |
| `honeypot-client`, `honeypot-view` | Service client, demo data and screen logic. |
| `honeypot-desktop`, `honeypot-ui` | GPUI desktop app and its components. |
| `honeypot-mermaid`, `honeypot-syntax`, `honeypot-terminal` | Diagrams, syntax highlighting and terminal support. |
| `honeypot-dictation`, `honeypot-listener` | Dictation: the speech models and the text, and the program that listens. |

The page of the phones is in [`src/mobile-web/`](../src/mobile-web/) (TypeScript, React). See
[how it is built](MOBILE-BUILD.md).

See also the [generated schemas](../src/schemas/) and [example configuration](../src/examples/root/).

## Measure a run

A debug build writes performance traces while the tasks run: what started each turn and how long it took, the wait
for a slot, the time in tools, the tokens, the size of what HoneyPot adds to the prompts, how late the logbook and
the notes follow the work, and the cost of the Git commands, the journals and the API routes.

```sh
honeypot traces                           # the sums of the last days
honeypot traces --task <task> --timeline  # one task, in the order things happened
honeypot traces --json                    # the lines as they are, for a script
```

- They are in `traces/` of the data folder, apart from the journals: deleting this folder loses nothing else.
- They take 32 MB at most and go after 14 days.
- They hold identifiers, names, sizes and times. Never a message, a command line or a path: a name that is not plain
  (some harnesses name a tool by a sentence) is written `other`.
- `honeypot serve --traces=false` or `HONEYPOT_TRACES=false` stops them. A release build writes none, unless
  `HONEYPOT_TRACES=true` is set before the app starts.

To measure something new, add a variant to `What` in `honeypot-trace/src/line.rs`, and write it with
`tracer.write(|| …)`: the line is not even made when the traces are off.

## Run the checks

```sh
cd src
cargo fmt --all
cargo clippy --all-targets   # zero warnings
cargo test

# with the desktop app
cargo clippy --workspace --all-targets
cargo test --workspace

# the page of the phones (Node 24); without it, a phone sees "page not built"
cd mobile-web
npm ci
npm run build
npm test
```

See the [agent guide](../CLAUDE.md) for workspace conventions and the
[design system](../DESIGN.md) for UI changes.

## Publish a version

Run the release script from a clean, up-to-date `main` branch.

```powershell
scripts\release.ps1 0.2.0          # a version such as 0.2.0-beta.1 becomes a pre-release
```

The script writes the version, commits, tags `v0.2.0` and pushes. GitHub then builds the packages and
publishes the release ([`release.yml`](../.github/workflows/release.yml)). To try the build without
publishing, start the **Release** workflow by hand from the Actions tab.

Write what is new in `docs/releases/<version>.md` first: the app shows the first four items of its list
to who updates. Without this file, the release only has the notes that GitHub generates.

`scripts\build-installer.ps1` builds the same installer on your machine, in `dist/`. Install Node 24 and
[Inno Setup 6](https://jrsoftware.org/isinfo.php) with `winget install JRSoftware.InnoSetup`.
On Linux, use `scripts/build-linux-package.sh` with the dependencies in
`scripts/linux-build-deps.txt`.
