<p align="center"><img src="docs/honeypot-logo.svg" alt="HoneyPot logo" width="128"></p>

# HoneyPot

Orchestrator of coding LLM agents. You supervise **tasks** on a kanban board;
YAML **orchestrations** (spec → validation → dev → review → PR) drive the agents
(Claude Code, Codex...) through their official CLIs and the user's own subscriptions.

> Status: V1 under active development. The service, the CLI and the desktop app work end to end
> on real projects, but several screens are still incomplete.

## Install

Download HoneyPot from the [releases](https://github.com/gleborgne/honeypot/releases). You also need
Git 2.38 or later (Ubuntu 22.04 ships an older one) and at least one agent CLI, installed and logged in
(for example `claude`).

### Windows

Run `HoneyPot-<version>-windows-x64-setup.exe`. It needs no administrator rights.

The installer is not signed yet, so Windows may show "Windows protected your PC": choose **More info**,
then **Run anyway**. To update, run the installer of the new version. Uninstalling keeps your data
(`%LOCALAPPDATA%\HoneyPot`) and your root folder.

### Linux (x64)

Ubuntu 22.04 or later, Debian 12 or later:

```sh
sudo apt install ./honeypot_<version>_amd64.deb     # the same command updates it
```

Other systems: unpack `HoneyPot-<version>-linux-x64.tar.gz` and run `honeypot-desktop`. It needs a
Vulkan driver and the `libxkbcommon-x11` library. Keep the two programs in the same folder.

Where the desktop shows no tray icons (GNOME without an extension), closing the window quits HoneyPot.

### macOS

No package yet: build from the sources.

## Build from the sources

Prerequisites: stable Rust ([rustup](https://rustup.rs)), Git, and at least one agent CLI
installed and logged in (for example `claude`).

HoneyPot has two programs: a **service** that runs the agents in the background, and a
**desktop app** that talks to it.

On Windows, double-click `start.cmd` at the top of the repository, or run it from a terminal. It
builds both and opens the app, which starts the service itself. Options go to the app:
`.\start.cmd --mock`.

By hand, or on another system, start the service first, then the app:

```sh
# 1. Build the CLI (from src/)
cd src
cargo build -p honeypot-cli

# 2. Start the service on a root folder (the YAML of your projects, agents, orchestrations)
./target/debug/honeypot serve --root examples/root     # Ctrl+C stops it

# 3. In another terminal: build and start the desktop app (its own Cargo workspace)
cd src/crates/honeypot-desktop
cargo run
```

The app finds the service on its own (port and token from the data folder). The service listens
on `http://127.0.0.1:7420`. Its API token is created on first launch in the data folder
(`%LOCALAPPDATA%\HoneyPot\api-token` on Windows).

### The root folder

The root folder holds your configuration as YAML: `agents/`, `orchestrations/`, `skills/`,
and one folder per project with a `project.yaml`. Start from a copy of
[`src/examples/root/`](src/examples/root). Live state (tasks, executions, journals, worktrees)
never goes there: it lives in the data folder. Full spec: [`docs/SPEC.md`](docs/SPEC.md).

```sh
./target/debug/honeypot validate --root <root>   # check the YAML before starting
./target/debug/honeypot paths                    # show the data folder and the other paths
```

### Desktop app options

| Option | Effect |
|---|---|
| `--mock` | Demo data, no service needed: every screen can be shown |
| `--screen <name>` | Opens on a screen: `cockpit`, `inbox`, `kanban`, `new-task`, `orchestrations`, `chats`, `settings` |
| `--lang en` / `--lang fr` | Interface language |
| `--url <url>`, `--token <token>` | Service address and token, when they are not discovered |

Example: `cargo run -- --mock --screen kanban`.

### Command line

The `honeypot` command drives the same service as the app:

```sh
honeypot status                 # is the service running?
honeypot projects               # list, add or remove projects
honeypot tasks                  # tasks by kanban column
honeypot task --help            # create, show or change a task
honeypot run <task>             # start an execution
honeypot inbox                  # what waits for you
honeypot answer <id> --approve  # answer a request (an id prefix is enough)
honeypot watch <execution>      # follow an execution live
honeypot cancel <execution>
```

Useful variables: `HONEYPOT_ROOT`, `HONEYPOT_DATA_DIR`, `HONEYPOT_PORT`, `HONEYPOT_LANG`,
`RUST_LOG`.

## Languages

Code, comments and logs are in English. The application is multilingual (English and French):
everything a user reads comes from the catalogue in `honeypot-i18n`. The language is chosen with
`--lang en|fr`, then `HONEYPOT_LANG`, then the system locale (default: English).

## YAML autocompletion

Add at the top of a YAML file (VS Code "YAML" extension by Red Hat):

```yaml
# yaml-language-server: $schema=<path>/src/schemas/orchestration.schema.json
```

## Code layout

All Rust code lives in [`src/`](src) (a Cargo workspace):

| Crate | Role |
|---|---|
| `honeypot-core` | Domain types: identifiers, statuses, events. UI-independent. |
| `honeypot-i18n` | Shared translation catalogue (English + French) and locale handling. |
| `honeypot-store` | Append-only JSONL journals (`fsync`), data folder layout. |
| `honeypot-config` | YAML of agents / orchestrations / projects, `validate`, JSON schemas. |
| `honeypot-git` | Git plumbing: checkpoints, worktrees, branches (through the git CLI). |
| `honeypot-process` | Supervised child processes: no orphan process. |
| `honeypot-harness` | Harness contract (ACP-inspired), connectors (Claude Code, Codex, Antigravity, OpenCode, Pi, any ACP agent), fake harness. |
| `honeypot-mcp` | Internal MCP server given to every agent HoneyPot launches. |
| `honeypot-engine` | Orchestration engine and scheduler. |
| `honeypot-service` | Local service: HTTP and WebSocket API on 127.0.0.1, Bearer token. |
| `honeypot-mobile` | The door of the phones: their own listeners, pairing, and the page of `src/mobile-web/`. |
| `honeypot-cli` | The `honeypot` command. |
| `honeypot-desktop` | GPUI desktop app. Own workspace, excluded from `src/Cargo.toml`. |

Other folders in `src/`:
- `schemas/`: JSON schemas of the YAML files (generated, do not edit by hand);
- `examples/root/`: a valid example root folder;
- `mobile-web/`: the page of the phones (TypeScript, React). See [`docs/MOBILE-BUILD.md`](docs/MOBILE-BUILD.md).

## Development

```sh
cd src
cargo fmt --all
cargo clippy --workspace --all-targets   # zero warnings
cargo test --workspace

# the desktop app is checked from its own folder
cd crates/honeypot-desktop
cargo clippy --all-targets
cargo test

# the page of the phones (Node 24); without it, a phone sees "page not built"
cd ../../mobile-web
npm ci
npm run build
npm test
```

### Publish a version

From an up-to-date `main` branch, with nothing left to commit:

```powershell
scripts\release.ps1 0.2.0          # a version such as 0.2.0-beta.1 becomes a pre-release
```

The script writes the version, commits, tags `v0.2.0` and pushes. GitHub then builds the packages and
publishes the release ([`release.yml`](.github/workflows/release.yml)). To try the build without
publishing, start the **Release** workflow by hand from the Actions tab.

`scripts\build-installer.ps1` builds the same installer on your machine, in `dist/`. It needs Node 24 and
[Inno Setup 6](https://jrsoftware.org/isinfo.php): `winget install JRSoftware.InnoSetup`.
`scripts/build-linux-package.sh` does the same on Linux; its libraries are in
`scripts/linux-build-deps.txt`.

Agent guide: [`CLAUDE.md`](CLAUDE.md). Design system: [`DESIGN.md`](DESIGN.md).

## License

Your choice of [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE).
