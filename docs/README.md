# HoneyPot documentation

[HoneyPot](../README.md) runs coding agents on your machine. Start with the demo, then
try a small change in one of your repositories.

| I want to… | Guide |
| --- | --- |
| Install the app or explore sample tasks | [Getting started](getting-started.md) |
| Run a task and review the diff | [Your first task](getting-started.md#your-first-task) |
| Choose agents, add a review step or run project checks | [Workflows and configuration](workflows.md) |
| Start a task or answer a request from a terminal | [CLI and desktop options](cli.md) |
| Follow tasks and answer agents from a phone | [Phones](phones.md) |
| Build, test or package HoneyPot | [Development](development.md) |

## Examples

The [example configuration](../src/examples/root/) includes [agent definitions](../src/examples/root/agents/),
a [project with build and test commands](../src/examples/root/projects/demo/project.yaml)
and a [workflow that runs them](../src/examples/root/orchestrations/feature-standard.yaml).

## Design notes

The [product specification](SPEC.md), [workflow specification](ORCHESTRATION-SPEC.md)
and [UX specification](UX-SPEC.md) also cover planned features. Use the guides above
for the current app.
