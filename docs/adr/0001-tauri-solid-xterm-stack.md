# ADR 0001 — Stack: Tauri + Solid + xterm.js + portable-pty

## Status
Accepted — 2026-07-06

## Context
Goal: a from-scratch, **blazingly fast and lightweight** personal GUI terminal that we
keep adding features to (tabs → splits → agents panel → settings). Options weighed:

- **Electron + xterm.js** — rejected: ~100MB+ binary, heavy RAM; fails "lightweight".
- **Native GPU (Rust + `alacritty_terminal` + `wgpu`, or GPUI)** — blazing + tiny, but
  every UI element is hand-drawn; rich UI is slow to build, fighting the "keep adding
  features" plan. GPUI (Zed's stack) is the strongest native option but young and
  macOS-first.
- **Script WezTerm/Kitty instead of building** — laziest, but you don't own the terminal
  and custom UI is limited to their extension surface.
- **Tauri + webview UI + xterm.js** — chosen.

Frontend framework: Vanilla (rewrite-later risk) / React (heaviest) / Svelte / **Solid**.

## Decision
Build on **Tauri 2 (Rust core) + a system webview + xterm.js (WebGL renderer) +
`portable-pty`**, with **SolidJS** for the UI.

## Consequences
- Lightweight (~15MB binary, OS webview, no bundled Chromium) and GPU-accelerated terminal
  via xterm.js's WebGL addon — "very fast", not literally Alacritty-class, accepted.
- Same proven combo Terax uses, but a lean codebase we own end-to-end (no editor/AI/hook
  weight). If raw native speed ever becomes non-negotiable, GPUI is the escape hatch — a
  full rewrite, not a migration.
- Solid keeps the UI light and reactive; JSX means feature-building stays cheap and no
  vanilla→framework rewrite looms.
- RAM (~120MB, a webview) is the price vs native; fine for a daily-driver.
