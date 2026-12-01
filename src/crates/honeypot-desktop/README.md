# honeypot-desktop (THROWAWAY prototype, milestone 1)

Disposable GPUI prototype validating the UI framework on Windows before the real desktop app.
Results and the Go / No-Go recommendation are in `PROTOTYPE_REPORT.md`.

Standalone workspace (excluded from `src/Cargo.toml`). Build and run from this directory:

```
cargo run            # debug
cargo run --release
```

Env var `HP_TAB=log|diff|kanban` selects the initial screen (used for memory measurements).

## Pinned versions and why

| Item | Pin |
| --- | --- |
| `gpui-kit` | `=0.12.0` (crates.io, exact) |
| `gpui-component` | 0.12.0, pulled in by `gpui-kit` (source repo `longbridge/gpui-kit`, commit `ae40691abc68`, 2026-12-01) |
| GPUI | `gpui-pre =0.3.15` = snapshot of `zed-industries/zed@a36d485`, pulled in by `gpui-kit` |
| `tray-icon` | `=0.27.0` |
| `Cargo.lock` | committed in the crate: it is the actual pin |

Why crates.io and not a git revision of Zed: the premise in the spec ("crates.io version frozen since end of 2025")
is outdated. GPUI is now published as exact-versioned `gpui-pre-*` snapshot crates, and gpui-component's own
workspace `Cargo.toml` pins `gpui-pre = "=0.3.15"` (exact `=`, with a CI check that rejects non-exact pins).
Using the same crates.io snapshot satisfies the intent (one GPUI version, never mixed) and is immutable.
There is no git dependency, so crates.io and git lines are not mixed. `gpui-kit` is the umbrella crate that
re-exports GPUI + gpui-component + icons and carries the matching GPUI snapshot, so we depend on it alone.
The upstream repo also ships agent skills (`skills/gpui-kit`) that were used as API reference.
