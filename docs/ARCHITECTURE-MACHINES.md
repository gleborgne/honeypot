# Several machines: technical audit

Goal: from the desktop app on one PC, see the tasks of every machine in one Board, and start a task on
a remote machine (another PC, a Linux server, a Mac).

This is an audit, not a decision. It was made by reading the code at commit `28e7a53`. Nothing was
built, run or measured for it, and no remote machine was contacted.

- **[V]** verified in the code (file and line given) or in the current documentation of a tool (§13).
- **[I]** inferred: a conclusion or a design proposal, not observed.

Paths are relative to `src/crates/`. "Local" means the machine where the person sits.

## 1. Summary

**Recommendation: option A.** Each machine runs its own HoneyPot service, which owns its tasks. The app
connects to all of them and merges what they say. The connection goes through an SSH tunnel, and every
service keeps listening on `127.0.0.1` only.

Why:

- The rule "one writer per journal" stays true. No journal format changes.
- A task on a server goes on when the PC is off or the network is cut.
- The API already carries most of what is needed as data, not as shared files: attachments, transcripts,
  documents, diffs, commit, push.
- Task, run and request ids are already globally unique.

What blocks today, by importance:

1. The app is built around one service: one address, one client, one connection state, one cache.
2. The app starts a local service on any unreachable loopback address, and a tunnel is one.
3. Project ids are folder names, so two machines collide.
4. A run starts from the `HEAD` the remote clone happens to have. The service never fetches.
5. About twenty places open a path given by the service on the local disk.
6. There is no version negotiation between the app and the service.
7. The service has no way to live without the app: no unit, no `SIGTERM` handling, no pairing.

## 2. The app and the service

### How the app finds and starts the service

| Fact | Evidence |
|---|---|
| Address from `--url`, else `HONEYPOT_PORT` (default 7420) on `127.0.0.1` | [V] `honeypot-client/src/http.rs:32-75` |
| Token from `--token`, else the file `api-token` of the **local** data folder; read again after a 401 | [V] `http.rs:36-75`, `141-175` |
| The app makes one address, one supervisor, one cached client | [V] `honeypot-desktop/src/main.rs:345-353` |
| It starts `honeypot serve` as a supervised child, which "never outlives the app" | [V] `honeypot-desktop/src/service_process.rs:3-9`, `307-357` |
| A non-loopback address cannot be started: `Failure::Remote` | [V] `service_process.rs:65-66` |
| `/health` needs no token; the token is checked with `GET /settings` | [V] `service_process.rs:251-276`, `honeypot-service/src/lib.rs:53-61` |
| Polled every 3 s; 3 misses put the whole app in the "lost" state | [V] `service_process.rs:396-435` |

`--url` and `--token` exist already (`main.rs:180-181`), and the single-instance check is skipped with
`--url` (`main.rs:160-162`, `300-307`) [V]. So a second copy of today's app can probably be pointed at a
tunnel with no code change [I]. That is a cheap experiment to run before building anything.

**Trap 1: the tunnel that is down.** `local_port` accepts any `127.0.0.1` address
(`service_process.rs:503-513`) and `ensure_running` starts a service there (`278-305`) [V]. If a tunnel on
`127.0.0.1:7421` is down, the app would start a *local* service on that port, with the local data folder.
The person would believe they are on the server [I]. A second service writing the same data folder would
also break the single-writer rule [I].

**Trap 2: stop and restart.** `restart()` and `stop_now` send `POST /shutdown`, even to a service the app did
not start (`service_process.rs:208-216`, `361-393`) [V]. Through a tunnel, that stops the remote service, and
nothing there starts it again.

**Contradiction to settle.** `honeypot-service/src/lib.rs:3` says tasks keep running when the app is closed.
The supervisor kills the service with the app [V]. For another *PC*, this means its tasks are reachable only
while its own app is open, unless `honeypot serve` runs separately there.

### No version check

`/health`, `/info` and the first WebSocket frame give the version
(`honeypot-service/src/lib.rs:59-61`, `src/api/mod.rs:351-357`, `src/api/ws.rs:107-111`) [V]. The client drops
it (`honeypot-client/src/ws.rs:65`) and nothing compares it [V, by search]. Today the app and the service are
installed together, so this is harmless. With two machines, different versions become the normal case.

