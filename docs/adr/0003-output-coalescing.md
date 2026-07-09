# ADR 0003 — Coalesce PTY output with a size + time cap

## Status
Accepted — 2026-07-06

## Context
Design principle for nib (set by the owner): **every decision optimizes for the
long-term, robust choice over the minimal one.**

Under a flood (`yes`, `cat bigfile`, noisy builds) a shell emits thousands of tiny reads
per second. Forwarding each read immediately to the frontend means thousands of IPC
crossings + xterm writes per second → jank. This is the classic terminal-stutter bug.

## Decision
The per-Session reader thread appends reads into a buffer and **flushes when it reaches a
size cap (~64KB) or a short time cap (~4–8ms), whichever comes first**, sending fat,
ordered byte batches over the Session's channel (ADR-0002). xterm.js's own internal write
buffer handles the render side.

## Consequences
- Smooth under floods; the terminal stays fast where a naive build would choke.
- Adds a small buffer + flush timer per Session (~30 lines); worth it and non-speculative
  given the explicit "blazingly fast" goal.
- Caps are tunable knobs, not hardcoded assumptions — adjust if latency/throughput
  balance needs it.
