# ADR 0002 — PTY transport: Tauri Channels out, invoke in, raw bytes

## Status
Accepted — 2026-07-06

## Context
The terminal hot path is shell output → screen; its transport defines throughput and
whether the app feels "blazing". Rust↔webview options in Tauri v2:

- **Tauri events** (`emit`/`listen`) — simplest, but per-message overhead and an
  app-global bus; stutters under floods (`yes`, `cat bigfile`).
- **Tauri Channels** (`ipc::Channel`) — built for ordered, low-overhead streaming
  Rust→frontend; one channel per Session.
- **Custom transport** (local socket / shared mem) — highest ceiling, real complexity for
  gains invisible at terminal data rates.

Encoding: raw bytes vs UTF-8 strings.

## Decision
- **Output (Rust→UI):** one **`ipc::Channel`** per Session, carrying **raw bytes**
  straight to xterm.js `term.write(Uint8Array)`.
- **Input (UI→Rust):** a plain **`invoke("write_pty", …)`** command — keystrokes are tiny
  and low-rate, so command overhead is irrelevant.
- **Raw bytes throughout**, never strings: xterm.js reassembles UTF-8 sequences split
  across chunk boundaries; strings would corrupt multibyte chars at the seam.

## Consequences
- Fast, idiomatic Tauri-v2 path without a custom transport's complexity.
- Per-Session channel keeps streams isolated and ordered.
- A future coalescing/backpressure buffer (see forthcoming ADR) layers on top without
  changing this contract.