### Places that assume one local service

**Single global state** [V]

- `honeypot-desktop/src/store.rs:38-67`: one client, one list of projects, one tree, one inbox, one set of
  accounts, one `connection`. Names are keyed by `ProjectId` alone (`44`, `126`).
- `honeypot-desktop/src/app/service_events.rs:23-30`: `Connected` and `Disconnected` set that one connection.
  `app/banner.rs:13-16` then hides every other error behind it.
- `honeypot-client/src/cache.rs:26-65`: cache keys have no machine; any event makes the whole cache stale.
- `honeypot-client/src/service.rs:8-20`: `ServiceEvent` does not say which service speaks.
- `honeypot-desktop/src/notify.rs:304-316` and `main.rs:355-357`: notifications follow one client.

**Paths of the service opened on the local disk** [V]

- The assumption is written down in `honeypot-desktop/src/opener.rs:4` and `editor.rs:3`.
- IDE, folder, terminal, log: `app/banner.rs:135`, and under `screens/`: `agents/detail.rs:68`,
  `orchestrations/detail.rs:73`, `cockpit/side_panel.rs:192`, `command_palette/run.rs:219,222`,
  `concierge/requests.rs:221`, `global_settings/cards.rs:139`, `lifecycle/action_bar.rs:229,241,253`,
  `onboarding/connection.rs:164`, `projects/menu.rs:251`, `projects/worktrees.rs:42`,
  `review/answers.rs:147,149`, `settings/detail.rs:72`, `settings/list.rs:37`, `thread/file_page.rs:279`,
  `thread/terminal.rs:274`.
- Terminal tab: the app runs a shell in a local folder, `screens/thread/terminal_screen.rs:88,112,661-664`.
- `opener::exists` (`opener.rs:136`) checks the local disk. A path such as `/home/me/app` is normally absent,
  so most buttons would fail safely. Two machines with the **same** path would open the wrong copy, with no
  error [I].

**Local folder pickers used to configure the service** [V]: `project_form.rs:351`,
`onboarding/projects.rs:161`, `onboarding/root_folder.rs:124`, `global_settings/requests.rs:127`, and dropped
folders (`add_folder.rs:138-210`). `setup.rs:93-128` writes the settings and the root folder itself.

**Harnesses** [V]

- `harness_check.rs:1-15` checks the harnesses of the *app's* machine, on purpose, because the first-launch
  screen needs it before the service exists. Screens that read it would warn wrongly for a remote task.
- The service has its own check: `honeypot-service/src/api/settings.rs:141-152`.
- `tool_setup.rs` installs and signs in locally.

**What already works remotely** [V]

- Attachments: the app reads the bytes and uploads them (`screens/conversation.rs:194-198`,
  `screens/description/incoming.rs:76-80`, `honeypot-client/src/http.rs:263`).
- Files, diff, commit, push and merge of a worktree: `honeypot-service/src/api/mod.rs:217-235`.
- Transcript, documents, decisions, chats, settings, configuration: all through HTTP.

**Sign-in to a harness: partly.** The service runs `claude auth login --claudeai` or `codex login`
(`honeypot-harness/src/account.rs:59,75`), passes the address to the app, and can accept a pasted code
(`honeypot-harness/src/sign_in.rs:21-27`, `60-70`; `honeypot-service/src/api/sign_in.rs:16-23`) [V].

- Claude Code documents the pasted code, so its flow should work remotely [V doc, I for the whole flow].
- Codex answers on a localhost callback, port 1455, of the machine that runs it. Remotely, its docs ask for
  `--device-auth`, a forwarded port, or a copied `auth.json` [V doc]. HoneyPot does not pass `--device-auth`
  [V]. **Codex sign-in on a remote machine will not work as it is** [I].

## 3. The HTTP API over a network

Every route is under one Bearer token (`honeypot-service/src/api/mod.rs:70-349`) [V]. Nothing in the HTTP or
WebSocket layer needs both ends on one machine. The limits are elsewhere.

