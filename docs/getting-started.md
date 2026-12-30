[Documentation](README.md) / Getting started

# Getting started

[Download HoneyPot](https://github.com/gleborgne/honeypot/releases) for Windows or Linux.
You can try the demo before setting up Git or an agent.

## Windows

Run `HoneyPot-<version>-windows-x64-setup.exe`. The installer works without administrator
rights. Select the option to add HoneyPot to `PATH` to run the commands below from a new terminal.

The installer is unsigned, so Windows may show “Windows protected your PC”.
HoneyPot tells you when a new version is ready and installs it when you ask: your agents first end
what they are doing, then go on after the restart. You can also run the new installer yourself, once
HoneyPot is closed. Uninstalling keeps your data in `%LOCALAPPDATA%\HoneyPot`
and leaves your configuration folder in place.

## Start with your session

Turn on "Start HoneyPot when you sign in to your computer" in the first-launch guide, or later in
Configuration → This machine. HoneyPot then starts without a window: open it from its icon next to
the clock, or from the Start menu. On a Linux desktop without tray icons, the window opens.

## Linux

For Ubuntu 22.04 or later and Debian 12 or later on x64, run this from your downloads
directory with the version you downloaded. The same command updates an existing installation.

```sh
sudo apt install ./honeypot_<version>_amd64.deb
```

On other x64 distributions, unpack `HoneyPot-<version>-linux-x64.tar.gz` and run
`./honeypot-desktop`. Keep both executables together. The app needs a Vulkan driver
and `libxkbcommon-x11`.

On desktops without tray icons, such as GNOME without a tray extension, closing the window
quits HoneyPot.

## macOS

There is no macOS package yet. See [Building from source](development.md#build-from-source).

## Try the demo

```sh
honeypot-desktop --mock
```

On Windows without HoneyPot on `PATH`, run `.\honeypot-desktop.exe --mock` from the
installation folder. To try the demo from a checkout, see [Development](development.md#build-from-source).

Start with **Your turn**. Open a task that needs an answer, then look at
**Moving without you** to see what the agents are doing on other tasks.
Demo mode uses sample data and runs without the local service or an agent login.
The sample tasks are in French. Add `--lang en` for English controls.

To jump straight to a review, quit the demo and run
`honeypot-desktop --mock --screen review-changes`.

## Your first task

For real tasks, install Git 2.38 or later and sign in to a coding agent CLI such as
Claude Code or Codex. Ubuntu 22.04 ships an older Git.

1. Launch HoneyPot without `--mock`. The start guide finds your coding agents, creates a
   **root folder** for your configuration and offers the folders where you already used an
   agent as projects.
2. To change the starter agent later, edit `agents/dev.yaml` in that folder or use the
   configuration of the app. Keep the agent name `dev`.
3. Create a small task with a clear success criterion. For example, in a project with
   login tests, try “Add a test that verifies an expired session redirects to sign-in.”
4. Choose `dev-review` and **Separate worktree** to keep your current checkout free.
   Start the task and look under **Your turn** for permission requests.
5. Review the summary and diff. If a case is missing, request changes and describe it.
   The agent gets your feedback and you review the result again. Approval ends this
   workflow without pushing the branch.

See [Workflows](workflows.md) to change what happens before and after review.

## Day to day

- The band over **Your turn** says what is new since your last visit. **Cards** or **List** shows
  the Board with cards or with one line per task.
- Note what you want changed in the **Points** tab of a task, then send the points to the agents
  or keep them for your review.
- To note a point or a task from any program, choose a key on the **Shortcuts** page. Windows and
  macOS only; HoneyPot must be running, in the tray or in a window.
- On a finished task, **Copy as a pull request description** writes the text for you to paste.
