# Mobile web version: analysis

Status: analysis, nothing is built. Code read at `676b6ce`; web sources read on 2026-12-24.

How to read it: **Fact** = seen in the code or in a named source. **Recommendation** = our opinion.
**Not verified** = to be tested before we rely on it. Code paths are relative to `src/crates/`;
`SPEC` is [`SPEC.md`](SPEC.md). Web sources are listed as [S1]… in [section 10](#10-sources).

## Decisions taken (2026-12-24)

These replace the recommendations below wherever they differ.

1. **Network**: local Wi-Fi **and** Tailscale, both in the first version.
2. **Rights**: the first version also writes to agents, creates tasks and starts runs.
3. **Irreversible commands**: allowed from the phone, once, after a second confirmation. "Always allow" stays
   on the PC.
4. **First view**: the Board, with the digest as a card above it.
5. **Mockups**: approved. Still to draw: the second confirmation, and the choice of network when pairing.

**Proposed, not decided**: TypeScript with React and Vite (section 7).

What follows from them:

- On plain Wi-Fi the token can be read by others on the same network, and it now gives the right to start
  agents. Wi-Fi access is therefore a separate switch, off by default, with a warning that says so.
- The Wi-Fi address and the Tailscale address are two different sites for a browser: storage, cookie and
  installed app are separate. A phone is paired with **one** of them. Tailscale also works at home, so it is
  the one to suggest first; Wi-Fi is for a phone without Tailscale.
- Offline mode, web push and the real Android install exist only through Tailscale.

## 1. Summary

- The API already holds the data of every screen. The main gap is what the desktop app computes from it:
  the **Board** (groups, sentences, order) and the display of the **thread**.
- The spec plans plain HTTP on the LAN. That is enough for a page in a browser. It is **not** enough for a
  real Android install, a service worker or web push: these need HTTPS.
- **Recommendation**: a second listener, off by default, with its own short list of routes and one token
  per phone. Reach it first through Tailscale (`tailscale serve`), which gives HTTPS and needs no open
  port. Plain LAN HTTP comes later, as an explicit choice.
- A phone that can write to an agent or approve a command can, in effect, run code on the PC. Hiding
  "Always allow" lowers that risk but does not remove it.
- On iPhone, the installed app does not share its storage with Safari. Pairing has to happen **inside the
  installed app**, so a typed code is the right flow.

## 2. What the spec promises, and what exists

| Promise | Spec | API today |
|---|---|---|
| Follow tasks | SPEC L791 | **Yes** for raw data (`GET /tasks`), **no** for the computed Board |
| Answer questions and approvals | SPEC L791 | **Yes**: `GET /inbox`, `POST /inbox/{request}/answer` |
| Use chats | SPEC L724, L791 | **Yes**: chat routes, `honeypot-service/src/api/mod.rs:169-183` |
| `summary.md` as the main review view | SPEC L382 | **Yes**: execution artifacts, `api/mod.rs:141-147` |
| Daily digest as the first view | SPEC L1068 | **Yes**: `last_digest` of `GET /concierge` |
| Disabled by default | SPEC L792 | **No**: no setting (`honeypot-store/src/settings.rs:190`) |
| LAN access | SPEC L791 | **No**: loopback only (`honeypot-service/src/main.rs:53`) |
| QR pairing, revocable devices | SPEC L793 | **Partly**: `DevicePaired` / `DeviceRevoked` and the list of devices exist (`honeypot-core/src/event/global.rs:32-40`, `projection/global.rs:16`). No route, no token |
| Origin check on WebSockets | SPEC L790 | **Yes**, for localhost only (`honeypot-service/src/auth.rs:97-121`) |
| ntfy notifications | SPEC L798 | **No** |

### Where the spec is outdated or silent

- **First view.** SPEC L1068 puts the digest first. L382 calls `summary.md` the main view on mobile. The
  product now opens on the Board, "Your turn" first. L1063 also admits that a dated digest can mention
  decisions already answered.
- **Never mentioned on mobile**: Board groups, points, documents and their items, the code tab, task
  proposals, stall alerts, and questions the concierge holds for a while.
- **Not specified**: what a phone token may do, how to install the page, what happens when the PC sleeps,
  which language the phone uses.
- **Two places for permissions.** Chat permissions are answered in the chat, not in the inbox (SPEC L724).
  The phone therefore has two places where something waits, and "Your turn" does not count the chats.
- **Order of work.** SPEC L904 starts with the LAN. Section 6 recommends the reverse.

### Journeys

| First version | Later | Never on a phone |
|---|---|---|
| See the Board | Write a point | Settings, agents, orchestrations, prompts |
| Read the digest | | Add or remove a project, manage groups |
| Open a task: thread, summary, progress | | Terminal, file editing, commit, push, merge |
| Answer a question or a permission | Accept a task proposal | "Always allow" |
| Approve a review or ask for changes | Documents, images, short diff | Delete a task, rewind a run |
| Pause, resume or cancel a run | Notifications | Harness sign-in, service shutdown |
| Write to an agent, use chats | Ask for a digest now | Pairing another phone |
| Create a task, start a run | | |

## 3. Screens and API

| Screen or action | Existing route | Missing |
|---|---|---|
| Board | `/tasks`, `/kanban`, `/inbox`, `/executions/{e}` | **One computed route** (section 4) |
| Digest card | `GET /concierge` → `last_digest {text, published_at, covers_since, harness, model}` (`concierge/view.rs:14-20, 125`) | Slim version: the same reply carries the agent's file path. Links are `task:{project}/{task}` and must be mapped to phone routes |
| Task thread | `GET /tasks/{t}/thread` returns raw entries (`honeypot-service/src/api/thread.rs:75-82`) | **The display**: blocks, live status and sentences are built in the desktop app (`honeypot-view/src/thread.rs:1-22`). Same answer as the Board |
| Write in a task | `POST /tasks/{t}/messages` | Nothing. The desktop allows 11 minutes for it (`honeypot-client/src/board/http.rs:30-31`): show "sending", never repeat it silently |
| Question or permission | `POST /inbox/{request}/answer` | A clear "already answered" reply (section 8). Refuse "always" for phones |
| Review | `/executions/{e}/review`, `/artifacts/…`, `/diff` | Nothing. Send back the `seen` revision so that changed code is refused |
| Approve and close | `POST /tasks/{t}/approve-and-close` | Nothing |
| Pause, resume, cancel | `/executions/{e}/pause`, `/resume`, `/cancel` | Nothing |
| Stall alert, proposal | `/alerts/{id}/dismiss`, `/proposals/{p}/accept`, `/dismiss` | Nothing |
| Pairing, list of devices | None | All of it |

Two rules of the desktop must also hold on the phone:

- **Quick approval.** If the reviewer agent asked for changes, only "open the review" is offered
  (`honeypot-view/src/viewmodel/quick_review.rs:54-59`).
- **Irreversible commands** are marked (`honeypot-view/src/request_summary.rs:78`). The API does not send
  this mark: the client computes it.

## 4. Where to compute the Board

**Facts**

- The service sends tasks, columns and progress. The **group, sentence, tone and order** come from
  `honeypot-view/src/board.rs:173-229` and `231-341`, inside the desktop app.
- To fill it, the desktop reads the kanban, then **one execution per task**, then the catalog of each
  project (`honeypot-client/src/http/service.rs:64-82`). That is too chatty for a phone.
- The sentences use one language per process (`honeypot-i18n/src/lib.rs:58`), but the phone and the PC may
  use different ones.
- `honeypot-view` depends on `honeypot-client`, which brings `reqwest`, `tokio` and `image`.

| Option | For | Against |
|---|---|---|
| **A. The service computes it** | One definition, one request, small reply, any front end | The service depends on `honeypot-view`; one language per request is needed |
| B. Compile the Rust logic to WebAssembly | Same definition | `honeypot-client` must be split first; WASM toolchain; the page still loads all the raw data |
| C. Rewrite it in TypeScript | No Rust change | Two definitions that drift, against "One number, one definition" in `DESIGN.md` |

**Recommendation: A.** One route, `GET /mobile/board?lang=fr`, returns the rows by group. Each row has its
sentence, tone, progress and pending request, with `irreversible` and the allowed choices already decided.
The calculation is synchronous, so a language override limited to the current thread in `honeypot-i18n` is
enough. The same reasoning applies to the permission sentence, to
quick reviews and to the thread. The thread is larger: start with messages, questions, answers and
documents, without the detail of each tool call.

## 5. Network and security

### Today (facts)

- One listener on `127.0.0.1` (`honeypot-service/src/main.rs:53`, `lib.rs:122`).
- One token, with every right and no identity (`lib.rs:40`, `auth.rs:51-79`).
- The Origin check is called on the WebSocket route only (`api/ws.rs:51`). We found no `Host` check and no
  CORS layer.
- The service stops with the app: it "never outlives the app"
  (`honeypot-desktop/src/service_process.rs:7-8`). If the app is quit or the PC sleeps, the phone sees
  nothing.
- The installer is per user (`installer/honeypot.iss:21`), so it cannot add a firewall rule by itself.

### What a stolen phone token could do

Without "always allow", it can still:

- approve one command after another as agents ask for them;
- **write to an agent**, which then acts with the permissions it already has;
- start a run, if the phone is given that right;
- approve a review that is followed by a `git_push`, `create_pr` or `run_command` step
  (`honeypot-config/src/model.rs:518-527`). So "no push on the phone" is true of the buttons, not of
  every consequence;
- read summaries, threads and diffs, so part of the source code.

### Recommendations

1. **A second listener with its own router**, sharing the same `Core`. The phone router lists the allowed
   routes one by one: a route added later for the desktop is then closed to phones by default.
2. **Off by default.** A new `mobile` block in the machine settings, and a visible sign in the app while it
   is on.
3. **One token per phone.** 256 random bits, stored only as a hash in the data folder, never in the root
   folder. Keep the name, the scope and the last use. Revoking also closes the open WebSockets.
4. **Carry it in a cookie** `HttpOnly; SameSite=Strict`, plus `Secure` over HTTPS. The page's scripts cannot
   read it, and WebSockets no longer need a token in the URL. This matters because the page shows Markdown
   written by agents: no raw HTML, and a strict Content-Security-Policy.
5. **Exact `Host` and `Origin` lists**, on every phone route. The `Host` list stops DNS rebinding. Send no
   CORS header at all, and require JSON on every write.
6. **Refuse on the server** what the page does not show. `allow_always_project`, `allow_always_agent` and
   `folder` are accepted by the current route (`api/inbox.rs:375-391`), so hiding the button is not enough.
7. **Record the device** with each answer. Today the user answer is simply `Human`
   (`honeypot-core/src/document.rs:69-75`) and a permission answer has no author (`event.rs:363-366`). An
   optional field does not change `SCHEMA_VERSION` (`event.rs:8-9`).

### Routes a phone must never reach

`/shutdown`, writes to `/settings`, all configuration and catalog writes, project and group writes, harness
sign-in, file writes, commit, push, merge, task deletion, rewind, pairing. Also closed, because they reveal
folders or sources: `/info`, `/status`, file search and file read.

### Pairing

**Facts**

- **iPhone**: a home-screen app and Safari do not share storage. A WebKit engineer said in 2022 that this
  "is by design" and that these apps are isolated from the browser [S5]. web.dev adds that each install has
  its own isolated storage [S4]. Safari copies cookies when a site is added to the **Mac** Dock [S6]; we
  found no such statement for iPhone.
- **Android**: an app installed by Chrome shares cookies and storage with Chrome [S7], so a pairing made in
  Chrome survives the install. The page is undated.

**Recommendation: one flow for both.**

1. The PC shows a QR code that holds **only the address**, and a 6-digit code beside it.
2. The phone opens the page and is invited to add it to the home screen.
3. The person types the code **in the installed app**. Only then is the token created.
4. The PC shows the name of the new phone, with "Revoke".

A 6-digit code is weak alone. It must live 2 minutes, work once, exist only while the pairing window is
open, and die after 5 wrong tries in total (not per address). If the code is used in Safari by mistake, the
installed app needs a new one: say it on that screen.

### Windows firewall

**Fact** [S8]: when a program first listens on the network, Windows asks. If the person is **not an
administrator, a block rule is created whatever they answer**. Refusing also leaves block rules, which must
be deleted by hand. A company can forbid local rules altogether.

A loopback listener behind Tailscale needs no inbound rule for HoneyPot. A LAN listener needs a rule limited
to private networks and to the local subnet, created with administrator rights.

## 6. HTTPS or not: what really works

| | Plain `http://192.168.x.x` | Self-signed certificate | Tailscale HTTPS |
|---|---|---|---|
| Page, answers, live updates | Yes | After a warning | Yes |
| Secure context | **No**: only loopback is exempt [S2] | Yes once the authority is trusted | Yes |
| Service worker, web push, notifications, wake lock | **No** [S2][S3] | Not after a clicked-through warning [S9]; expected with a trusted authority | Yes |
| Android install | Badged shortcut, no real install [S1][S4] | Expected with a trusted authority, not verified | Yes, in Chrome with Google services [S1] |
| iPhone home screen | Expected full screen, **not verified on HTTP** (see below) | Same, not verified | Yes |
| iPhone web push | No | Not verified | Yes, from iOS 16.4, installed app only [S10] |
| Traffic readable on the Wi-Fi | **Yes, token included** | No | No |
| Away from home | No | No | Yes |
| Set-up | Firewall rule | Firewall rule, plus an authority to install and trust by hand on each phone [S11] | Tailscale on both devices, HTTPS turned on |

- **iPhone.** Since iOS 26, every site added to the home screen opens as a web app by default, without a
  manifest or a service worker [S12]. Before, a tag or a manifest was needed. The article says nothing
  about HTTP: **test it on a real iPhone**.
- **Chrome.** Since version 154, Chrome warns before public HTTP sites. Local addresses are left out [S13].
- **Local Network Access.** Chrome asks permission when a *public* site calls a local address [S14]. A page
  served by the PC and calling the same PC should not be concerned (our reading).
- **Tailscale.** `tailscale serve` forwards HTTPS to a loopback port, and `--bg` survives a reboot
  [S15][S16]. HTTPS **publishes the machine name in a public log** [S17]: warn the person first. That page
  leaves renewal to you for certificates made with `tailscale cert`; `serve` obtains its own [S16].
  WebSockets through `serve` are not mentioned in the pages read: **test them**.

**Recommendation**

1. **First: Tailscale.** The phone listener stays on loopback; Tailscale carries it. It is the only option
   that meets the "installable" goal without opening a port.
2. **Then: plain LAN HTTP**, off by default, with a warning that says what is exposed. Same page, without
   offline mode or push.
3. **Not planned: self-signed certificates.** Most work for the person, and a private authority to protect.

The pairing stays necessary behind Tailscale: other devices may be on the same network. The forward must
target the phone port, **never port 7420**.

### Notifications

- **ntfy** works without HTTPS. With a private ntfy server, an iPhone needs a relay through `ntfy.sh`, which
  gets a message id and a hash of the topic, not the text [S18]. With the public server the text goes
  there: send "A task needs you", without title or command. The topic name acts as a password [S19].
- **Do not put answer buttons in ntfy.** They would need a token inside the message.
- On iPhone, a link opened from ntfy should land in the browser, which is not paired (our deduction from
  [S5], not verified). Web push does not have this problem.
- **Recommendation**: with Tailscale, prefer **web push**. Keep ntfy for LAN-only use.

## 7. Front end

**Facts.** The repository has no JavaScript tooling, and CI runs only Cargo (`.github/workflows/ci.yml`).
The catalogs weigh about 140 KB (EN) and 152 KB (FR). Colours have one source with their names, light and
dark (`honeypot-view/src/palette.rs:41`).

| Option | Build | For | Against |
|---|---|---|---|
| **A. Preact + HTM, no build step** | None: files kept in the repository | Rust-only CI; 3 to 4 KB library; quick edits | No type check unless added |
| B. TypeScript with Vite | Node in CI and for each contributor | Types, large ecosystem | A second toolchain and its updates |
| C. Leptos (Rust to WASM) | WASM target and Trunk | One language, shared types | Larger download, size needs tuning, slower loop |

Preact documents the no-build use [S20]. Its examples load from a CDN; here the files must be **copied into
the repository**, so the page works offline and calls no third party.

**Recommendation: B, with React.** The first analysis preferred A, for a page that mostly reads. The first
version now also writes, creates tasks, uploads pictures and holds chats: it has enough state for types to
pay for the second toolchain.

- **React rather than Preact.** Preact is smaller, but it is not a full copy of React (events differ) and React
  libraries go through a compatibility layer [S20]. The page is loaded once, from the PC, then kept: a few
  dozen kilobytes matter less than the common tool.
- **Type check**: Vite removes the types without checking them [S22]. CI must run `tsc --noEmit` too.
- **Shared types**: `ts-rs` writes the TypeScript types from the Rust ones and follows most `serde` attributes
  [S23]. A Rust change that breaks the page then fails in CI. The files are generated and checked like the
  JSON schemas.
- **Node** 20.19+ or 22.12+ is needed to build the page [S24], on CI, in the release scripts and for whoever
  changes the page. Cargo alone must still build and test the service without Node: when the page is not
  built, the service serves a short "page not built" notice. A release build without the page must fail.
- **Embedding**: `rust-embed` reads files from disk in debug builds and embeds them in release builds [S21],
  the same habit as the catalogs.
- **Text**: mobile strings go in the two catalogs under `mobile.*`. The service sends only these keys, in
  the language of the phone. Board sentences arrive already translated.
- **Colours**: the service produces the CSS variables from `palette.rs`.
- **Logic**: the page draws and sends. The Board and the thread stay computed by the service (section 4).
- **Size**: not measured. Aim for less than 150 KB compressed, fonts excluded.

## 8. Live updates and lost connections

**Facts**

- The desktop uses the WebSocket mostly as "something changed, read again". It replays nothing after a cut
  (`honeypot-client/src/ws.rs:1-11, 61-70`).
- The unfiltered stream carries whole journal events and text deltas, heavy for a phone. The service sends
  no ping of its own (`honeypot-service/src/api/ws.rs:187-256`).
- **The first answer wins.** Answers are taken under a lock, written to the journal, then removed
  (`honeypot-engine/src/execution/ctx/requests.rs:127-165`). A question cannot be answered twice.
- The second one gets `404 unknown_request` (`api/inbox.rs:409-411`), without who answered or what. If the
  run is over, it gets `409 not_running`.

**Recommendation**

- A slim phone stream: `changed` with the kind and the task, plus a ping every 25 seconds. Text deltas only
  for the thread on screen.
- On return to the foreground (`visibilitychange`, `online`): read the current screen again, then reconnect.
  Do not replay.
- Before any refreshed data, keep the old screen with "Last update at 14:32" and **disable the answer
  buttons**.
- Reply `409 already_answered` with the answer, the time and the device. The page says "Already answered on
  the PC" instead of showing an error.
- Never queue an answer offline: the question may have changed.
- If the connection drops after sending, read the request again before offering to resend.

## 9. Plan, risks and decisions

Each step is usable alone. Sizes are relative.

| # | Step | Size | Crates | Tests |
|---|---|---|---|---|
| 0 | Try on real phones: home screen on HTTP and HTTPS, WebSocket through `tailscale serve`, storage on iPhone | S | None | Manual, results added here |
| 1 | Computed Board route, language per request, explicit "already answered" | M | `service`, `view`, `i18n` | Same rows as the desktop on the same data; two answers at once |
| 2 | Phone listener, closed route list, pairing, revocation, device page in Settings | L | `service`, `store`, `core`, `desktop`, `i18n` | Every route refused unless listed; Host, Origin, expired code, wrong tries, revoked token |
| 3 | Page project and read-only screens: Board, digest, summary, simple thread | L | web page, `service`, `view`, `i18n`, CI | Fake harness; page in a real browser |
| 4 | Answers: questions, permissions with second confirmation, reviews, pause and cancel | M | web page, `service`, `core` | "Always" refused, changed code refused, device recorded |
| 5 | Messages, chats, new task, start a run | M | web page, `service` | Rights checked per device; nothing sent twice |
| 6 | Tailscale: guide, manifest, icons, service worker for the shell only | S | web page, `service`, `desktop` | Installed on both systems |
| 7 | Wi-Fi: separate switch, firewall help, warning | M | `service`, `desktop` | Off by default, chosen interface only |

Steps 0 to 7 make the first version. Notifications come after it.

**Main risks**

- A stolen unlocked phone. Mitigation: revocation, last use shown, narrow rights.
- The PC sleeps or the app is quit. The page must say "The PC does not answer", not show an empty Board.
- Agent text shown as HTML. Mitigation: no raw HTML, strict policy, `HttpOnly` cookie.
- The Board route and the desktop drifting apart. Mitigation: one function and one comparison test.

The four decisions this analysis asked for are taken: see the top of this document.

## 10. Sources

Read on 2026-12-24. The date in brackets is the one on the page.

- [S1] [MDN, Making PWAs installable](https://developer.mozilla.org/en-US/docs/Web/Progressive_web_apps/Guides/Making_PWAs_installable) (2026-12-10)
- [S2] [MDN, Secure contexts](https://developer.mozilla.org/en-US/docs/Web/Security/Secure_Contexts) (2026-09-14)
- [S3] [MDN, Features restricted to secure contexts](https://developer.mozilla.org/en-US/docs/Web/Security/Defenses/Secure_Contexts/features_restricted_to_secure_contexts) (2026-03-08)
- [S4] [web.dev, Learn PWA: Installation](https://web.dev/learn/pwa/installation) (no date)
- [S5] [WebKit bug 181849](https://bugs.webkit.org/show_bug.cgi?id=181849) (comment of 2022-02-01, bug still open)
- [S6] [WebKit, Safari 17.0](https://webkit.org/blog/14445/webkit-features-in-safari-17-0/) (date not noted)
- [S7] [web.dev, WebAPKs on Android](https://web.dev/articles/webapks) (no date)
- [S8] [Microsoft, Windows Firewall rules](https://learn.microsoft.com/en-us/windows/security/operating-system-security/network-security/windows-firewall/rules) (2026-10-08)
- [S9] Search results on service workers and self-signed certificates: developer reports, **not a primary source**
- [S10] [WebKit, Web Push on iOS](https://webkit.org/blog/13878/web-push-for-web-apps-on-ios-and-ipados/) (2023-02-16)
- [S11] [Apple, Trust manually installed certificates](https://support.apple.com/en-us/102390) (2025-03-26)
- [S12] [WebKit, Safari 26.0](https://webkit.org/blog/17333/webkit-features-in-safari-26-0/) (2025-09-15)
- [S13] [Google, HTTPS by default](https://blog.google/security/https-by-defau/) (date not noted)
- [S14] [Chrome, Local Network Access](https://developer.chrome.com/blog/local-network-access) (2025-06-09, updated 2025-09-29)
- [S15] [Tailscale Serve](https://tailscale.com/kb/1312/serve) (validated 2026-01-20)
- [S16] [Tailscale, `serve` command](https://tailscale.com/kb/1242/tailscale-serve) (validated 2026-01-26)
- [S17] [Tailscale, Enabling HTTPS](https://tailscale.com/kb/1153/enabling-https) (validated 2025-12-10)
- [S18] [ntfy, Configuration](https://docs.ntfy.sh/config/) (no date, first part read)
- [S19] [ntfy, Publishing](https://docs.ntfy.sh/publish/) (no date, first part read)
- [S20] [Preact, No-build workflows](https://preactjs.com/guide/v10/no-build-workflows/) (through Context7)
- [S21] [rust-embed](https://docs.rs/rust-embed) (through Context7)
- [S22] [Vite, Features](https://vite.dev/guide/features) (through Context7)
- [S23] [ts-rs, README](https://github.com/aleph-alpha/ts-rs) (through Context7)
- [S24] [Vite, Getting started](https://vite.dev/guide/) (through Context7)

**Not verified**: nothing was tried on a real phone. Also open: WebSocket through `tailscale serve`, the
iPhone home screen on plain HTTP, trusted private authorities on both systems, page size, and whether the
Rust crates compile to WebAssembly.