| Subject | State | Consequence |
|---|---|---|
| TLS | [V] `reqwest` has `default-features = false, features = ["json"]` and `tokio-tungstenite` has no TLS feature (`src/Cargo.toml:44,55`). In the desktop lock file, neither depends on a TLS crate | `https://` and `wss://` cannot work today, although `ws.rs:73-83` maps them. Not needed inside a tunnel |
| Proxy | [V] `.no_proxy()`, `http.rs:113` | Fine for a tunnel; a company proxy is not supported |
| Live updates | [V] WebSocket `/events`, with replay by `since` on the service. The app uses no filter and turns frames into "something changed" (`honeypot-client/src/ws.rs:61-70`) | Simple and robust: a lost frame costs nothing |
| Reconnection | [V] 0.5 s to 10 s, then everything is read again (`ws.rs:54-58`, `98-141`) | Already good for a cut network |
| Dead connection | [V] No ping and no idle limit in the client loop (`ws.rs:114-129`) | After a PC sleep or a silent cut, the socket may look alive for a long time [I] |
| Number of requests | [V] `kanban()` reads all tasks, then one execution per task (`honeypot-client/src/http/service.rs:64-82`). TTL 5 s, four workers, any event invalidates all (`cache.rs`) | The calls are made one after the other: 60 tasks at 50 ms each is about 3 s for each refresh [I]. A failed call leaves a card without its progress, with no error [V]. Needs one aggregated route |
| Lost answers | [V] 60 s limit per request (`http.rs:78,115`). No idempotency key on create or start [V, by search] | A cut after "start" leaves the app not knowing. A retry can start a second run [I] |
| Unknown values | [V] Only three client enums accept unknown values (`accounts.rs:40`, `board.rs:445`, `sign_in.rs:44`). Shared enums such as `ExecutionStatus` do not | A newer service that adds a status can break a whole list in an older app [I] |
| Unknown configuration keys | [V] `deny_unknown_fields` on `ProjectConfig` and `RepoConfig` (`honeypot-config/src/model.rs:248,289`) | A root folder shared by two versions may fail to load on the older one [I] |
| Paths | [V] Machine paths are sent as text or `PathBuf`: `workdir` (`honeypot-client/src/api/shapes.rs:234`), `home_dir` (`27`), `data_dir` and `active_root` (`settings.rs:32-34`), `RepoStatus.path` (`config/types.rs:206`) | Good to display, never to open. `PathBuf` of another OS must not be split or joined locally. Most display code splits on both separators, for example `honeypot-view/src/request_summary.rs:177` |

The service never tells its OS, its name or an identity: `/info` gives the version, the data folder and the
root; `/status` adds counters and warnings (`honeypot-service/src/api/mod.rs:351-378`) [V].

## 4. Identity

| Id | Unique across machines? | Evidence |
|---|---|---|
| Task, execution, chat, request, group, device | **Yes**, UUID v7 | [V] `honeypot-core/src/ids.rs:89-99` |
| Project | **No**, name of the folder `projects/<id>/` | [V] `ids.rs:61-64` |
| Agent, orchestration, step | **No**, names from YAML; an agent of a run (`dev-1`) is unique only in that run | [V] `ids.rs`; [I] for the collision |
| Account and quota (`claude`, `claude/work`) | **No**; the same key may also be the *same* real account on two machines | [V] `honeypot-core/src/accounts.rs:4` |
| Machine | **Does not exist** | [V] by search |

**Do stored events need a machine id? No.** Each journal lives on the machine it describes, so the machine is
known from where the journal was read. Several events hold absolute paths (`ProjectAdded.home_dir`,
`event/global.rs:15-18`; `WorkspaceRepo.workdir` and `WorktreeRepo.workdir`, `event/repos.rs:19-36`) [V]. They
stay correct while a journal never moves. This is a strong argument for option A.

No `SCHEMA_VERSION` changes. If a later feature adds an *optional* field, such as "continued from task X on
machine Y", the rule in `honeypot-core/src/event.rs:7-9` says it needs no new version either [V].

**Proposal** [I]

- `MachineId`, a UUID, made once by the service and kept in its data folder, plus a name the person can change.
  `MachineSettings` (`honeypot-store/src/settings.rs:188-200`) is a file, not a journal, so it can hold both. A
  copied data folder copies the id: the app must refuse two live services with one id.
- `/info` returns `machine_id`, `name`, `os`, `api` (an integer).
- The machine is attached by the **client**, never sent back by the service in each DTO.
- In the app, a project is `(MachineId, ProjectId)`. A task keeps its `TaskId`, with its machine beside it.

