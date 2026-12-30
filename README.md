![Four bees in suits and sunglasses escort a walking task card marked “#42 — Fix login”.](docs/honeypot-escort.png)

# Manage tasks, not agents

HoneyPot is a local desktop app for managing coding tasks across your projects and repositories. It runs Claude Code, Codex, and other coding agents through the CLIs and subscriptions you already use.

## Why HoneyPot

HoneyPot is deeply inspired by tools like **Orca** and **T3 Code**. They proved how good working with coding agents can be—especially when juggling multiple providers and subscriptions—and set a high bar that pushed this whole space forward.

After the initial excitement, though, managing *agents* turned out to be the wrong unit of work for me. Trying to keep track of individual agent sessions while actually trying to ship *tasks* across several projects, repositories, and tech stacks created constant mental overhead—and eventually burnout.

HoneyPot takes the spirit of those tools and flips the model around: you manage **tasks**, and let HoneyPot coordinate the agents behind them.

## What makes it different

- **One task, multiple agents.** Take **#42 — Fix login**: one agent can investigate the bug, another can write the fix, and a third can review it. The discussion, plan, and diff all stay attached to the task.
- **Human-in-the-loop on your terms.** You choose where a [workflow](docs/workflows.md) pauses for your input or approval, instead of babysitting every command.
- **A focused inbox.** When you come back, **Your turn** lists only the tasks waiting on you. Answer a question, approve a command, or request changes while your other tasks keep moving in the background.
- **Works with what you already have.** Runs locally using your existing agent CLIs and subscriptions, with optional Git worktree isolation so your current checkout stays clean.
- **Stay in the loop from anywhere.** Need to step away? You can follow running tasks and answer agents from your [phone](docs/phones.md).

## Try it

[Download for Windows or Linux](https://github.com/gleborgne/honeypot/releases) ·
[Installation guide](docs/getting-started.md) · [Build from source](docs/development.md#build-from-source)

Once installed, you can explore the app in demo mode without connecting an agent or opening a repository:

```sh
honeypot-desktop --mock
```

> HoneyPot is in active development—some screens are still a work in progress.

[Documentation](docs/README.md) · [Your first task](docs/getting-started.md#your-first-task) · [CLI](docs/cli.md) ·
[MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE)
