![Four bees in suits and sunglasses escort a walking task card marked “#42 — Fix login”.](docs/honeypot-escort.png)

# Manage tasks, not agents

HoneyPot is a local desktop app for managing coding tasks across projects. It runs
Claude Code, Codex and other agents through the CLIs you already use.

Take **#42 — Fix login**. You can have one agent investigate the bug, another write
the fix and a third review it. You choose where the [workflow](docs/workflows.md)
pauses for your approval. The discussion, plan and diff stay with the task.

When you come back, **Your turn** lists the tasks waiting for you. Answer a question,
approve a command or request changes while other tasks keep running.

## Try it

[Download for Windows or Linux](https://github.com/gleborgne/honeypot/releases) ·
[Installation guide](docs/getting-started.md) · [Build from source](docs/development.md#build-from-source)

After installing, try the demo without connecting an agent or opening a repository.

```sh
honeypot-desktop --mock
```

HoneyPot is in active development. Some screens are still incomplete.

[Documentation](docs/README.md) · [Your first task](docs/getting-started.md#your-first-task) · [CLI](docs/cli.md) ·
[MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE)