## 5. Root folder, projects, accounts

- `RepoConfig.path` is one absolute path in `project.yaml` (`honeypot-config/src/model.rs:290-300`) [V]. A root
  folder synchronized between Windows and Linux therefore cannot be right on both. Nothing allows one path per
  machine [V].
- There is no Git remote in the project configuration [V]. `honeypot-workspace/src/remote.rs:4-108` can already
  read a GitHub or Azure DevOps remote, and `honeypot-git/src/actions.rs:254` gives the remote URL of a clone
  [V]. A normalized remote is the best shared identity: "same project on two machines" means "same set of
  remotes" [I].
- A repository without a remote cannot be recognised elsewhere. The person links the two by hand, or not [I].

**Recommendation** [I]: each machine keeps its own root folder. Agents and orchestrations can be shared by a
Git repository if the person wants, but HoneyPot does not synchronize them at first. The project list shows
one line per real project when the remotes match, with the machines that have it.

**Harnesses.** Each machine has its own programs, sign-ins and models. The launch must use the answer of the
*target* service, which the launch preview already does: it runs there
(`honeypot-service/src/api/preflight.rs:1-3`) [V].

**Quotas.** The scheduler counts agents per service (`honeypot-service/src/api/settings.rs:65-80`) [V]. The same
subscription on two machines is counted twice: a limit of 3 agents becomes 6 [I]. A quota exhausted on one
machine is unknown to the other until it hits it too [I]. The first versions show this and do not coordinate.

## 6. Starting a task on a remote machine

### Today

1. `POST /tasks` creates the draft; files are uploaded one by one.
2. The page saves the last text, then starts the run
   (`honeypot-desktop/src/screens/prepare/launching.rs:117-167`) [V].
3. `POST /tasks/{task}/executions` with recipe, mode, repositories, points, engine, end
   (`honeypot-client/src/http/lookups.rs:163-183`; `honeypot-service/src/api/executions.rs:211-228`) [V].
4. The service checks that the task is open and not blocked, resolves the recipe, runs the preflight, then
   starts (`executions.rs:297-369`) [V].
5. The workspace makes a worktree on a new branch from the repository's `HEAD`
   (`honeypot-workspace/src/workspace.rs:231`). `bases` can hold another commit, but a normal launch sends
   `start_from: Vec::new()` (`executions.rs:347`) [V].

The task exists on a service from its first draft. So the **machine is chosen when the draft is made**, not at
the launch [I]. Changing it on a draft means creating it again on the other machine and deleting the first.
This is easy while nothing has run.

### What travels

| Thing | Today | Needed |
|---|---|---|
| Title, description, criteria, points | [V] API | Nothing |
| Attachments | [V] API, as bytes | Nothing |
| Recipe and agents | By name, on the target | The app must list those of the target machine |
| Code | **Nothing travels.** No `git fetch`, `clone` or `pull` exists in the Git, workspace, engine and service crates [V, by search] | Fetch, then a choice of starting branch |
| Uncommitted or unpushed changes | Never sent | Warn. `RepoStatus` already gives `dirty`, `ahead`, `behind` (`honeypot-client/src/config/types.rs:204-215`) [V] |

**This is the main functional gap.** The remote clone may be days old, and the run would start from it without
a word. The start needs an optional base per repository: "fetch `origin`, start from `origin/<branch>`" [I].

If the local work is not pushed, the app says so and offers to push, using the existing push
(`honeypot-git/src/actions.rs:82`) [V], or to start without it. Sending uncommitted changes as a patch or a Git
bundle is possible later, but it brings conflicts, secrets and binary files. It is not for a first version [I].

`fetch` and `push` on the remote machine need Git credentials *there*. HoneyPot already forbids Git questions
(`honeypot-git/src/cmd.rs:33`, `actions.rs:91-94`) [V], so missing credentials fail quickly instead of blocking.

### What comes back

Transcript, documents, questions, diffs, files: all through the API [V]. The branch comes back through the Git
remote after a push or a pull request. The API cannot give a Git branch to the local clone. "Open in my IDE"
therefore means: push there, fetch here, check out here [I].

### Moving a task

