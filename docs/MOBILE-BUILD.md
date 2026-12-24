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
| `POST /api/pair` | `PairBody` → `Session`, sets the cookie |
| `GET /api/session` | → `Session`, or 401 `not_paired` |
| `POST /api/unpair` | → 204, forgets this phone |
| `GET /api/board` | → `BoardView` |
| `GET /api/requests/{id}` | → `RequestView` |
| `POST /api/requests/{id}/answer` | `AnswerBody` → 204 |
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

Refusals: `{"error": ErrorBody}` with 400, 401, 403, 404, 409, 413, 429, or 503 `service_down`.

## Rules of the gateway

- Off by default. One listener per channel: Tailscale → `127.0.0.1:7421`, LAN → `<address>:7422`, on the
  address of the network only, never on `0.0.0.0`. The LAN address can change: follow it.
- `Host` must be exactly the address of the channel. `Origin`, when present, must match it; it is required
  on every write and on the WebSocket. No CORS header. Writes must be `application/json`.
- One random 256-bit token per phone, kept only as a SHA-256 in the data folder. Cookie `HttpOnly`,
  `SameSite=Strict`, `Path=/`, plus `Secure` on Tailscale, one year. A phone paired on a channel is refused
  on the other one.
- Pairing: 6 digits from a secure random source, 2 minutes, one use, dead after 5 wrong tries in all, constant-time
  comparison. No window open: `pairing_closed`.
- Revoking closes the WebSockets of the phone at once. Pairing and revoking write `DevicePaired` and
  `DeviceRevoked` in the global journal.
- "Always allow" does not exist. What cannot be undone, what ends a run for good (stop after a failure, changes
  asked at a gate that has no `on_reject`, `cancel` of a task), and a review followed by a push, a pull request or a
  command (a reply to a question of the recipe too), has a `Confirm` (for `cancel`, the page words it and sends `confirmed`); without `confirmed` the server answers 409 `confirmation_required`. The server
  works it out again from the request itself, never from what the page says.
- An answer is recorded with the phone it came from.
- Second answer: 409 `already_answered` with who and when.
- The same `key` twice from one phone does the thing once and gives the same answer.
- Headers of every answer: strict `Content-Security-Policy` (`default-src 'none'`, own files only, no inline
  script), `X-Content-Type-Options`, `Referrer-Policy: no-referrer`, `X-Frame-Options: DENY`. API answers:
  `Cache-Control: no-store`.
- While an agent works again on what there is to review, `ReviewPart.seen` is `null` and an approval is
  refused with 409 `code_changed`: read the request again.
- Never in an answer: a path of the PC outside the text written by agents, the token of the local API.

## Desktop routes (local API, `/api/v1`)

| Route | Body → answer |
|---|---|
| `GET /mobile` | → `MobileStatus` |
| `PUT /mobile` | `MobileChange` → `MobileStatus` |
| `POST /mobile/pairing` | `MobilePairingRequest` → `MobilePairing`; replaces the window already open |
| `DELETE /mobile/pairing` | → 204 |
| `DELETE /mobile/devices/{id}` | → 204 |

409 `mobile_channel_off`: pairing on a channel that has no address now. 404 `unknown_device`. `PUT /settings`
never changes the channels. A channel that cannot open is tried again every 10 s (30 s for Tailscale).

Turning Tailscale on runs `tailscale serve --bg --https=7443 http://127.0.0.1:7421`, turning it off removes
that entry and no other. An address `7443` used by something else is left alone (`tailscale_failed`). The
entry stays when the service stops: it leads nowhere until it is back. HTTPS on Tailscale publishes the name of the PC in a public log: the desktop app
says it before turning it on.

## Build

```sh
cd src/mobile-web
npm ci
npm run build     # type check + dist/
npm test
npm run dev       # page alone, talks to the gateway of `cargo run -p honeypot-mobile --example demo`
```

`honeypot-mobile` embeds `src/mobile-web/dist/`. Without it, Cargo still builds and tests everything and the
phone sees "page not built"; the release scripts build it first and stop if it is missing.
