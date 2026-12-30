![Four bees in suits and sunglasses escort a walking task card marked “#42 — Fix login”.](docs/honeypot-escort.png)

# Manage tasks, not agents

HoneyPot is a local desktop app for managing coding tasks across projects, strongly inspired by tools like Orca or T3 Code. It runs
Claude Code, Codex and other agents through the CLIs you already use, and using your suscriptions.

Take **#42 — Fix login**. You can have one agent investigate the bug, another write
the fix and a third review it. You choose where the [workflow](docs/workflows.md)
pauses for your approval. The discussion, plan and diff stay with the task.

When you come back, **Your turn** lists the tasks waiting for you. Answer a question,
approve a command or request changes while other tasks keep running.

## Why another tool

Orca and T3 Code and others in this space provided a great experience working with coding agents, especially when you have multiple subscriptions and/or providers. While those tools are great, I felt like managing agents was not a good unit of work for me. After the excitement of having a tool way better than what we got until then, I found myself in some sort of burnout due to cognitive dissonance caused by the discrepency of managing agents vs managing the tasks I need to get done accross many projects and repos with different purpose and technologies.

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