| Case | Realistic? |
|---|---|
| Draft, never started | **Yes**: create it again elsewhere, attachments included |
| Stopped or finished, with commits | **As a new task**: copy the text and the documents, push the branch, start from it. The history stays on the first machine, with a link |
| Stopped, continue the same conversation | **No.** Reopening needs the recorded absolute folders (`workspace.rs:266-306`) [V]; the harness session files are on the first machine [I]; checkpoints are local Git refs [I] |
| Running | **No** |

## 7. Three architectures

- **A. Several services, merged in the app.** The app holds one connection per machine.
- **B. One local hub.** The local service connects to the others; the app speaks only to the hub.
- **C. Remote runner.** All state stays local; the remote machine only runs agents.

| | A | B | C |
|---|---|---|---|
| Owner of a task | The machine that runs it | The same, seen through the hub | The PC |
| PC turned off | Remote tasks go on | Remote tasks go on; the hub is down | **The run stops or is orphaned** |
| Network cut | Remote tasks go on; the app shows old data and reconnects | The same, with one more state (app to hub, hub to machine) | The agent works with nobody to answer it: permissions, gates and MCP tools are on the PC |
| Remote machine turned off | Its tasks are unreachable, then interrupted at its next start | Same | The run fails |
| Questions while the PC is off | Wait on the remote machine | Same | Impossible |
| New protocol | None | Proxy for HTTP, WebSocket, uploads, errors | Agent sessions, MCP, files, Git, permissions, checkpoints |
| Journals | Unchanged | Unchanged, or a second copy to keep true | Remote paths and a machine in many events |
| Main cost | The app's single-service state | All the proxy, then the same screens | `honeypot-engine`, `-harness`, `-workspace`, `-mcp` |
| Best for | A person with a few machines | Later: one address for a phone | Disposable or stateless workers |

**Why not B now** [I]. The hub would be the local service, which dies with the app today. It adds a relay
without removing the work on identity and screens. A does not close this door: the merging code sits in
`honeypot-client`, without GPUI, and can later run in a service.

**Why not C** [I]. An agent reaches HoneyPot through an MCP server bound to loopback
(`honeypot-engine/src/execution/mod.rs:66,154,198`) [V], and works on local folders through a local process. C
moves the cut into the middle of the engine. It is also the only option where closing the laptop loses work.

### Shape of A

```text
 honeypot-desktop ── MachineSet (honeypot-client)
                      ├─ local   ── HttpClient ── 127.0.0.1:7420 ── local service
                      ├─ server  ── HttpClient ── 127.0.0.1:<port> ═ ssh ═ 127.0.0.1:7420 on the server
                      └─ mac     ── HttpClient ── 127.0.0.1:<port> ═ ssh ═ 127.0.0.1:7420 on the Mac
```

- **`MachineSet`** in `honeypot-client`: the profiles, and one `CachedClient<HttpClient>` per machine.
  `on(machine)` returns the existing `Arc<dyn ServiceClient>`. The trait
  (`honeypot-client/src/service.rs:24-38`) [V] is a good seam: a screen opened on a task receives the client of
  its machine and changes little [I].
- **Merged reads are few**: Board, inbox, counters, projects, notifications. A failure of one machine must
  never empty the others.
- **Do not** make one giant client that guesses the machine from each id. It would work for tasks and silently
  pick the wrong one for projects, agents and accounts, which collide (§4).
- **The merging rules** (order, stale data, grouping by Git remote) go to `honeypot-view`.
- **`Supervisor`** manages the local service only. A second kind of connection, "attached", never starts,
  restarts or stops anything.

Consequences to accept: the To-do order is a list inside one global journal (`event/global.rs:41-45`) [V], and
groups, dependencies and the concierge are also per service. Across machines there is no dependency, no shared
to-do order, and one concierge per machine.

## 8. Security

**What the service exposes.** Whoever holds the token can start agents that run commands, change permission
rules, read files of the projects and stop the service. It is remote code execution by design, with the rights
of the user account [V for the routes, `honeypot-service/src/api/mod.rs:70-349`].

