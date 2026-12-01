# GPUI prototype report (milestone 1)

Date: 2026-12-01. Machine: Windows 11 Enterprise, Rust 1.100 stable, MSVC, high-DPI screen (window captured at 1942x1256 px).
Prototype: `src/crates/honeypot-desktop` (see README.md for pinned versions).

## Recommendation: GO (with conditions)

GPUI + gpui-component builds and runs on this machine and meets every Go/No-Go criterion we could measure.
Conditions / things to decide are listed at the end. The Go is based on a functional, measured prototype, not on
subjective polish: smoothness was judged only by low CPU and visual checks, no frame-time instrumentation.

## What was built

One window, sidebar switch between three screens, plus a tray icon:
1. Live agent log: `uniform_list` (virtualized), 200 lines/s from a timer, kinds lecture/écriture/commande/mcp/toi coloured as in Main.dc.html, auto-follow with "Revenir au direct" button when the user scrolls up.
2. Read-only diff: generated 1000-line unified diff, add/remove colouring (tokens from Relecture.dc.html), line-number gutters, monospace.
3. Kanban: 5 columns, 50 cards, styled after Kanban.dc.html, per-column vertical scroll, horizontal board scroll, working drag and drop between columns.
4. Tray icon (`tray-icon` crate) with menu "Afficher HoneyPot" / "Quitter", double-click shows the window.

Not done: IBM Plex fonts (fallback Cascadia Mono / Segoe UI, not bundled), kanban filters/search, drop position inside a column (cards are inserted at the top).

## Go/No-Go criteria

| Criterion | Result |
| --- | --- |
| Text selection and copy-paste | PASS, tested with injected mouse drag + Ctrl+C and clipboard readback. Selection spans many virtualized rows (log and diff), partial first/last line works, copied text is in document order. Two gotchas, see below. |
| Smooth scroll / resize | PASS (qualitative). 200 lines/s into a virtualized list: 4% of one core in release, 12% in debug. Scrolling and auto-follow behaved correctly. No frame-time measurement, window resize only checked by eye by the prototype's layout (flex), not stress-tested. |
| Tray independent of window | PASS. `QuitMode::Explicit`; closing the window (WM_CLOSE) leaves the process alive with no window, tray icon present (verified through UI Automation in the notification overflow); tray menu exposes "Afficher HoneyPot" and "Quitter"; "Afficher" reopens the window, "Quitter" terminates the process, double-click reopens. Log data lives in an app-level global, so the producer keeps running with no window. |
| Incremental compile after touching one file | `cargo build` debug: 5.0 s, 3.4 s, 3.3 s (touch `theme.rs`, 3 runs). Cold: debug about 1.5-2 min total (first build also downloaded crates), release 1m49s. Profile uses `debug = "line-tables-only"`. |
| LLM agent can write GPUI without looping | PASS with the caveat below. 2 compile rounds with errors/warnings in total, then 2 runtime bugs found by testing. |
| RAM, 50 cards + 1000-line diff | See table. About 65-85 MB working set. |

### RAM (WorkingSet64, measured with PowerShell, app killed afterwards)

All runs include the live log producer running (about 6,000 lines accumulated after 30 s) and the 1000-line diff and 50-card kanban built in memory.

| Build | Start screen | WS at 10 s | WS at 30 s | Avg CPU (one core) |
| --- | --- | --- | --- | --- |
| release | kanban | 84.3 MB | 84.8 MB | 1.6% |
| release | diff | 65.3 MB | 65.7 MB | 1.6% |
| release | log | 69.7 MB | 70.4 MB | 4.0% |
| debug | kanban | 82.5 MB | 83.0 MB | n/a (1.1 s CPU in 30 s) |
| debug | diff | 78.9 MB | 79.4 MB | n/a |
| debug | log | 79.8 MB | 80.5 MB | 12% (3.5 s CPU in 30 s) |

Binary size: debug 49 MB, release 20 MB (default features, no tree-sitter).
Memory growth of the log (unbounded `Vec`) was not measured over long periods: the real app needs a cap or windowed store.

## LLM-agent writability (honest count)

