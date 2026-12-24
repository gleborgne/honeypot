# Mobile web version: how it is built

Decisions and reasons: [`MOBILE-WEB.md`](MOBILE-WEB.md). This page is the contract between the parts.
Data types: `src/crates/honeypot-mobile/src/dto.rs` (phone) and `src/crates/honeypot-core/src/mobile.rs`
(desktop app).

## Parts

| Part | Where | Role |
|---|---|---|
| Phone gateway | `honeypot-mobile` | Phone listeners, closed route list, pairing, page files. Depends on `honeypot-client` and `honeypot-view`, never on `honeypot-service` |
| Page | `src/mobile-web/` | TypeScript, React, Vite. Draws and sends, computes nothing |
| Service | `honeypot-service` | Starts the gateway, serves `/api/v1/mobile` to the desktop app |
| Desktop page | `honeypot-desktop`, Settings › Phones | Switches, pairing, list of phones |

The gateway is a client of the local API, like the desktop app: it uses `honeypot_client::http::HttpClient`
(or `MockClient` in tests and in the demo) and `honeypot_view` to word things. So the phone and the PC
cannot disagree. Client calls block: run them in `spawn_blocking`, with the language of the phone set for
that thread only.

## Phone routes

All JSON, all under the phone listeners only. `lang` (`fr` or `en`) is a query parameter of every read, and
is accepted on writes (the errors are sentences). No cookie is needed for the first four.

| Route | Body → answer |
|---|---|
| `GET /`, `/assets/*`, `/manifest.webmanifest`, `/sw.js`, icons, fonts | The page |
| `GET /theme.css` | CSS variables of `palette.rs`, light and dark: `--hp-<name>` |
| `GET /api/strings?lang=` | The `mobile.*` strings: flat map, key without `mobile.` → text, `%{name}` placeholders |
| `POST /api/pair` | `PairBody` → `Paired` (`session`, `key`), sets the cookie |
| `GET /api/session` | → `Session`, or 401 `not_paired` |
| `POST /api/unpair` | → 204, forgets this phone |
| `GET /api/board` | → `BoardView` |
| `GET /api/requests/{id}` | → `RequestView` |
| `POST /api/requests/{id}/answer` | `AnswerBody` → 204 |
| `GET /api/requests/{id}/diff` | → `DiffView`, the changes this review is about |
| `GET /api/tasks/{id}` | → `TaskView` |
| `GET /api/tasks/{id}/thread` | → `ThreadView` |
| `POST /api/tasks/{id}/messages` | `MessageBody` → 204 |
| `GET /api/tasks/{id}/documents/{name}` | → `DocumentView` |
| `GET /api/tasks/{id}/diff` | → `DiffView` |
| `POST /api/tasks/{id}/control` | `ControlBody` → 204 |
| `GET /api/new-task` | → `NewTaskChoices` |
| `POST /api/tasks` | `NewTaskBody` → `Created` |
| `POST /api/tasks/{id}/start` | `StartBody` → 204 |
| `GET /api/chats` | → `ChatRow[]` |
| `POST /api/chats` | `NewChatBody` → `Created` |
| `GET /api/chats/{id}` | → `ChatView` |
| `POST /api/chats/{id}/messages` | `MessageBody` → 204 |
| `POST /api/chats/{id}/requests/{request}/answer` | `AnswerBody` (`allow` or `deny`) → 204 |
| `POST /api/chats/{id}/stop` | → 204 |
| `GET /api/images/{task,execution,chat}/…` | An image named by an `ImageLink` |
| `GET /api/events` | WebSocket of `LiveMessage` |

Refusals: `{"error": ErrorBody}` with 400, 401, 403, 404, 408 `too_slow`, 409, 413, 429, or 503 `service_down`.

## Rules of the gateway

- Off by default. One listener per channel: Tailscale → `127.0.0.1:7421`, LAN → `<address>:7422`, on the
  address of the network only, never on `0.0.0.0`. The LAN address can change: follow it.
- `Host` must be exactly the address of the channel. `Origin`, when present, must match it; it is required
  on every write and on the WebSocket. No CORS header. Writes must be `application/json`.
- The credential of a phone has two halves, two random 256-bit values kept only as SHA-256 in the data folder and
  compared in constant time. Both are needed everywhere, reads included; one alone is `not_paired`.
  - The cookie: `HttpOnly`, `SameSite=Strict`, `Path=/`, plus `Secure` on Tailscale, one year. Browsers share it
    between the ports of one host, so it opens nothing alone.
  - The `key`, given once by `POST /api/pair`. The page keeps it in `localStorage` (bound to the origin) and sends
    it as `X-HP-Key`. On the WebSocket it offers the subprotocols `hp` and `key.<key>`; the gateway selects `hp`.
  - Images are fetched with the header and shown as `blob:` URLs.
- A phone paired on a channel is refused on the other one.
- Pairing: 6 digits from a secure random source, 2 minutes on a clock that cannot be set back, one use, dead after
  5 wrong tries in all, constant-time comparison. No window open: `pairing_closed`, and nothing is counted.
- Revoking refuses the phone and closes its WebSockets at once, even if the list cannot be written: the removal is
  then tried again. A call that had not reached the service yet is refused. Pairing and revoking write
  `DevicePaired` and `DeviceRevoked` in the global journal, the second once the phone is out of the file.