| Today | Evidence |
|---|---|
| Listens on `127.0.0.1` only; no option to change it | [V] `honeypot-service/src/main.rs:15-16,53`, `config.rs:173`, `honeypot-cli/src/local.rs:69` |
| One token for everything, no scope, no expiry | [V] `honeypot-service/src/auth.rs:11-32,48-75` |
| Stored in clear; mode 0600 on Unix, profile rights on Windows | [V] `auth.rs:11-46` |
| Token also accepted in the WebSocket query string | [V] `auth.rs:50,67-73` |
| `Origin` limited to localhost; clients without `Origin` pass | [V] `auth.rs:87-116` |
| `DevicePaired` and `DeviceRevoked` exist and are projected, but nothing writes or checks them | [V] `honeypot-core/src/event/global.rs:32-40`, `projection/global.rs:93-103` |

### Transport

| | Exposed port | Encryption and identity | Setup | Verdict |
|---|---|---|---|---|
| **SSH tunnel** | None new | SSH keys the person already has | OpenSSH server needed on the target; on Windows it is an optional feature that needs an administrator [V doc] | **First** |
| **Tailscale** | None public; the tailnet only, under its access rules [V doc] | `serve` gives HTTPS and identity headers, or a raw TCP forward [V doc] | An account and a program on each machine | **Second**. HTTPS needs a TLS feature in the client; the TCP forward does not [I] |
| **Direct TLS** | Yes | Our certificates, our pinning, our rate limits | We own every mistake | Not now |
| **Relay** | None | End-to-end encryption to design, a server to run | Easiest for the person | Not now; it changes what the product is |

The app should run the system `ssh` program rather than include an SSH library [I]: it uses the person's
configuration, agent, jump hosts and known hosts. Useful options [V doc]:

- `-N -L 127.0.0.1:<port>:127.0.0.1:7420`: loopback at both ends.
- `ExitOnForwardFailure=yes`: the default is `no`, and ssh would stay up without a tunnel.
- `ServerAliveInterval=15`: the default is 0. With the default count of 3, a dead link ends in about 45 s.
- `BatchMode=yes`: no hidden question. The first host key must then be accepted elsewhere. The app shows the
  problem and never turns off `StrictHostKeyChecking`.

A tunnel opens a local port that any program of the PC can try. The token is still required, so it must stay
[I].

### Pairing and revoking

1. **First version** [I]: SSH already proves who the person is. The app reads the token of the remote machine
   through SSH, or the person pastes it. Revoking means removing the SSH key **and** replacing the token.
   There is no command to replace it today.
2. **Then** [I]: one token per device. `honeypot pair` on the target prints a short code that works once; the app
   exchanges it for its own token; the service stores only a hash; a list shows the devices and revokes one.
   The existing `DeviceId` and events fit, and the same work serves the phone of SPEC §12. The hash needs a
   home: an optional field in the event, or a file in the data folder.

Tokens of other machines kept on the PC are worth more than today's token. Put them in the credential store of
the OS, not in `desktop-prefs.json` [I].

## 9. A service without the app

| Subject | State |
|---|---|
| Build and tests | [V] The core workspace is built and tested on Windows, Ubuntu and macOS (`.github/workflows/ci.yml:22`). Real use on macOS is unproven |
| Run | [V] `honeypot serve` (`honeypot-cli/src/main.rs:86-89`) needs no display. It needs a root folder, or it stops (`honeypot-service/src/main.rs:48-50`) |
| Linux package | [V] Contains the app and `honeypot` together and depends on Vulkan (`scripts/build-linux-package.sh:32-65`). The archive's `honeypot` program alone should be enough on a server [I]. x64 only |
| macOS package | [V] None |
| Start at boot | [V] Nothing for the service; `honeypot-desktop/src/autostart.rs` starts only the app |
| Clean stop | [V] Only Ctrl+C and `/shutdown` (`honeypot-service/src/lib.rs:75-81`). systemd and launchd send `SIGTERM` [V doc]. Without a handler the service dies at once |
| Agents after a crash | [V] On Unix, agents run in their own process group, killed on drop (`honeypot-process/src/lib.rs`). A brutal death of the service leaves them alive. systemd would clean them, since it stops the whole control group by default [V doc]; launchd: unverified |
| Interrupted runs | [V] Marked interrupted at the next start (`lib.rs:83-85`), then resumed by the person |
| Sleep | [V, by search] Nothing prevents it. A laptop used as a remote machine sleeps in the middle of a run |
| Updates | [V] No update of a remote service exists. It must wait for the end of the runs, or interrupt them |
| Another user's session | `loginctl enable-linger` starts user services at boot and keeps them after logout [V doc]. A macOS LaunchAgent runs only while the user is logged in [V doc] |
| Claude Code sign-in on macOS | The Keychain can be locked in an SSH session; Claude Code then uses a file [V doc]. The effect on a service is unverified |