- Compile rounds: round 1 = 4 errors, round 2 = 0 errors / 3 warnings (deprecations), round 3 = clean. The tray code, the kanban drag and drop and the window/quit-mode logic compiled on the first try.
- API mismatches hit (all trait-import or version-drift issues, fixed in one pass each):
  1. `Div::when` needs `use gpui_kit::prelude::FluentBuilder`.
  2. `Button::small` needs `Sizable` in scope; `Button::selected` needs `Selectable` in scope. The error message ("private field, not a method") was misleading for the second.
  3. `Entity::update` on `AsyncApp` returns `()` not `Result` (I assumed the older `Result` API).
  4. `ScrollWheelEvent` / `on_scroll_wheel` deprecated in this snapshot, renamed `ScrollEvent` / `on_scroll`. Training-data knowledge of GPUI would have used the old names, only the deprecation warning caught it.
- Runtime bugs (not caught by the compiler, found only by driving the UI):
  1. Ctrl+C did nothing: copy is an action bound on gpui-base `Root`, and key dispatch only reaches it when some element inside the window holds focus. Fix: a `FocusHandle` on the shell, focused on mouse down.
  2. Copied rows were out of order: each `SelectableText` run needs `.document_order(n)`.
- What made this possible: the upstream repo ships an agent skill and tested recipes (`skills/gpui-kit`), and GPUI source is readable in `~/.cargo/registry`. Without reading the real source (GPUI is pre-1.0, fast-moving, snapshot renames) a model working from memory would likely produce code for a stale API. Mitigation to adopt: pin exact versions, keep the upstream skill in the repo's agent instructions, and require compiling plus driving the UI before claiming a UI task is done.

## Findings and risks

- Spec premise outdated: GPUI is now on crates.io as `gpui-pre-*` snapshots and gpui-component moved into the "GPUI Kit" project (`gpui-kit` crate, repo `longbridge/gpui-kit`, version 0.12). The `gpui-component` crate still exists. Releases are frequent (versions 0.9 to 0.12 in a few months) and snapshots rename APIs, so upgrades will cost time. We pin exactly and upgrade deliberately.
- Selection in virtualized lists works through `SelectableText` plus the window-level selection layer. Only rendered (visible) rows are selected/copied: a selection that scrolls far will not include off-screen rows' text if they were never rendered during the drag. Select-all over the whole log is not supported by this approach (alternative: read-only `Textarea` holding the full text, no per-kind colouring).
- Selection copy trims whitespace (leading spaces of a diff line are lost in the copy of a single-line selection; seen as `Ok(...)` instead of `    Ok(...)`).
- Fonts: IBM Plex must be bundled via `cx.text_system().add_fonts` (not done in the prototype).
- Native look: no accessibility or IME evaluation was done (no time); the gpui-base crate has accessibility hooks, to verify before MVP.
- Kanban drag and drop: feasible and cheap. GPUI has `on_drag` / `on_drop` / `drag_over` and a ghost view; implemented in about 40 lines. Missing for production: insertion position within a column, auto-scroll while dragging near column edges, keyboard alternative.
- Tray: GPUI has no tray support; `tray-icon` works because it runs on GPUI's main-thread message pump. Events are polled from channels every 100 ms (acceptable, could use `set_event_handler`). Windows 11 puts new tray icons in the overflow flyout by default; user must pin it.
- The service/UI split in the spec (service process separate from the desktop app) is untouched here: the prototype keeps data in the UI process. The tray in the final design should belong to the service or to a thin launcher; to decide.

## Decisions for the owner

1. Accept crates.io `gpui-kit`/`gpui-pre` exact pin instead of a git revision of Zed (the spec says git revision; the ecosystem changed). Alternative: git dependency on `longbridge/gpui-kit` rev `ae40691abc68`, equivalent.
2. Which process owns the tray icon: the desktop app (as in this prototype) or the HoneyPot service.
3. Log screen strategy: coloured virtualized rows (done, partial-range selection) versus plain-text read-only editor (full-text select-all). Could offer both.
4. Whether to bundle IBM Plex now.
5. Confirm Go. If a No-Go were chosen it would be for ecosystem churn risk, not for any measured technical failure.
