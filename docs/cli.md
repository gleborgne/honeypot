[Documentation](README.md) / CLI

# CLI and desktop options

The desktop app and the `honeypot` CLI share a local service. Launch the app or
[start the service separately](development.md#run-the-service-separately) before
running task commands. Replace the angle-bracketed identifiers with values from
your own service.

## Follow a task

```sh
honeypot status
honeypot projects
honeypot tasks
honeypot task show <task>
```

Use `honeypot task --help` to see how to create, close or reopen a task.
To start the [starter workflow](workflows.md#the-starter-workflow) in a worktree
and follow the run, use the execution ID printed by the run command.

```sh
honeypot run <task> -o dev-review
honeypot watch <execution>
```

To stop a run, use `honeypot cancel <execution>`.

## Answer a request

`honeypot inbox` lists pending decisions. Use the request ID or a unique prefix.
For a review, choose one of these commands.

```sh
honeypot answer <id> --approve
honeypot answer <id> --reject "Add a test for expired sessions."
```

Use `honeypot answer --help` for questions, permissions and failed steps.

## Local configuration

These commands work even when the service is stopped.

```sh
honeypot init "$HOME/HoneyPot"             # create a new configuration
honeypot validate --root "$HOME/HoneyPot"  # check it
honeypot paths                             # locate the data folder
honeypot traces                            # where the time and the tokens went
```

The CLI supports `HONEYPOT_ROOT`, `HONEYPOT_DATA_DIR`, `HONEYPOT_PORT` and
`HONEYPOT_LANG`. `HONEYPOT_TRACES` turns the [performance traces](development.md#measure-a-run) on or off.
The standalone `honeypot-service` binary reads `RUST_LOG` for log filtering.

## Desktop options

Run `honeypot-desktop --mock --screen review-changes` to try the review screen.

| Option | Effect |
|---|---|
| `--mock` | Explore sample tasks without starting the service |
| `--screen <name>` | Opens a specific screen, e.g. `board`, `new-task`, `cockpit` or `settings` |
| `--lang en` / `--lang fr` | Interface language |
| `--url <url>`, `--token <token>` | Service address and token, when they are not discovered |

Use `--lang en` or `--lang fr` to override the interface language. The desktop app otherwise
uses your saved preference, then `HONEYPOT_LANG`, then the system locale. The fallback is English.