A service started by systemd or launchd does not have the `PATH` of the person's shell. Harnesses installed
under the home folder may be "missing" [I]. The unit made by HoneyPot must record the `PATH`.

## 10. Plan

Sizes are relative: S touches a few files of one or two crates; M is one subject across several crates; L
changes a structure of the app. Every step follows the usual rules: strings in both catalogs, engine tests with
the fake harness, no logic in GPUI.

**Step 0. Try it without code.** A tunnel opened by hand and a second app with `--url` and `--token`. It shows
at once what breaks, and how slow the Board is. Keep the tunnel open first, because of trap 1.

| Step | Content | Size | Crates |
|---|---|---|---|
| **1. Safe attachment** (done on 2026-12-24) | `machine_id`, `name`, `os`, `api` in `/info`; the app checks `api`; an "attached" connection that never starts, restarts or stops a service; client ping; `SIGTERM` | **M** | `store`, `service`, `client`, `desktop`, `i18n` |
| **2. First useful slice** (done on 2026-12-25) | One extra machine declared by hand (name, address, token), tunnel opened by the person. Its tasks and decisions in the Board and the inbox, with a badge. Open the task, answer, stop. Create and start a task there. Local-only actions hidden | **L** | `client`, `view`, `desktop`, `i18n` |
| **3. Right code** (done on 2026-12-25) | Fetch and starting branch per repository; warning for work not pushed; projects matched by Git remote | **M** | `git`, `workspace`, `engine`, `service`, `client`, `view`, `desktop` |
| **4. Tunnel by the app** | SSH profiles, supervised `ssh`, clear errors, reconnection; several machines | **M** | `client` or a new crate, `process`, `desktop` |
| **5. Real network** | One route for the Board; finer invalidation; request key for create and start; unknown values accepted | **M** | `service`, `client`, `core` |
| **6. Installed service** | `honeypot service install` (systemd, launchd, Windows), `PATH`, server package, macOS build | **M** | `cli`, `service`, scripts, CI |
| **7. Pairing** | One token per device, list, revoke | **M** | `core`, `service`, `cli`, `client`, `desktop` |
| **8. Comfort** | Remote terminal, "continue on another machine", Codex device sign-in, remote editor link, Tailscale | **S to L**, one by one | many |

The smallest thing that is *useful* is steps 1 and 2 together. Step 1 alone shows nothing, and step 2 without
step 1 can start a wrong service or stop a remote one. If step 2 must be cut, keep the remote Board, the
decisions and the start; leave out projects, settings and the concierge of the remote machine.

### What step 2 does

- `honeypot-client/src/link.rs` follows a machine: it asks `GET /info` every 5 s (20 s while it is silent), refuses
  another machine at the same address, and closes the door of its client meanwhile. The cache keeps what was read.
- `honeypot-desktop/src/store.rs` keeps one `Side` per machine and merges only the tasks, the Board and the inbox. It
  knows the machine of each task and request, so that an action goes to the right service.
- The key of a machine goes to the Windows Credential Manager (`HoneyPot/machine/<id>`), elsewhere to a private file
  of the data folder. It is never in `desktop-prefs.json`. With `--quiet` or `--mock` it stays in memory.
- Projects are added on the other machine, in its HoneyPot or with `honeypot projects add`.

Known limits, on purpose:

- What a machine said is kept in memory only: when the app starts while the machine is silent, its tasks are not shown.
- The project filter of the Board matches project ids. Two different projects with the same id on two machines still
  show together there, and one project with two ids shows apart.
- A chosen account named "Compte de cette machine" means the account of the machine that runs the task.
- Tried from Windows to a Linux service on the same computer. Not tried: a real SSH tunnel to another computer, macOS.

### What step 3 does

The machines exchange Git information only: addresses, branches, commits. The code goes through the online repository.

- `honeypot-git/src/online.rs` compares a copy with its online repository, brings one commit, and pushes a branch up to
  a given commit. It never touches a working tree, a local branch or `HEAD`.
- `honeypot-service/src/api/code.rs` has four routes (`/origins`, `/code`, `/code/here`, `/code/push`, see `API.md`).
  A launch or a planned launch takes `code`: the branch and the commit of each repository.
