# nib

A from-scratch, **blazingly fast and lightweight** GUI terminal, built as a personal
daily-driver. Tauri (Rust) shell + a SolidJS webview UI, with the terminal grid rendered
by xterm.js (WebGL) and a real PTY behind every tab.

Not a fork of anything — a lean codebase owned end-to-end. Every design decision is
optimized for the **long term**, not the minimal path.

## Docs
- [CONTEXT.md](CONTEXT.md) — glossary / ubiquitous language.
- [docs/PLAN.md](docs/PLAN.md) — implementation plan, architecture, build order.
- [docs/adr/](docs/adr/) — architecture decisions:
  - [0001](docs/adr/0001-tauri-solid-xterm-stack.md) — stack: Tauri + Solid + xterm.js.
  - [0002](docs/adr/0002-pty-transport-channels-bytes.md) — PTY transport: Channels + raw bytes.
  - [0003](docs/adr/0003-output-coalescing.md) — coalesce output under floods.
  - [0004](docs/adr/0004-session-lifecycle-registry.md) — session lifecycle + decoupled registry.
  - [0005](docs/adr/0005-config-state-split.md) — split config (TOML) / state (JSON).

## Status
Design fully grilled (2026-07-06). Not yet scaffolded — next step is the Tauri + Solid +
Vite skeleton, then the walking-skeleton terminal (see [docs/PLAN.md](docs/PLAN.md)).

## Stack
Tauri 2 · Rust · `portable-pty` · SolidJS · TypeScript · Vite · xterm.js (WebGL) · Biome ·
vitest · cargo nextest.