- "Always allow" does not exist. What cannot be undone, what ends a run for good (stop after a failure, changes
  asked at a gate that has no `on_reject`, `cancel` of a task), and a review followed by a push, a pull request or a
  command (a reply to a question of the recipe too), has a `Confirm` (for `cancel`, the page words it and sends `confirmed`); without `confirmed` the server answers 409 `confirmation_required`. The server
  works it out again from the request itself, never from what the page says.
- An answer is recorded with the phone it came from.
- Second answer: 409 `already_answered` with who and when.
- The same `key` twice from one phone does the thing once and gives the same answer. The body must be the same,
  byte for byte, on the same route: otherwise 409 `key_reused`. A failure after something was done keeps its key.
- A listener holds 128 connections (16 per address on the LAN). The head of a request has 10 s, its body 10 s, or
  5 minutes from a paired phone. A connection lives 10 minutes, a WebSocket as long as it likes.
- Headers of every answer: strict `Content-Security-Policy` (`default-src 'none'`, own files only, `blob:` for
  images, no inline script), `X-Content-Type-Options`, `Referrer-Policy: no-referrer`, `X-Frame-Options: DENY`. API answers:
  `Cache-Control: no-store`.
- While an agent works again on what there is to review, `ReviewPart.seen` is `null` and an approval is
  refused with 409 `code_changed`: read the request again.
- Never in an answer: a path of the PC outside the text written by agents, the token of the local API.

## What a phone may approve

- What is shown is what is approved. A tool HoneyPot knows is shown in short; any other one with its full name and its
  full input, escaped. A network request shows the host and the command behind it, and that command's effects count.
- Commands: the names of programs are normalised before they are judged. Code that cannot be read (a script given
  to a shell, an encoded command) asks for the confirmation. A plain unknown command does not, but the Board offers
  "Allow" only for commands understood in full as harmless.
- "Allow" means once. When the agent offers only "always", HoneyPot refuses for it and the thread says so.
- Code: an answer to a review, or to a question of the recipe, sends back the `seen` it was shown. The engine compares
  it while it holds the answer, and also checks that the run still waits at that gate: otherwise 409 `code_changed`.
  Changes that cannot be read cannot be approved.
- Changes the person made by hand are listed in the review. When a refusal puts them aside, it needs `confirmed`.
- Starting a task: `RunnerChoice.confirm` says what the recipe does before its first human gate, when it cannot be
  undone. Without `confirmed`: 409 `confirmation_required`, and nothing is created.
- `control` names the run (`TaskView.execution`). Another run is there now: 409 `state_changed`.
- A recipe that goes on with `run_checks` asks for no confirmation, on purpose. It runs the project's own checks, which
  its agents run all the time without asking; the phone can neither choose nor change them. A question there would
  teach people to say yes without reading.
- `not_confirmed` on a message: its images left, its text did not. Do not send it all again; read the thread.

## Desktop routes (local API, `/api/v1`)

| Route | Body → answer |
|---|---|
| `GET /mobile` | → `MobileStatus` |
| `PUT /mobile` | `MobileChange` → `MobileStatus` |
| `POST /mobile/pairing` | `MobilePairingRequest` → `MobilePairing`; replaces the window already open |
| `DELETE /mobile/pairing` | → 204 |
| `DELETE /mobile/devices/{id}` | → 204 |

What the gateway reads and says besides, on the same local API:

| Route | Body → answer |
|---|---|
| `GET /projects/{project}/launch-effects` | → for each recipe, what it does before its first human gate |
| `GET /requests/{request}/answer` | → who answered, from which phone, however old |
| `POST /tasks/{task}/messages` | takes `device`: when the message answers a question, the journal names the phone |

409 `mobile_channel_off`: pairing on a channel that has no address now. 404 `unknown_device`. `PUT /settings`
never changes the channels. A channel that cannot open is tried again every 10 s (30 s for Tailscale).

Turning Tailscale on runs `tailscale serve --bg --https=7443 http://127.0.0.1:7421`. Before that, the entry is
written down in `tailscale-entry.json` (global data folder). Turning it off removes the entry only if it is written
there and is still exactly what HoneyPot set; one the person made is used and never removed, one changed since is
left. An address `7443` used by something else is left alone (`tailscale_failed`). A removal that fails shows
`on: false` with `tailscale_failed`; it is tried again every 30 s, at the next start, and on
`PUT /mobile {"tailscale": false}`. Nothing else waits for a command of Tailscale. The entry stays when the service
stops: it leads nowhere until it is back. HTTPS on Tailscale publishes the name of the PC in a public log: the desktop app
says it before turning it on.

The gateway speaks to the local API with a token of its own, made at each start and never written. When the service
stops, the doors close first, then the calls of the phones end (5 s), and only then the API gives its port back.

## Build

```sh
cd src/mobile-web
npm ci
npm run build     # type check + dist/
npm test
npm run dev       # page alone, talks to the gateway of `cargo run -p honeypot-mobile --example demo`
```

The demo takes the name of a review case, to see the states that are rare: `… --example demo -- review-held`.

`honeypot-mobile` embeds `src/mobile-web/dist/`. Without it, Cargo still builds and tests everything and the
phone sees "page not built"; the release scripts build it first and stop if it is missing.