- `honeypot-view/src/code_start.rs` puts both answers side by side and works out the choices. Under the form of a
  launch, the app shows the branch and the commit, the commits only this PC has (send them first, or start without
  them; never sent without the choice), and the changed files, which stay.
- When the other machine cannot reach the online repository, the launch waits: the person repairs the access, or ticks
  "start anyway from the code already there", with its age and what is missing.
- `honeypot-view/src/machine_projects.rs`: two projects with the same online repositories are the same one, whatever
  their names and ids. The page of the projects has one line for each, with its machines.

Known limits, on purpose:

- A project must already be on the other machine: nothing is cloned.
- A repository without an online one, or whose remote is a folder, starts from the copy already there. The app says so.
- The work of the agent comes back when it is pushed, as before.
- Tried between Windows and Linux on one computer, with a repository served by `git daemon`. Not tried: GitHub or Azure
  DevOps from two computers.

## 11. Risks, by importance

1. **Wrong machine.** An action sent to the wrong service, because a project id collides or a tunnel changed.
   Answer: machine id checked at each connection, projects keyed by machine, the machine always visible.
2. **Old code.** A run works for hours on a stale clone. Answer: step 3, and the commit shown before it.
3. **Exposure.** Someone binds the service to the network "to make it simple". Answer: no such option; tunnel
   only.
4. **The single-service state is everywhere in the app.** Step 2 may grow. Answer: open a remote task with its
   own client, and merge only the few global lists.
5. **Versions drift.** Answer: `api` number, a clear "update this machine" state, tolerant enums.
6. **Double start** after a lost answer. Answer: read the task again before any retry; a request key later.
7. **Shared subscription** used twice as fast. Answer: show it; coordinate only if it hurts.
8. **A machine that sleeps**, or a service that dies with its app. Answer: installed service, "last seen".
9. **Slow Board** over a distant link. Answer: measure at step 0, then the single route.

## 12. Decisions to take

1. **Who owns a remote task?** Recommended: the machine that runs it (option A).
2. **Which connection first?** Recommended: SSH tunnel, with loopback kept; Tailscale later; no direct TLS.
3. **Which code does a remote run start from?** **Decided on 2026-12-24: commits only.** A pushed branch,
   fetched at the start, with a warning for local commits not pushed. Uncommitted changes are never sent.
4. **Does the service live without the app?** Recommended: yes on a remote machine, as an installed service. On
   the person's PC, keep today's behaviour, and correct the comment in `honeypot-service/src/lib.rs:3`.
5. **Is the configuration synchronized?** Recommended: no. Each machine keeps its root folder; projects are
   matched by Git remote.

## 13. What was not verified

- Nothing was run: not the `--url` mode through a tunnel, not the speed, not the service on a Mac or a server.
- "By search" means no match in the Rust sources; a behaviour hidden in a dependency would not appear.
- How each harness behaves under systemd or launchd.
- What launchd does to agents left behind; whether the Windows `ssh` program behaves the same in every version.
- Whether the terms of each harness subscription allow use on several machines at once. To check by the person.

Documentation read on 2026-12-24:

- OpenSSH: <https://man.openbsd.org/ssh_config>
- OpenSSH on Windows: <https://learn.microsoft.com/en-us/windows-server/administration/openssh/openssh_install_firstuse>
- Tailscale Serve: <https://tailscale.com/kb/1312/serve>, <https://tailscale.com/docs/reference/tailscale-cli/serve>
- systemd: <https://www.freedesktop.org/software/systemd/man/latest/systemd.kill.html>,
  <https://www.freedesktop.org/software/systemd/man/latest/loginctl.html>
- launchd (archived Apple guide): <https://developer.apple.com/library/archive/documentation/MacOSX/Conceptual/BPSystemStartup/Chapters/CreatingLaunchdJobs.html>
- `tokio-tungstenite` 0.28 features: <https://docs.rs/crate/tokio-tungstenite/0.28.0/features>
- `reqwest` 0.13.5 features: <https://docs.rs/reqwest/latest/reqwest/>
- Claude Code sign-in: <https://code.claude.com/docs/en/authentication>
- Codex sign-in: <https://learn.chatgpt.com/docs/auth>
